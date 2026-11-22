//! Owner: T13. Integration tests: bridge_host.
#![forbid(unsafe_code)]

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{MANIFEST_FILE, Manifest, load_manifest};
use camdeck_bridge::host::spawner::Spawner;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Finds the fake bridge next to this test or in an ancestor target folder. Newer cargo
/// runs integration tests from `build\<pkg>\<hash>\out`, where `support::bin_path` misses it.
fn fake_bridge_exe() -> std::path::PathBuf {
    let name = format!("camdeck-bridge-fake{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| support::bin_path("camdeck-bridge-fake"))
}

/// Copies the fake bridge into `<root>\fake` with a manifest and loads it.
fn fake_manifest(root: &Path) -> Manifest {
    let dir = root.join("fake");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fake_bridge_exe(), dir.join("camdeck-bridge-fake.exe")).unwrap();
    std::fs::write(
        dir.join(MANIFEST_FILE),
        "id = \"fake\"\nname = \"Fake\"\nversion = \"1.0.0\"\n\
         protocol = { min = \"1.0\", max = \"1.0\" }\n\
         exec = \"camdeck-bridge-fake.exe\"\nbrands = [\"Fake\"]\nmemory_limit_mb = 128\n",
    )
    .unwrap();
    load_manifest(&dir).unwrap()
}

fn process_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("run tasklist");
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

#[tokio::test(flavor = "multi_thread")]
async fn job_kills_child_when_handle_dropped() {
    let home = support::temp_home();
    let m = fake_manifest(home.path());
    let args = ["--hang".to_owned()];
    let child = JobSpawner::default()
        .spawn(&m, &home.path().join("data"), &args)
        .unwrap();
    let pid = child.handle.pid();
    if !process_alive(pid) {
        let code = child.handle.wait().await;
        panic!("bridge exited at once with {code:?}");
    }
    // Keep the pipes open so the bridge cannot exit on stdin EOF: only the job may kill it.
    let (stdin, stdout, stderr) = (child.stdin, child.stdout, child.stderr);
    drop(child.handle);
    let deadline = Instant::now() + Duration::from_secs(3);
    while process_alive(pid) {
        assert!(Instant::now() < deadline, "bridge {pid} survived its job");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop((stdin, stdout, stderr));
}

/// Set only in the child test process that `child_env_has_no_camdeck_vars` starts.
const ENV_PROBE: &str = "CAMDECK_ENV_PROBE";

/// Reruns `child_env_inner` in a child test process whose environment holds `CAMDECK_*`
/// variables, because edition 2024 makes `set_var` unsafe and this file forbids unsafe.
#[test]
fn child_env_has_no_camdeck_vars() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "child_env_inner",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ENV_PROBE, "1")
        .env("CAMDECK_HOME", "fake-camdeck-home")
        .env("CAMDECK_TEST_SECRET", "FAKE")
        .output()
        .expect("run child test process");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "child test failed: {stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("1 passed"),
        "inner test did not run: {stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn child_env_inner() {
    if std::env::var_os(ENV_PROBE).is_none() {
        return; // Only meaningful inside the child process started above.
    }
    assert!(std::env::var_os("CAMDECK_HOME").is_some());
    assert!(std::env::var_os("CAMDECK_TEST_SECRET").is_some());
    let home = support::temp_home();
    let m = fake_manifest(home.path());
    let data = home.path().join("data");
    let args = ["--print-env".to_owned()];
    let child = JobSpawner::default().spawn(&m, &data, &args).unwrap();
    let mut lines = BufReader::new(child.stderr).lines();
    let mut names = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            match line.strip_prefix("ENV ") {
                Some(name) => names.push(name.to_owned()),
                None if !names.is_empty() => break,
                None => {}
            }
        }
    })
    .await
    .expect("env names within 10 s");
    if names.is_empty() {
        let code = child.handle.wait().await;
        panic!("bridge printed no env names; exit code {code:?}");
    }
    child.handle.kill();
    assert!(
        !names
            .iter()
            .any(|n| n.to_ascii_uppercase().starts_with("CAMDECK")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|n| n.eq_ignore_ascii_case("SystemRoot")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|n| n.eq_ignore_ascii_case("TEMP")),
        "{names:?}"
    );
    assert!(data.join("tmp").is_dir());
}
