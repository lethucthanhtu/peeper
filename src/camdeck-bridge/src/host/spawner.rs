//! Owner: T13. Process spawning seam: the `Spawner` trait and the spawned `Child`.

use std::io;
use std::path::Path;

use futures::future::BoxFuture;
use tokio::io::{AsyncRead, AsyncWrite};

use super::manifest::Manifest;

pub type ChildStdin = Box<dyn AsyncWrite + Send + Unpin>;
pub type ChildStdout = Box<dyn AsyncRead + Send + Unpin>;
pub type ChildStderr = Box<dyn AsyncRead + Send + Unpin>;

/// Starts bridge processes. `JobSpawner` is the real one; tests may supply fakes.
pub trait Spawner: Send + Sync {
    fn spawn(&self, m: &Manifest, data_dir: &Path, extra_args: &[String]) -> io::Result<Child>;
}

/// A running bridge process and its pipes.
pub struct Child {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: ChildStderr,
    pub handle: ChildHandle,
}

/// Process control behind a `ChildHandle`.
pub trait ChildControl: Send + Sync {
    /// Terminates the process tree. Idempotent.
    fn kill(&self);
    /// Resolves to the exit code once the process has exited, `None` if unknown.
    fn wait(&self) -> BoxFuture<'static, Option<i32>>;
    fn pid(&self) -> u32;
}

/// Owner of a spawned process tree. Dropping it closes the job, which kills the tree.
pub struct ChildHandle {
    inner: Box<dyn ChildControl>,
}

impl ChildHandle {
    pub fn new(inner: impl ChildControl + 'static) -> Self {
        Self {
            inner: Box::new(inner),
        }
    }

    pub fn kill(&self) {
        self.inner.kill();
    }

    pub fn wait(&self) -> BoxFuture<'static, Option<i32>> {
        self.inner.wait()
    }

    pub fn pid(&self) -> u32 {
        self.inner.pid()
    }
}

impl std::fmt::Debug for ChildHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChildHandle")
            .field("pid", &self.pid())
            .finish()
    }
}
