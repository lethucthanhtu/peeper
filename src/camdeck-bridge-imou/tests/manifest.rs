//! Validates that `bridge.toml` is discovered and parsed correctly by the core host loader.

use camdeck_bridge::host::manifest::{LoginKind, discover};

#[test]
fn bridge_manifest_is_discovered() {
    let root = tempfile::tempdir().expect("temp dir");
    let dir = root.path().join("imou");
    std::fs::create_dir(&dir).expect("bridge dir");
    std::fs::write(dir.join("bridge.toml"), include_str!("../bridge.toml")).expect("manifest");
    std::fs::write(dir.join("camdeck-bridge-imou.exe"), b"not a real exe").expect("exec");

    let found = discover(root.path(), &|_| true);
    assert_eq!(found.len(), 1, "{found:?}");
    let manifest = &found[0];
    assert_eq!(manifest.id, "imou");
    assert_eq!(manifest.name, "Imou");
    assert_eq!(manifest.brands, ["Imou", "Dahua", "Lechange"]);
    assert_eq!(manifest.protocol.min, "1.0");
    assert_eq!(manifest.protocol.max, "1.3");
    assert_eq!(manifest.display_name, "Imou");
    assert_eq!(manifest.login, LoginKind::AppKey);
    let rule = manifest.serial.as_ref().expect("serial rule");
    assert_eq!(rule.serial_of("9H03FA9PAZ5E821"), Some("9H03FA9PAZ5E821"));
    assert_eq!(
        manifest.exec.file_name().and_then(|n| n.to_str()),
        Some("camdeck-bridge-imou.exe")
    );
}
