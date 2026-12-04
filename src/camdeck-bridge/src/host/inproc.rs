//! In-process spawner: runs a first-party bridge's server loop as a tokio task connected to
//! the host over in-memory pipes. Mobile platforms cannot spawn the bridge executables, so
//! the app links the bridges as libraries and registers them here.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use futures::FutureExt;
use futures::future::BoxFuture;
use tokio::io::{AsyncRead, AsyncWrite, duplex};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use super::manifest::Manifest;
use super::spawner::{Child, ChildControl, ChildHandle, Spawner};

/// What the bridge reads: the host's writes to the child's stdin.
pub type BridgeReader = Box<dyn AsyncRead + Send + Unpin>;
/// What the bridge writes: the host reads it as the child's stdout.
pub type BridgeWriter = Box<dyn AsyncWrite + Send + Unpin>;

/// Runs one bridge instance until its input closes. It gets the bridge data directory.
pub type ServeFn =
    Arc<dyn Fn(BridgeReader, BridgeWriter, PathBuf) -> BoxFuture<'static, ()> + Send + Sync>;

/// Buffer of each in-memory pipe, like an OS pipe's but larger.
const PIPE_BYTES: usize = 1 << 16;

/// Spawns registered bridges as tasks on the current tokio runtime.
///
/// `spawn` must be called from inside a runtime, which the supervisor always does.
#[derive(Default)]
pub struct InProcSpawner {
    bridges: Mutex<HashMap<String, ServeFn>>,
    next_pid: AtomicU32,
}

impl InProcSpawner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the server loop of the bridge with this manifest id.
    #[must_use]
    pub fn with_bridge(self, id: impl Into<String>, serve: ServeFn) -> Self {
        self.register(id, serve);
        self
    }

    pub fn register(&self, id: impl Into<String>, serve: ServeFn) {
        self.bridges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.into(), serve);
    }
}

impl Spawner for InProcSpawner {
    fn spawn(&self, m: &Manifest, data_dir: &Path, _extra_args: &[String]) -> io::Result<Child> {
        let serve = self
            .bridges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&m.id)
            .cloned()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no in-process bridge {:?}", m.id),
                )
            })?;
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| io::Error::other("the in-process spawner needs a tokio runtime"))?;

        // Host stdin -> bridge input, and bridge output -> host stdout.
        let (host_stdin, bridge_in) = duplex(PIPE_BYTES);
        let (bridge_out, host_stdout) = duplex(PIPE_BYTES);
        let exit = Arc::new(watch::Sender::new(None::<i32>));

        let done = Arc::clone(&exit);
        let fut = serve(
            Box::new(bridge_in),
            Box::new(bridge_out),
            data_dir.to_owned(),
        );
        let task = runtime.spawn(async move {
            // A panic in the bridge is an abnormal exit, not a crash of the app.
            let code = match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
                Ok(()) => 0,
                Err(_) => 101,
            };
            done.send_if_modified(|c| c.replace(code).is_none());
        });

        let pid = self.next_pid.fetch_add(1, Ordering::Relaxed) + 1;
        let control = Control {
            exit,
            abort: task.abort_handle(),
            pid,
        };
        Ok(Child {
            stdin: Box::new(host_stdin),
            stdout: Box::new(host_stdout),
            stderr: Box::new(tokio::io::empty()),
            handle: ChildHandle::new(control),
        })
    }
}

struct Control {
    exit: Arc<watch::Sender<Option<i32>>>,
    abort: AbortHandle,
    pid: u32,
}

impl ChildControl for Control {
    fn kill(&self) {
        self.abort.abort();
        // Report a kill the way a terminated process would, unless it already exited.
        self.exit.send_if_modified(|c| c.replace(1).is_none());
    }

    fn wait(&self) -> BoxFuture<'static, Option<i32>> {
        let mut rx = self.exit.subscribe();
        async move { *rx.wait_for(Option::is_some).await.ok()? }.boxed()
    }

    fn pid(&self) -> u32 {
        self.pid
    }
}

impl Drop for Control {
    /// Dropping the handle ends the bridge, like closing the job object of a real process.
    fn drop(&mut self) {
        self.abort.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::host::manifest::{LoginKind, ProtocolRange};

    fn manifest(id: &str) -> Manifest {
        Manifest {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            protocol: ProtocolRange {
                min: "1.0".into(),
                max: "1.0".into(),
            },
            exec: "none".into(),
            brands: vec![],
            memory_limit_mb: None,
            display_name: id.into(),
            i18n_key: None,
            serial: None,
            login: LoginKind::Password,
        }
    }

    /// Echoes its input until the host closes it, then returns.
    fn echo() -> ServeFn {
        Arc::new(|mut r, mut w, _dir| {
            async move {
                let mut buf = [0u8; 64];
                loop {
                    match r.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            if w.write_all(&buf[..n]).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            .boxed()
        })
    }

    #[tokio::test]
    async fn bytes_round_trip_and_close_ends_the_bridge() {
        let spawner = InProcSpawner::new().with_bridge("echo", echo());
        let mut child = spawner
            .spawn(&manifest("echo"), Path::new("."), &[])
            .unwrap();
        child.stdin.write_all(b"hello").await.unwrap();
        let mut got = [0u8; 5];
        child.stdout.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"hello");

        drop(child.stdin);
        let code = tokio::time::timeout(Duration::from_secs(5), child.handle.wait())
            .await
            .unwrap();
        assert_eq!(code, Some(0));
    }

    #[tokio::test]
    async fn the_bridge_gets_its_data_dir() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = Mutex::new(Some(tx));
        let serve: ServeFn = Arc::new(move |_r, _w, dir| {
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(dir);
            }
            async {}.boxed()
        });
        let spawner = InProcSpawner::new().with_bridge("dir", serve);
        let _child = spawner
            .spawn(&manifest("dir"), Path::new("/data/bridge"), &[])
            .unwrap();
        assert_eq!(rx.await.unwrap(), PathBuf::from("/data/bridge"));
    }

    #[tokio::test]
    async fn kill_stops_the_task_and_reports_an_exit() {
        let spawner = InProcSpawner::new().with_bridge("echo", echo());
        let child = spawner
            .spawn(&manifest("echo"), Path::new("."), &[])
            .unwrap();
        let wait = child.handle.wait();
        child.handle.kill();
        child.handle.kill();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), wait)
                .await
                .unwrap(),
            Some(1)
        );
        // The bridge's end of the pipe is gone, so the host sees end of input.
        let mut stdout = child.stdout;
        let mut rest = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stdout.read_to_end(&mut rest))
            .await
            .unwrap()
            .unwrap();
        assert!(rest.is_empty());
    }

    #[tokio::test]
    async fn a_panicking_bridge_is_reported_as_an_exit() {
        let serve: ServeFn = Arc::new(|_r, _w, _d| async { panic!("boom") }.boxed());
        let spawner = InProcSpawner::new().with_bridge("bad", serve);
        let child = spawner
            .spawn(&manifest("bad"), Path::new("."), &[])
            .unwrap();
        let code = tokio::time::timeout(Duration::from_secs(5), child.handle.wait())
            .await
            .unwrap();
        assert_eq!(code, Some(101));
    }

    #[tokio::test]
    async fn an_unknown_bridge_is_an_error() {
        let spawner = InProcSpawner::new();
        let err = spawner
            .spawn(&manifest("nope"), Path::new("."), &[])
            .err()
            .unwrap();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn spawning_outside_a_runtime_is_an_error() {
        let spawner = InProcSpawner::new().with_bridge("echo", echo());
        let err = spawner
            .spawn(&manifest("echo"), Path::new("."), &[])
            .err()
            .unwrap();
        assert_eq!(err.kind(), io::ErrorKind::Other);
    }
}
