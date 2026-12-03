//! The shipped `bridge.toml` is a valid manifest for the core's bridge discovery.

use camdeck_bridge::host::manifest::{LoginKind, discover};

#[test]
fn bridge_manifest_is_discovered() {
    let root = tempfile::tempdir().expect("temp dir");
    // Discovery wants `<root>/<id>/bridge.toml` and the exec file next to it.
    let dir = root.path().join("ezviz");
    std::fs::create_dir(&dir).expect("bridge dir");
    std::fs::write(dir.join("bridge.toml"), include_str!("../bridge.toml")).expect("manifest");
    std::fs::write(dir.join("camdeck-bridge-ezviz.exe"), b"not a real exe").expect("exec");

    let found = discover(root.path(), &|_| true);
    assert_eq!(found.len(), 1, "{found:?}");
    let manifest = &found[0];
    assert_eq!(manifest.id, "ezviz");
    assert_eq!(manifest.name, "EZVIZ");
    assert_eq!(manifest.brands, ["EZVIZ"]);
    assert_eq!(manifest.protocol.min, "1.0");
    assert_eq!(manifest.protocol.max, "1.3");
    assert_eq!(manifest.display_name, "EZVIZ");
    assert_eq!(manifest.login, LoginKind::CaptchaSms);
    let rule = manifest.serial.as_ref().expect("serial rule");
    assert_eq!(rule.serial_of("FAKESN0001"), Some("FAKESN0001"));
    assert_eq!(
        manifest.exec.file_name().and_then(|n| n.to_str()),
        Some("camdeck-bridge-ezviz.exe")
    );
}

#[test]
fn a_disabled_bridge_is_skipped() {
    let root = tempfile::tempdir().expect("temp dir");
    let dir = root.path().join("ezviz");
    std::fs::create_dir(&dir).expect("bridge dir");
    std::fs::write(dir.join("bridge.toml"), include_str!("../bridge.toml")).expect("manifest");
    std::fs::write(dir.join("camdeck-bridge-ezviz.exe"), b"x").expect("exec");
    assert!(discover(root.path(), &|id| id != "ezviz").is_empty());
}
