//! Owner: T16. MediaMTX test server helper.
//!
//! A throwaway MediaMTX on a free loopback port (RTSP over TCP only, every other server off)
//! plus one looping `ffmpeg -c copy` publisher per stream. Config and logs live in a fresh
//! temp dir under `$TMP`; `Drop` kills every child and removes the dir.

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{temp_home, tool};

/// Committed test media in `tests/fixtures/media`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum Fixture {
    Hevc1440p,
    H264_720p,
}

impl Fixture {
    pub fn path(self) -> PathBuf {
        let name = match self {
            Fixture::Hevc1440p => "hevc-1440p.mp4",
            Fixture::H264_720p => "h264-720p.mp4",
        };
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("media")
            .join(name)
    }
}

pub struct MediaMtx {
    mtx: Child,
    publishers: HashMap<String, (Fixture, Option<Child>)>,
    port: u16,
    ffmpeg: PathBuf,
    read_auth: Option<(String, String)>,
    dir: tempfile::TempDir,
}

impl MediaMtx {
    /// `None` (after printing SKIPPED) when mediamtx or ffmpeg is missing.
    pub fn start(streams: &[(&str, Fixture)], read_auth: Option<(&str, &str)>) -> Option<MediaMtx> {
        let (Some(mtx_dir), Some(ff_dir)) = (tool("mediamtx"), tool("ffmpeg")) else {
            println!("SKIPPED: mediamtx or ffmpeg missing");
            return None;
        };
        let mediamtx = mtx_dir.join("mediamtx.exe");
        let ffmpeg = ff_dir.join("bin").join("ffmpeg.exe");
        if !mediamtx.is_file() || !ffmpeg.is_file() {
            println!("SKIPPED: mediamtx or ffmpeg missing");
            return None;
        }
        for (_, fx) in streams {
            assert!(fx.path().is_file(), "fixture {:?} missing", fx.path());
        }

        // A port picked by bind-and-drop can be taken before mediamtx binds it: retry.
        for _attempt in 0..3 {
            let port = free_port();
            let dir = temp_home();
            let yml_path = dir.path().join("mediamtx.yml");
            std::fs::write(&yml_path, yml(port, read_auth)).expect("write mediamtx.yml");
            let log = std::fs::File::create(dir.path().join("mediamtx.log")).expect("log file");
            let mut mtx = Command::new(&mediamtx)
                .arg(&yml_path)
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .stdout(log)
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn mediamtx");
            if !wait_listening(&mut mtx, port) {
                let _ = mtx.kill();
                let _ = mtx.wait();
                continue;
            }
            let mut me = MediaMtx {
                mtx,
                publishers: HashMap::new(),
                port,
                ffmpeg: ffmpeg.clone(),
                read_auth: read_auth.map(|(u, p)| (u.to_owned(), p.to_owned())),
                dir,
            };
            for (path, fx) in streams {
                me.publishers.insert((*path).to_owned(), (*fx, None));
                me.restart_publisher(path);
            }
            return Some(me);
        }
        panic!("mediamtx failed to start after 3 attempts");
    }

    /// `rtsp://127.0.0.1:<port>/<path>`, never with userinfo.
    pub fn url(&self, path: &str) -> String {
        format!("rtsp://127.0.0.1:{}/{path}", self.port)
    }

    pub fn kill_publisher(&mut self, path: &str) {
        if let Some((_, Some(mut child))) =
            self.publishers.get_mut(path).map(|(f, c)| (*f, c.take()))
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn restart_publisher(&mut self, path: &str) {
        self.kill_publisher(path);
        let url = self.url(path);
        let ffmpeg = self.ffmpeg.clone();
        let dir = self.dir.path().to_path_buf();
        let entry = self.publishers.get_mut(path).expect("unknown stream path");
        let child = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-stream_loop",
                "-1",
                "-re",
                "-i",
            ])
            .arg(entry.0.path())
            .args(["-c", "copy", "-rtsp_transport", "tcp", "-f", "rtsp"])
            .arg(url)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn ffmpeg publisher");
        entry.1 = Some(child);
        self.wait_ready(path);
    }

    /// Polls `DESCRIBE` (Basic auth when reading needs it) until mediamtx answers 200,
    /// so a test never races the publisher and gets a 404. Gives up after 10 s.
    fn wait_ready(&self, path: &str) {
        let url = self.url(path);
        let auth = match &self.read_auth {
            Some((u, p)) => format!(
                "Authorization: Basic {}\r\n",
                base64(format!("{u}:{p}").as_bytes())
            ),
            None => String::new(),
        };
        let req =
            format!("DESCRIBE {url} RTSP/1.0\r\nCSeq: 1\r\nAccept: application/sdp\r\n{auth}\r\n");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if describe_ok(self.port, &req) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("stream {path} not ready after 10 s");
    }
}

fn describe_ok(port: u16, req: &str) -> bool {
    use std::io::{Read, Write};
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).unwrap_or(0);
    buf[..n].starts_with(b"RTSP/1.0 200")
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// SHA-256 (FIPS 180-4); the tests crate has no hashing dependency.
fn sha256(msg: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut data = msg.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&((msg.len() as u64) * 8).to_be_bytes());
    for block in data.chunks(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for (k, wi) in K.iter().zip(w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k)
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            (hh, g, f, e, d, c, b, a) = (
                g,
                f,
                e,
                d.wrapping_add(t1),
                c,
                b,
                a,
                t1.wrapping_add(s0.wrapping_add(maj)),
            );
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (o, x) in out.chunks_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[test]
fn sha256_known_vector() {
    // FIPS 180-2 example "abc".
    assert_eq!(
        base64(&sha256(b"abc")),
        "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
    );
}

impl Drop for MediaMtx {
    fn drop(&mut self) {
        for (_, child) in self.publishers.values_mut() {
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        let _ = self.mtx.kill();
        let _ = self.mtx.wait();
        // `dir` (a TempDir) removes itself after the children are gone.
    }
}

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
    l.local_addr().expect("local addr").port()
}

/// YAML single-quoted scalar: only `'` needs escaping (as `''`).
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn yml(port: u16, read_auth: Option<(&str, &str)>) -> String {
    let read_user = match read_auth {
        // mediamtx rejects `:`, `/`, `%` and more in plaintext credentials, so the read
        // password is stored as `sha256:<base64>`; hashed credentials allow Basic auth only.
        Some((user, pass)) => format!(
            "  - user: {}\n    pass: {}\n    ips: []\n    permissions:\n      - action: read\n",
            q(user),
            q(&format!("sha256:{}", base64(&sha256(pass.as_bytes()))))
        ),
        None => "  - user: any\n    pass:\n    ips: ['127.0.0.1']\n    permissions:\n      - action: read\n".to_owned(),
    };
    let auth_methods = if read_auth.is_some() {
        "basic"
    } else {
        "digest, basic"
    };
    format!(
        "logLevel: warn\n\
         logDestinations: [stdout]\n\
         api: false\n\
         metrics: false\n\
         pprof: false\n\
         playback: false\n\
         rtsp: true\n\
         rtspTransports: [tcp]\n\
         rtspEncryption: \"no\"\n\
         rtspAddress: 127.0.0.1:{port}\n\
         rtspAuthMethods: [{auth_methods}]\n\
         rtmp: false\n\
         hls: false\n\
         webrtc: false\n\
         srt: false\n\
         moq: false\n\
         authMethod: internal\n\
         authInternalUsers:\n\
         \x20 - user: any\n\
         \x20   pass:\n\
         \x20   ips: ['127.0.0.1']\n\
         \x20   permissions:\n\
         \x20     - action: publish\n\
         {read_user}\
         paths:\n\
         \x20 all_others:\n"
    )
}

/// Waits until mediamtx accepts on `port`; `false` if it exits first or 3 s pass.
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
