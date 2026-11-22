//! Owner: T12. Runs the conformance suite against camdeck-bridge-fake.
#![forbid(unsafe_code)]

use std::process::{Command, Output};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/fake-account.json"
);

fn conformance(extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_camdeck-bridge-conformance"))
        .args([
            "--bridge",
            env!("CARGO_BIN_EXE_camdeck-bridge-fake"),
            "--fixture",
            FIXTURE,
        ])
        .args(extra)
        .output()
        .expect("conformance runner starts")
}

#[test]
fn fake_bridge_passes_all_12() {
    let out = conformance(&[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(stdout.matches("PASS").count(), 12, "{stdout}");
    assert!(!stdout.contains("FAIL"), "{stdout}");
}

#[test]
fn leaky_bridge_fails_check_8() {
    let out = conformance(&["--only", "8", "--bridge-arg", "--leak-secret"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{stdout}");
    assert!(stdout.contains("FAIL 8"), "{stdout}");
}

#[test]
fn only_runs_one_check() {
    let out = conformance(&["--only", "11"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert!(stdout.starts_with("PASS 11 "), "{stdout}");
}

#[test]
fn garbage_on_stdout_fails_framing() {
    let out = conformance(&["--only", "1", "--bridge-arg", "--stdout-garbage"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{stdout}");
    assert!(stdout.contains("FAIL 1"), "{stdout}");
}
