//! Runs the camdeck-bridge/1 conformance suite (17 checks) against this bridge in fake
//! mode. The runner is a binary of `camdeck-bridge-testkit`, so it only exists after
//! `cargo build --workspace` (or `-p camdeck-bridge-testkit`). When it is missing the test
//! skips, unless `CAMDECK_REQUIRE_CONFORMANCE` is set (CI sets it).

use std::path::PathBuf;
use std::process::Command;

fn runner() -> Option<PathBuf> {
    // The runner is a sibling of this package's own binary in target/<profile>/. Test
    // executables live elsewhere (cargo's build-dir layout), so do not derive it from them.
    let bridge = PathBuf::from(env!("CARGO_BIN_EXE_camdeck-bridge-ezviz"));
    let name = format!("camdeck-bridge-conformance{}", std::env::consts::EXE_SUFFIX);
    let path = bridge.parent()?.join(name);
    path.is_file().then_some(path)
}

#[test]
fn passes_conformance() {
    let Some(runner) = runner() else {
        assert!(
            std::env::var_os("CAMDECK_REQUIRE_CONFORMANCE").is_none(),
            "camdeck-bridge-conformance is not built; run `cargo build --workspace` first"
        );
        eprintln!("skipped: camdeck-bridge-conformance is not built");
        return;
    };
    let out = Command::new(runner)
        .arg("--bridge")
        .arg(env!("CARGO_BIN_EXE_camdeck-bridge-ezviz"))
        .arg("--fixture")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fake.json"))
        .output()
        .expect("conformance runner starts");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(stdout.matches("PASS").count(), 17, "{stdout}");
    assert!(!stdout.contains("FAIL"), "{stdout}");
}
