//! A data directory under the system temp folder, so a test never points at a real drive.

use std::path::PathBuf;

use camdeck_config::paths::DataDir;
use tempfile::TempDir;

thread_local! {
    // One home per test thread: it lives as long as the test and is removed when the thread ends.
    static HOME: TempDir = tempfile::tempdir().expect("tempdir");
}

/// The temp folder that backs [`data_dir`] on this thread.
pub(crate) fn root() -> PathBuf {
    HOME.with(|h| h.path().to_path_buf())
}

/// A `DataDir` rooted in this thread's temp home.
pub(crate) fn data_dir() -> DataDir {
    let root = root();
    DataDir::resolve(Some(root.clone().into_os_string()), &root)
}
