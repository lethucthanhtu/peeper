//! Integration test: the real 32-bit `ezviz-cas` helper streams from a scripted VTM server on
//! loopback into a camdeck-media pipe source, which decodes on the CPU path.
//!
//! The helper (debug build) takes a `vtm_url` in its request and skips the cloud, so nothing
//! leaves the machine. The VTM server replays the committed H.264 fixture as an MPEG-2 program
//! stream. Credentials are fake. Skips when the helper exe or ffmpeg.exe is missing, unless
//! `CAMDECK_REQUIRE_HELPER=1` (set by `scripts/check.ps1`).
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_core::caps::DecodeMode;
use camdeck_core::frame::{FrameSlot, RepaintFn, TileSize};
use camdeck_core::source::SourceDescriptor;
use camdeck_media::pipeline::{Pipeline, PipelineEvent};
use tokio::sync::mpsc;

const FRAMES: usize = 50;
const MIN_DECODED: u64 = 30;
const FAKE_SSN: &str = "FAKE-SSN-0001";
const FAKE_SESSION: &str = "FAKE-SESSION-0001";
const STREAM: u8 = 0x01;
const STREAMINFO_RSP: u16 = 0x13c;

fn skip(why: &str) {
    assert!(
        std::env::var_os("CAMDECK_REQUIRE_HELPER").is_none(),
        "CAMDECK_REQUIRE_HELPER is set but {why}"
    );
    println!("SKIPPED: {why}");
}

fn helper_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .map(|d| d.join(r"i686-pc-windows-msvc\debug\ezviz-cas.exe"))
        .find(|p| p.is_file())
}

fn ffmpeg_exe() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("FFMPEG_DIR")?).join(r"bin\ffmpeg.exe");
    p.is_file().then_some(p)
}

/// The first `FRAMES` access units of the fixture as Annex B, one AUD-led unit each.
fn access_units(ffmpeg: &Path) -> Vec<Vec<u8>> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"fixtures\media\h264-720p.mp4");
    let out = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&fixture)
        .args([
            "-an",
            "-c:v",
            "copy",
            "-bsf:v",
            "h264_mp4toannexb,h264_metadata=aud=insert",
            "-frames:v",
            &FRAMES.to_string(),
            "-f",
            "h264",
            "pipe:1",
        ])
        .output()
        .expect("run ffmpeg");
    assert!(out.status.success(), "ffmpeg failed");
    split_on_aud(&out.stdout)
}

fn split_on_aud(es: &[u8]) -> Vec<Vec<u8>> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 4 <= es.len() {
        if es[i..i + 3] == [0, 0, 1] && es[i + 3] & 0x1f == 9 {
            starts.push(if i > 0 && es[i - 1] == 0 { i - 1 } else { i });
            i += 4;
        } else {
            i += 1;
        }
    }
    starts.push(es.len());
    starts.windows(2).map(|w| es[w[0]..w[1]].to_vec()).collect()
}

fn pack() -> Vec<u8> {
    vec![0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 0, 0, 3, 0xf8]
}

fn psm() -> Vec<u8> {
    let body = [0xe0, 0xff, 0, 0, 0, 4, 0x1b, 0xe0, 0, 0, 0, 0, 0, 0];
    let mut out = vec![0, 0, 1, 0xbc];
    out.extend_from_slice(&(body.len() as u16).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

fn pes(pts: Option<u64>, payload: &[u8]) -> Vec<u8> {
    let mut hdr = vec![0x80, 0, 0];
    if let Some(p) = pts {
        hdr[1] = 0x80;
        hdr[2] = 5;
        hdr.extend_from_slice(&[
            0x21 | (((p >> 30) & 7) as u8) << 1,
            (p >> 22) as u8,
            (((p >> 15) & 0x7f) as u8) << 1 | 1,
            (p >> 7) as u8,
            ((p & 0x7f) as u8) << 1 | 1,
        ]);
    }
    let len = u16::try_from(hdr.len() + payload.len()).expect("PES fits");
    let mut out = vec![0, 0, 1, 0xe0];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&hdr);
    out.extend_from_slice(payload);
    out
}

/// One access unit as a program stream: pack header (+ PSM on the first), then PES packets of
/// at most 60 000 bytes; only the first carries the 90 kHz PTS.
fn ps_frame(n: usize, au: &[u8]) -> Vec<u8> {
    let mut out = pack();
    if n == 0 {
        out.extend(psm());
    }
    let pts = 90_000 + n as u64 * 3600;
    for (i, chunk) in au.chunks(60_000).enumerate() {
        out.extend(pes((i == 0).then_some(pts), chunk));
    }
    out
}

fn vtm_packet(channel: u8, code: u16, seq: u16, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x24, channel];
    out.extend_from_slice(
        &u16::try_from(body.len())
            .expect("VTM body fits")
            .to_be_bytes(),
    );
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&code.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Protobuf `{1: 0, 4: FAKE_SSN}`: result OK, clear transport, no stream head.
fn stream_info_rsp() -> Vec<u8> {
    let mut b = vec![0x08, 0x00, 0x22, FAKE_SSN.len() as u8];
    b.extend_from_slice(FAKE_SSN.as_bytes());
    b
}

/// Answers one STREAMINFO_REQ, then sends every frame on the live STREAM channel at 25 fps
/// and closes the socket (the helper's end of stream).
fn serve(listener: TcpListener, frames: Vec<Vec<u8>>) {
    let (mut s, _) = listener.accept().expect("helper connects");
    let mut hdr = [0u8; 8];
    s.read_exact(&mut hdr).expect("request header");
    assert_eq!(hdr[0], 0x24, "VTM magic");
    let mut req = vec![0u8; usize::from(u16::from_be_bytes([hdr[2], hdr[3]]))];
    s.read_exact(&mut req).expect("request body");
    s.write_all(&vtm_packet(0, STREAMINFO_RSP, 0, &stream_info_rsp()))
        .expect("stream info");
    let mut seq = 1u16;
    for f in frames {
        for body in f.chunks(65_000) {
            if s.write_all(&vtm_packet(STREAM, 0, seq, body)).is_err() {
                return;
            }
            seq = seq.wrapping_add(1);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn helper_stream_decodes_on_cpu() {
    let Some(helper) = helper_exe() else {
        return skip("the ezviz-cas helper (i686 debug) is not built");
    };
    let Some(ffmpeg) = ffmpeg_exe() else {
        return skip("ffmpeg.exe is not under FFMPEG_DIR");
    };
    let started = Instant::now();
    let frames: Vec<Vec<u8>> = access_units(&ffmpeg)
        .iter()
        .enumerate()
        .map(|(n, au)| ps_frame(n, au))
        .collect();
    assert_eq!(frames.len(), FRAMES);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || serve(listener, frames));

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .subsec_nanos();
    let pipe = format!(
        r"\\.\pipe\camdeck-test-helper-{}-{nonce}",
        std::process::id()
    );
    let slot = Arc::new(FrameSlot::default());
    let (tx, mut ev) = mpsc::channel(64);
    let repaint: RepaintFn = Arc::new(|| {});
    let handle = Pipeline::start(
        SourceDescriptor::Pipe { name: pipe.clone() },
        None,
        slot,
        repaint,
        TileSize { w: 640, h: 360 },
        DecodeMode::Cpu,
        true,
        None,
        tx,
    );

    let request = serde_json::json!({
        "api_host": "fake.ezvizlife.com",
        "session_id": FAKE_SESSION,
        "feature_code": "fake-feature",
        "serial": "FAKE0001",
        "pipe": pipe,
        "vtm_url": format!("ysproto://127.0.0.1:{port}/live?dev=FAKE0001&chn=1&ssn={FAKE_SSN}"),
    });
    let mut child = Command::new(&helper)
        .arg("live")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn helper");
    writeln!(child.stdin.take().expect("stdin"), "{request}").expect("write request");

    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        while let Ok(e) = ev.try_recv() {
            if let PipelineEvent::Error(err) = e {
                panic!("pipeline error: {err}");
            }
        }
        if let Some(st) = child.try_wait().expect("wait helper") {
            break st;
        }
        assert!(Instant::now() < deadline, "helper did not finish in 15 s");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    server.join().expect("server thread");
    assert!(status.success(), "helper failed: {stderr}");
    assert!(
        !stderr.contains(FAKE_SSN) && !stderr.contains(FAKE_SESSION),
        "helper logged a secret: {stderr}"
    );

    let settle = Instant::now() + Duration::from_secs(3);
    while handle.frames() < MIN_DECODED && Instant::now() < settle {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let decoded = handle.frames();
    println!(
        "decoded {decoded}/{FRAMES} frames in {:?}",
        started.elapsed()
    );
    assert!(
        decoded >= MIN_DECODED,
        "decoded {decoded} frames, want >= {MIN_DECODED}"
    );
}
