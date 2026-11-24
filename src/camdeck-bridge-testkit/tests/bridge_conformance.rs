//! Owner: T12. Runs the conformance suite against camdeck-bridge-fake.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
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
fn fake_bridge_passes_every_check() {
    let out = conformance(&[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(
        stdout.matches("PASS").count(),
        camdeck_bridge_testkit::conformance::checks::CHECK_COUNT,
        "{stdout}"
    );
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

/// BR-04: Check 4 must fail when a bridge replies to notifications.
/// Needs the planned fake fault `--reply-to-notifications` (answers every unknown
/// notification with an `id: null` -32601 error). Until it exists the fake rejects the flag
/// and Check 4 fails for another reason, so the message is asserted too.
#[test]
fn reply_to_notifications_fails_check_4() {
    let out = conformance(&["--only", "4", "--bridge-arg", "--reply-to-notifications"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{stdout}");
    let line = stdout
        .lines()
        .find(|l| l.starts_with("FAIL 4"))
        .unwrap_or("");
    assert!(
        line.contains("notification") && line.contains("null"),
        "Check 4 must name the answered notification and the null id: {stdout}"
    );
}

/// BR-08: Check 12 must fail when the bridge exits non-zero on stdin EOF.
/// Needs the planned fake fault `--crash-on-eof` (exit code 101 on EOF instead of 0). Until it
/// exists the fake rejects the flag and Check 12 fails for another reason, so the exit code
/// is asserted in the message too.
#[test]
fn crash_on_eof_fails_check_12() {
    let out = conformance(&["--only", "12", "--bridge-arg", "--crash-on-eof"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{stdout}");
    let line = stdout
        .lines()
        .find(|l| l.starts_with("FAIL 12"))
        .unwrap_or("");
    assert!(
        line.contains("101"),
        "Check 12 must report the non-zero exit code: {stdout}"
    );
}
