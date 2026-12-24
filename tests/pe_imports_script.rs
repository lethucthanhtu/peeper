//! `scripts/installer.ps1` refuses to build an MSI whose binaries need a DLL that a clean Windows
//! lacks (the VC++ Redistributable's `vcruntime140.dll`, say). The check lives in
//! `scripts/pe-imports.ps1`; these tests run it in Windows PowerShell on a copy of this test exe,
//! as built and with one import name patched. The unpatched copy passing also proves that
//! `.cargo/config.toml` links the static CRT.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("scripts")
        .join("pe-imports.ps1")
}

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Runs `call` after dot-sourcing pe-imports.ps1.
fn run(call: &str) -> Output {
    let script = format!(". '{}'; {call}", script_path().display());
    Command::new(powershell())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .output()
        .expect("run powershell")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Copies this test exe into a fresh folder as `app.exe`. With `rename`, every import of
/// KERNEL32.dll is renamed to that 12-character DLL name instead.
fn stage(rename: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    if let Some(name) = rename {
        let to = format!("{name}\0");
        assert_eq!(to.len(), 13, "the new name must fit over KERNEL32.dll");
        let mut patched = 0;
        for from in [&b"KERNEL32.dll\0"[..], &b"kernel32.dll\0"[..]] {
            let mut i = 0;
            while let Some(at) = exe[i..].windows(from.len()).position(|w| w == from) {
                exe[i + at..i + at + from.len()].copy_from_slice(to.as_bytes());
                i += at + from.len();
                patched += 1;
            }
        }
        assert!(patched > 0, "test exe imports no kernel32.dll");
    }
    std::fs::write(dir.path().join("app.exe"), exe).unwrap();
    dir
}

fn assert_shipped(dir: &Path) -> Output {
    run(&format!("Assert-CamDeckShippedImports '{}'", dir.display()))
}

#[test]
fn reads_the_imports_of_this_exe_without_the_vc_runtime() {
    let dir = stage(None);
    let out = run(&format!(
        "(Get-CamDeckPeImports '{}').Dlls -join ','",
        dir.path().join("app.exe").display()
    ));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let dlls = text(&out.stdout).to_ascii_lowercase();
    assert!(dlls.contains("kernel32.dll"), "{dlls}");
    assert!(!dlls.contains("vcruntime"), "static CRT expected: {dlls}");
}

#[test]
fn passes_a_folder_that_needs_only_windows_dlls() {
    let dir = stage(None);
    let out = assert_shipped(dir.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("imports ok: app.exe"));
}

/// The caller may spell the folder differently from how Windows lists its files: a CI runner's
/// temp folder is the 8.3 name `C:\Users\RUNNER~1`. A `..` gives the same mismatch on every drive.
#[test]
fn names_a_binary_relative_to_a_folder_that_is_not_in_its_full_form() {
    let dir = stage(None);
    let sub = dir.path().join("a-sub-folder");
    std::fs::create_dir(&sub).unwrap();
    let out = assert_shipped(&sub.join(".."));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.contains("imports ok: app.exe"), "{stdout}");
}

#[test]
fn fails_on_a_vc_runtime_dll_even_when_the_build_pc_has_it() {
    let dir = stage(Some("msvcp140.dll"));
    let out = assert_shipped(dir.path());
    assert!(!out.status.success());
    let err = text(&out.stderr);
    assert!(err.contains("app.exe needs msvcp140.dll"), "{err}");
}

#[test]
fn fails_on_a_dll_that_is_not_shipped_and_passes_once_it_is() {
    let dir = stage(Some("peeperx1.dll"));
    let out = assert_shipped(dir.path());
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("app.exe needs peeperx1.dll"));

    std::fs::copy(dir.path().join("app.exe"), dir.path().join("peeperx1.dll")).unwrap();
    let out = assert_shipped(dir.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
}
