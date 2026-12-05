//! `scripts/check.ps1 -E2E` must fail, not skip, when the Web UI cannot be tested. The rule
//! lives in `scripts/web.ps1`; these tests dot-source it in Windows PowerShell with a scratch
//! repo folder and a PATH that does or does not hold a `pnpm`.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn web_ps1() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("scripts")
        .join("web.ps1")
}

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Runs `call` after dot-sourcing web.ps1, with `path` as the only PATH entry.
fn run(call: &str, path: &Path) -> Output {
    let script = format!(". '{}'; {call}", web_ps1().display());
    Command::new(powershell())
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
