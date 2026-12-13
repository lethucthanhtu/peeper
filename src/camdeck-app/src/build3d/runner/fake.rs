//! A fake helper over in-memory pipes, for the tests of the runner and of the app's wiring.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::spawner::{Child, ChildControl, ChildHandle};
use camdeck_geo::grid::PackedGrid;
use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::key::CameraKey;
use camdeck_sitemap::model::{Origin, SiteFile};
use futures::future::BoxFuture;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::Launcher;

/// A helper reply: the build worked.
pub(crate) const OK: &str = r#"{"v":1,"event":"result","status":"ok"}"#;
/// A helper reply: half way through the `site` stage.
pub(crate) const PROGRESS: &str =
    r#"{"v":1,"event":"progress","stage":"site","fraction":0.5,"eta_s":10}"#;

/// A site file with synthetic content; `scale` tells two sites apart.
pub(crate) fn site(scale: f32) -> SiteFile {
    SiteFile::new(
        Origin {
            camera: CameraKey("a".into()),
        },
        BTreeMap::new(),
        PackedGrid {
            origin: [-1, -2],
            w: 2,
            h: 2,
            kinds: vec![0, 1, 1, 2],
            cams: vec![0, 1, 3, 2],
        },
        vec![],
        Estimate {
            value: scale,
            cov: 0.25,
            source: Source::Default,
        },
        1_800_000_000,
    )
}

pub(crate) fn site_bytes(scale: f32) -> Vec<u8> {
    site(scale).to_bytes().expect("bytes")
}


/// What the fake helper does after it has read the request.
#[derive(Clone)]
pub(crate) enum Script {
    /// Send these lines, then exit.
    Lines(Vec<String>),
    /// Send these lines, then run until killed.
    Hang(Vec<String>),
}

struct Control {
    killed: Arc<AtomicBool>,
    peak: Option<u64>,
}

impl ChildControl for Control {
    fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
    }

    fn wait(&self) -> BoxFuture<'static, Option<i32>> {
        Box::pin(std::future::ready(None))
    }

    fn pid(&self) -> u32 {
        1
    }

    fn peak_memory_bytes(&self) -> Option<u64> {
        self.peak
    }
}

pub(crate) struct FakeLauncher {
    pub(crate) script: Script,
    pub(crate) peak: Option<u64>,
    pub(crate) fail: Option<io::ErrorKind>,
    /// Runs when the helper starts: a stand-in for the owner editing during the build.
    pub(crate) on_launch: Option<Box<dyn Fn() + Send + Sync>>,
    pub(crate) calls: Mutex<Vec<(Vec<String>, u32)>>,
    pub(crate) killed: Arc<AtomicBool>,
}

impl FakeLauncher {
    pub(crate) fn new(script: Script) -> Self {
        Self {
            script,
            peak: None,
            fail: None,
            on_launch: None,
            calls: Mutex::new(Vec::new()),
            killed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn lines(lines: &[&str]) -> Self {
        Self::new(Script::Lines(
            lines.iter().map(|l| (*l).to_owned()).collect(),
        ))
    }

    pub(crate) fn calls(&self) -> Vec<(Vec<String>, u32)> {
        self.calls.lock().expect("calls").clone()
    }
}

impl Launcher for FakeLauncher {
    fn launch(&self, args: &[String], memory_mb: u32) -> io::Result<Child> {
        self.calls
            .lock()
            .expect("calls")
            .push((args.to_vec(), memory_mb));
        if let Some(kind) = self.fail {
            return Err(io::Error::from(kind));
        }
        if let Some(hook) = &self.on_launch {
            hook();
        }
        let (app_in, helper_in) = tokio::io::duplex(1 << 16);
        let (helper_out, app_out) = tokio::io::duplex(1 << 16);
        let script = self.script.clone();
        tokio::spawn(async move {
            let mut helper_out = helper_out;
            let mut request = String::new();
            let mut reader = BufReader::new(helper_in);
            let _ = reader.read_line(&mut request).await;
            let (Script::Lines(lines) | Script::Hang(lines)) = &script;
            for line in lines {
                let _ = helper_out.write_all(format!("{line}\n").as_bytes()).await;
            }
            if matches!(script, Script::Hang(_)) {
                std::future::pending::<()>().await;
            }
        });
        Ok(Child {
            stdin: Box::new(app_in),
            stdout: Box::new(app_out),
            stderr: Box::new(tokio::io::empty()),
            handle: ChildHandle::new(Control {
                killed: Arc::clone(&self.killed),
                peak: self.peak,
            }),
        })
    }
}

