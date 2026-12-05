//! Shared helpers for the integration tests in `camdeck-tests`.
#![allow(dead_code)]

pub mod mediamtx;

use std::path::PathBuf;
use std::time::Duration;

/// Polls `cond` every `step` on a Tokio runtime until it returns `true` or `within` elapses.
pub async fn poll_until(within: Duration, step: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        if cond() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(step).await;
    }
}

/// Polls `cond` every `step` on a Tokio runtime until it returns `true`, panicking with `what`
/// if `within` elapses.
pub async fn wait_until(what: &str, within: Duration, step: Duration, cond: impl FnMut() -> bool) {
    assert!(
        poll_until(within, step, cond).await,
        "{what} not within {within:?}"
    );
}

/// Returns `$CAMDECK_TOOLS/<name>` when that folder exists.
pub fn tool(name: &str) -> Option<PathBuf> {
    let root = std::env::var_os("CAMDECK_TOOLS")?;
    let dir = PathBuf::from(root).join(name);
    dir.is_dir().then_some(dir)
}

/// Returns `true` when every tool is present; otherwise prints
/// `SKIPPED: <tool> missing` for the first missing one and returns `false`.
pub fn skip_unless_tools(names: &[&str]) -> bool {
    for name in names {
        if tool(name).is_none() {
            println!("SKIPPED: {name} missing");
            return false;
        }
    }
    true
}

/// A fresh temporary folder under `$TMP` (which `scripts/env.ps1` puts on E:).
pub fn temp_home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("camdeck-test-")
        .tempdir_in(std::env::temp_dir())
        .expect("create temp home")
}

/// Path of a binary built into the same target profile as this test.
/// Searches `std::env::current_exe()` ancestors for `<name><EXE_SUFFIX>`.
pub fn bin_path(name: &str) -> PathBuf {
    let file_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().expect("current_exe");
    let path = exe
        .ancestors()
        .map(|dir| dir.join(&file_name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| {
            let mut dir = exe.parent().expect("test exe has a parent").to_path_buf();
            if dir.ends_with("deps") {
                dir.pop();
            }
            dir.join(&file_name)
        });
    assert!(
        path.is_file(),
        "{} not found; run `cargo build -p camdeck-bridge-testkit -p camdeck-app` first",
        path.display()
    );
    path
}
