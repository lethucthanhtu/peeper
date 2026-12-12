//! `scripts/check.ps1 -E2E` must fail, not skip, when the Web UI cannot be tested. The rule
//! lives in `scripts/web.ps1`; these tests dot-source it in Windows PowerShell with a scratch
//! repo folder and a PATH that does or does not hold a `pnpm`. The same way, `scripts/sync-guard.ps1`
//! (the cloud-sync check of `scripts/installer.ps1`) is run with different sync variables.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("scripts")
        .join(name)
}

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Runs `call` after dot-sourcing web.ps1, with `path` as the only PATH entry.
fn run(call: &str, path: &Path) -> Output {
    run_script("web.ps1", call, path, &[])
}

/// Same for any script in `scripts/`; `env` is set on top of the inherited environment, and a
/// sync variable not listed is removed so the test does not see the developer's own values.
fn run_script(name: &str, call: &str, path: &Path, env: &[(&str, &str)]) -> Output {
    let script = format!(". '{}'; {call}", script_path(name).display());
    Command::new(powershell())
        .env_remove("PEEPER_SYNC_URL")
        .env_remove("PEEPER_SYNC_ANON_KEY")
        .envs(env.iter().copied())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .args(["-Command", &script])
        .env("PATH", path)
        .output()
        .expect("run powershell")
}

struct Scratch {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    bin: PathBuf,
}

fn scratch(with_web: bool, with_pnpm: bool) -> Scratch {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    if with_web {
        std::fs::create_dir_all(repo.join("web")).unwrap();
        std::fs::write(repo.join("web").join("package.json"), "{}").unwrap();
    }
    if with_pnpm {
        std::fs::write(bin.join("pnpm.cmd"), "@exit /b 0\r\n").unwrap();
    }
    Scratch {
        _dir: dir,
        repo,
        bin,
    }
}

fn assert_e2e(s: &Scratch) -> Output {
    run(&format!("Assert-CamDeckE2E '{}'", s.repo.display()), &s.bin)
}

fn has_web(s: &Scratch) -> bool {
    let out = run(
        &format!(
            "if (Test-CamDeckWeb '{}') {{ 'yes' }} else {{ 'no' }}",
            s.repo.display()
        ),
        &s.bin,
    );
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim() == "yes"
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn e2e_fails_when_web_is_missing() {
    let s = scratch(false, true);
    let out = assert_e2e(&s);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("package.json"), "{}", stderr(&out));
    assert!(!has_web(&s));
}

#[test]
fn e2e_fails_when_pnpm_is_missing() {
    let s = scratch(true, false);
    let out = assert_e2e(&s);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("pnpm"), "{}", stderr(&out));
    assert!(!has_web(&s));
}

#[test]
fn e2e_goes_ahead_with_web_and_pnpm() {
    let s = scratch(true, true);
    let out = assert_e2e(&s);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(has_web(&s));
}

const SYNC_URL: &str = "https://abc.supabase.co";
const SYNC_KEY: &str = "fake-anon-key";

/// Runs the guard with the given sync variables (none are set unless listed) and arguments.
fn sync_guard(env: &[(&str, &str)], args: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    run_script(
        "sync-guard.ps1",
        &format!("Assert-CamDeckSyncBuild {args}"),
        dir.path(),
        env,
    )
}

#[test]
fn sync_guard_fails_when_both_values_are_missing() {
    let out = sync_guard(&[], "");
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("PEEPER_SYNC_URL is empty"), "{err}");
    assert!(err.contains("PEEPER_SYNC_ANON_KEY is empty"), "{err}");
    assert!(err.contains("-NoSync"), "{err}");
}

#[test]
fn sync_guard_fails_when_one_value_is_missing_or_blank() {
    let out = sync_guard(&[("PEEPER_SYNC_URL", SYNC_URL)], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("PEEPER_SYNC_ANON_KEY is empty"));
    let out = sync_guard(
        &[
            ("PEEPER_SYNC_URL", SYNC_URL),
            ("PEEPER_SYNC_ANON_KEY", "   "),
        ],
        "",
    );
    assert!(!out.status.success());
    let out = sync_guard(&[("PEEPER_SYNC_ANON_KEY", SYNC_KEY)], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("PEEPER_SYNC_URL is empty"));
}

#[test]
fn sync_guard_rejects_what_the_app_would_drop_without_printing_it() {
    // The app's SyncConfig::new returns None for each of these.
    for bad in [
        "http://abc.supabase.co",
        "abc.supabase.co",
        "https://",
        "https://abc.supabase.co/rest/v1",
        "https://user@abc.supabase.co",
        "https://abc.supabase.co:0",
        "https://abc.supabase.co:99999",
        "https://.abc.co",
        "https://abc.co.",
        "https://-abc.co",
        "HTTPS://abc.co",
        "https://\u{130}x.co",
        "https://x.co\n/",
        "https://x.co:\u{668}\u{660}",
    ] {
        let out = sync_guard(
            &[("PEEPER_SYNC_URL", bad), ("PEEPER_SYNC_ANON_KEY", SYNC_KEY)],
            "",
        );
        assert!(!out.status.success(), "{bad} passed");
        let err = stderr(&out);
        assert!(err.contains("not a valid https://"), "{bad}: {err}");
        assert!(!err.contains(SYNC_KEY), "key printed: {err}");
        assert!(bad.len() < 12 || !err.contains(bad), "url printed: {err}");
    }
}

#[test]
fn sync_guard_rejects_keys_the_app_would_drop() {
    let too_long = "k".repeat(4097);
    // "a b" has a space; U+212A (Kelvin sign) is not printable ASCII although it folds to "k".
    for bad in ["a b", too_long.as_str(), "\u{212a}", "k\u{212a}"] {
        let out = sync_guard(
            &[("PEEPER_SYNC_URL", SYNC_URL), ("PEEPER_SYNC_ANON_KEY", bad)],
            "",
        );
        assert!(!out.status.success(), "key of {} chars passed", bad.len());
        let err = stderr(&out);
        assert!(err.contains("not a valid key"), "{err}");
        assert!(bad.len() < 4 || !err.contains(bad), "key printed");
    }
}

#[test]
fn sync_guard_passes_with_both_values() {
    for url in [
        SYNC_URL,
        "  https://abc.supabase.co/ ",
        "https://localhost:8443",
    ] {
        let out = sync_guard(
            &[("PEEPER_SYNC_URL", url), ("PEEPER_SYNC_ANON_KEY", SYNC_KEY)],
            "",
        );
        assert!(out.status.success(), "{url}: {}", stderr(&out));
    }
    // The app trims the key, and accepts one of exactly 4096 characters.
    let longest = "k".repeat(4096);
    for key in ["  k  ", longest.as_str()] {
        let out = sync_guard(
            &[("PEEPER_SYNC_URL", SYNC_URL), ("PEEPER_SYNC_ANON_KEY", key)],
            "",
        );
        assert!(
            out.status.success(),
            "key of {} chars: {}",
            key.len(),
            stderr(&out)
        );
    }
}

#[test]
fn sync_guard_no_sync_passes_with_a_warning_and_no_values() {
    let out = sync_guard(&[], "-NoSync");
    assert!(out.status.success(), "{}", stderr(&out));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("without cloud sync"), "{text}");
}
