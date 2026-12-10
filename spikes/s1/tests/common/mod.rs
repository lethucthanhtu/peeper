//! Shared helpers for integration tests: tool lookup, test media and a throwaway MediaMTX
//! instance on a dynamic loopback port. Nothing is written outside `<S1Dir>\tmp`.
#![allow(dead_code)]

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_TOOLS: &str = r"E:\lethu\LETU\projects\apps\camdeck\tools";

fn has_ffmpeg(p: &Path) -> bool {
    p.join(r"ffmpeg\bin\ffmpeg.exe").is_file()
}

/// `CAMDECK_TOOLS`, then `<parent of git common dir>\tools`, then the default tools dir.
pub fn tools_dir() -> Option<PathBuf> {
    if let Some(t) = std::env::var_os("CAMDECK_TOOLS").filter(|t| !t.is_empty()) {
        let p = PathBuf::from(t);
        if has_ffmpeg(&p) {
            return Some(p);
        }
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = out
        && out.status.success()
    {
        let common = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if let Some(parent) = Path::new(&common).parent() {
            let p = parent.join("tools");
            if has_ffmpeg(&p) {
                return Some(p);
            }
        }
    }
    let p = PathBuf::from(DEFAULT_TOOLS);
    has_ffmpeg(&p).then_some(p)
}

/// `<S1Dir>\media\s1-<codec>.mp4`, if it exists.
pub fn media_file(codec: &str) -> Option<PathBuf> {
    let p = s1::datadir::s1_dir()
        .ok()?
        .join("media")
        .join(format!("s1-{codec}.mp4"));
    p.is_file().then_some(p)
}

/// Scratch directory under `<S1Dir>\tmp`.
pub fn tmp_dir(prefix: &str) -> tempfile::TempDir {
    let root = s1::datadir::s1_dir().expect("s1 dir").join("tmp");
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(root)
        .expect("tempdir")
}

pub struct MediaMtx {
    mtx: Child,
    publisher: Child,
    port: u16,
    codec: String,
    _dir: tempfile::TempDir,
}

impl MediaMtx {
    /// MediaMTX plus one looping publisher for `codec`. `None` (after a SKIP line) when tools
    /// or media are missing.
    pub fn start(codec: &str) -> Option<MediaMtx> {
        let Some(tools) = tools_dir() else {
            eprintln!("SKIP: tools dir with ffmpeg not found");
            return None;
        };
        let mediamtx = tools.join(r"mediamtx\mediamtx.exe");
        let ffmpeg = tools.join(r"ffmpeg\bin\ffmpeg.exe");
        if !mediamtx.is_file() {
            eprintln!("SKIP: {} not found", mediamtx.display());
            return None;
        }
        let Some(media) = media_file(codec) else {
            eprintln!("SKIP: media for {codec} missing (run make-media.ps1)");
            return None;
        };
        for _attempt in 0..3 {
            let port = {
                let l = TcpListener::bind("127.0.0.1:0").expect("bind");
                l.local_addr().unwrap().port()
            };
            let dir = tmp_dir("mtx-");
            let template = include_str!("../../mediamtx-s1.yml");
            let mut replaced = 0;
            let yml: String = template
                .lines()
                .map(|l| {
                    if l.trim_start().starts_with("rtspAddress:") {
                        replaced += 1;
                        format!("rtspAddress: 127.0.0.1:{port}")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(
                replaced, 1,
                "mediamtx-s1.yml must have exactly one rtspAddress line"
            );
            std::fs::write(dir.path().join("mediamtx.yml"), yml + "\n").expect("write yml");

            let mut mtx = Command::new(&mediamtx)
                .arg("mediamtx.yml")
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .expect("spawn mediamtx");
            if !wait_listening(&mut mtx, port) {
                let _ = mtx.kill();
                let _ = mtx.wait();
                continue; // lost the port race
            }
            let publisher = Command::new(&ffmpeg)
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-re",
                    "-stream_loop",
                    "-1",
                    "-i",
                ])
                .arg(&media)
                .args(["-c", "copy", "-f", "rtsp", "-rtsp_transport", "tcp"])
                .arg(format!("rtsp://127.0.0.1:{port}/s1-{codec}"))
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .expect("spawn ffmpeg publisher");
            return Some(MediaMtx {
                mtx,
                publisher,
                port,
                codec: codec.to_string(),
                _dir: dir,
            });
        }
        panic!("mediamtx failed to start after 3 attempts");
    }

    pub fn url(&self) -> String {
        format!("rtsp://127.0.0.1:{}/s1-{}", self.port, self.codec)
    }
}

/// Waits until MediaMTX accepts on `port`; false if it exits first or within 1 s of starting.
fn wait_listening(child: &mut Child, port: u16) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        if let Ok(Some(_)) = child.try_wait() {
            return false;
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

impl Drop for MediaMtx {
    fn drop(&mut self) {
        for c in [&mut self.publisher, &mut self.mtx] {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
