//! Owner: T13. `bridge.toml` manifest parsing, validation and discovery (bp §2.1).

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

/// The manifest file name inside each bridge directory.
pub const MANIFEST_FILE: &str = "bridge.toml";

/// The core caps a bridge's process memory at this many MiB (bp §2.1).
pub const MAX_MEMORY_LIMIT_MB: u32 = 256;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProtocolRange {
    pub min: String,
    pub max: String,
}

/// How the user signs in to a bridge (manifest v2, bp §2.1). The app shows the sign-in
/// entry and the extra steps from this, never from the bridge id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginKind {
    /// No account: the bridge finds its cameras by itself.
    None,
    /// User name and password.
    #[default]
    Password,
    /// Password, then a CAPTCHA picture and an SMS code when the cloud asks for them.
    CaptchaSms,
    /// An application key and secret from the vendor's developer console.
    AppKey,
}

impl LoginKind {
    /// The bridge has accounts, so the app offers a sign-in entry.
    pub fn has_accounts(self) -> bool {
        self != Self::None
    }

    /// The sign-in may show a CAPTCHA picture.
    pub fn shows_captcha(self) -> bool {
        self == Self::CaptchaSms
    }
}

/// How to read a camera serial from a vendor device id (the part after `<bridge>:`), for
/// matching a cloud device with its LAN twin when `devices.list` has no `serial`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SerialRule {
    /// Removed from the front of the vendor id; the rest is the serial.
    #[serde(default)]
    pub strip_prefix: String,
}

impl SerialRule {
    /// The serial inside `vendor_id`, or `None` when the prefix is missing or nothing is left.
    pub fn serial_of<'a>(&self, vendor_id: &'a str) -> Option<&'a str> {
        vendor_id
            .strip_prefix(self.strip_prefix.as_str())
            .filter(|s| !s.is_empty())
    }
}

/// A validated bridge manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub protocol: ProtocolRange,
    /// Absolute, canonical path of the executable; always inside the manifest directory.
    pub exec: PathBuf,
    pub brands: Vec<String>,
    pub memory_limit_mb: Option<u32>,
    /// The brand name shown in the UI ("Sign in to …"); `name` when the manifest has none.
    pub display_name: String,
    /// An optional i18n catalogue key for the bridge name; the app falls back to
    /// `display_name` when it does not know the key.
    pub i18n_key: Option<String>,
    pub serial: Option<SerialRule>,
    pub login: LoginKind,
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("cannot read manifest: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid manifest: {0}")]
    Parse(String),
    #[error("invalid bridge id {0:?}")]
    InvalidId(String),
    #[error("exec resolves outside the manifest directory")]
    ExecOutsideDir,
    #[error("memory_limit_mb {0} is not in 1..={MAX_MEMORY_LIMIT_MB}")]
    MemoryLimit(u32),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    id: String,
    name: String,
    version: String,
    protocol: ProtocolRange,
    exec: PathBuf,
    #[serde(default)]
    brands: Vec<String>,
    memory_limit_mb: Option<u32>,
    display_name: Option<String>,
    i18n_key: Option<String>,
    serial: Option<SerialRule>,
    #[serde(default)]
    login: LoginKind,
}

/// Reads and validates `<dir>\bridge.toml`.
pub fn load_manifest(dir: &Path) -> Result<Manifest, ManifestError> {
    let text = std::fs::read_to_string(dir.join(MANIFEST_FILE))?;
    let raw: RawManifest =
        toml::from_str(&text).map_err(|e| ManifestError::Parse(e.to_string()))?;
    if !valid_id(&raw.id) {
        return Err(ManifestError::InvalidId(raw.id));
    }
    if let Some(mb) = raw.memory_limit_mb
        && !(1..=MAX_MEMORY_LIMIT_MB).contains(&mb)
    {
        return Err(ManifestError::MemoryLimit(mb));
    }
    // Lexical check first so a missing `..\x.exe` is still reported as outside.
    let lexically_inside = raw
        .exec
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !lexically_inside {
        return Err(ManifestError::ExecOutsideDir);
    }
    // Canonical check catches symlinks and junctions that point elsewhere.
    let root = std::fs::canonicalize(dir)?;
    let exec = std::fs::canonicalize(dir.join(&raw.exec))?;
    if !exec.starts_with(&root) || exec == root {
        return Err(ManifestError::ExecOutsideDir);
    }
    let display_name = raw
        .display_name
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| raw.name.clone());
    Ok(Manifest {
        id: raw.id,
        name: raw.name,
        version: raw.version,
        protocol: raw.protocol,
        exec: strip_verbatim(exec),
        brands: raw.brands,
        memory_limit_mb: raw.memory_limit_mb,
        display_name,
        i18n_key: raw.i18n_key,
        serial: raw.serial,
        login: raw.login,
    })
}

/// Every valid manifest in a direct subfolder of `bridges_root` whose folder name equals its
/// id and whose id is `enabled`, sorted by id. Invalid manifests are logged and skipped.
pub fn discover(bridges_root: &Path, enabled: &dyn Fn(&str) -> bool) -> Vec<Manifest> {
    let Ok(entries) = std::fs::read_dir(bridges_root) else {
        return Vec::new();
    };
    let mut out: Vec<Manifest> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let dir = e.path();
            match load_manifest(&dir) {
                Ok(m) if e.file_name().to_str() == Some(m.id.as_str()) => Some(m),
                Ok(m) => {
                    tracing::warn!(id = %m.id, "bridge folder name does not match its id; skipped");
                    None
                }
                Err(ManifestError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => {
                    tracing::warn!(dir = %dir.display(), %err, "invalid bridge manifest; skipped");
                    None
                }
            }
        })
        .filter(|m| enabled(&m.id))
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// `^[a-z][a-z0-9-]{1,31}$`.
fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=32).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// `\\?\C:\x` → `C:\x`; UNC and other verbatim forms are kept as they are.
fn strip_verbatim(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_manifest(dir: &Path, id: &str, exec: &str, extra: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            format!(
                "id = \"{id}\"\nname = \"Fake\"\nversion = \"1.0.0\"\n\
                 protocol = {{ min = \"1.0\", max = \"1.0\" }}\n\
                 exec = '{exec}'\nbrands = [\"Fake\"]\n{extra}"
            ),
        )
        .unwrap();
    }

    fn bridge_dir(root: &Path, id: &str) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.exe"), b"MZ").unwrap();
        dir
    }

    #[test]
    fn manifest_loads_valid_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        write_manifest(&dir, "fake", "b.exe", "memory_limit_mb = 128\n");
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.id, "fake");
        assert_eq!(m.memory_limit_mb, Some(128));
        assert_eq!(m.protocol.min, "1.0");
        assert!(m.exec.is_absolute() && m.exec.ends_with("b.exe"));
        assert!(!m.exec.to_string_lossy().starts_with(r"\\?\"));
    }

    #[test]
    fn v1_manifest_gets_v2_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        write_manifest(&dir, "fake", "b.exe", "");
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.display_name, "Fake");
        assert_eq!(m.i18n_key, None);
        assert_eq!(m.serial, None);
        assert_eq!(m.login, LoginKind::Password);
        assert!(m.login.has_accounts() && !m.login.shows_captcha());
    }

    #[test]
    fn v2_manifest_fields_parse() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        write_manifest(
            &dir,
            "fake",
            "b.exe",
            "display_name = \"Fake Cloud\"
i18n_key = \"bridge.fake\"
             login = \"captcha_sms\"
serial = { strip_prefix = \"fake:\" }
",
        );
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.display_name, "Fake Cloud");
        assert_eq!(m.i18n_key.as_deref(), Some("bridge.fake"));
        assert_eq!(m.login, LoginKind::CaptchaSms);
        assert!(m.login.shows_captcha());
        let rule = m.serial.unwrap();
        assert_eq!(rule.serial_of("fake:FAKESN0001"), Some("FAKESN0001"));
        assert_eq!(rule.serial_of("fake:"), None);
        assert_eq!(rule.serial_of("other"), None);
        assert_eq!(
            SerialRule::default().serial_of("FAKESN0001"),
            Some("FAKESN0001")
        );
        for (text, kind) in [("none", LoginKind::None), ("app_key", LoginKind::AppKey)] {
            write_manifest(
                &dir,
                "fake",
                "b.exe",
                &format!(
                    "login = \"{text}\"
"
                ),
            );
            assert_eq!(load_manifest(&dir).unwrap().login, kind);
        }
        assert!(!LoginKind::None.has_accounts());
    }

    #[test]
    fn v2_manifest_rejects_unknown_values() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        for extra in [
            "login = \"oauth\"
",
            "serial = { regex = \".*\" }
",
            "unknown_key = 1
",
        ] {
            write_manifest(&dir, "fake", "b.exe", extra);
            assert!(
                matches!(load_manifest(&dir), Err(ManifestError::Parse(_))),
                "{extra:?}"
            );
        }
        write_manifest(
            &dir,
            "fake",
            "b.exe",
            "display_name = \" \"
",
        );
        assert_eq!(load_manifest(&dir).unwrap().display_name, "Fake");
    }

    #[test]
    fn manifest_rejects_exec_outside_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        std::fs::write(tmp.path().join("evil.exe"), b"MZ").unwrap();
        write_manifest(&dir, "fake", r"..\evil.exe", "");
        assert!(matches!(
            load_manifest(&dir),
            Err(ManifestError::ExecOutsideDir)
        ));
        let abs = tmp.path().join("evil.exe");
        write_manifest(&dir, "fake", &abs.to_string_lossy(), "");
        assert!(matches!(
            load_manifest(&dir),
            Err(ManifestError::ExecOutsideDir)
        ));
    }

    #[test]
    fn manifest_rejects_memory_limit_300() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        write_manifest(&dir, "fake", "b.exe", "memory_limit_mb = 300\n");
        assert!(matches!(
            load_manifest(&dir),
            Err(ManifestError::MemoryLimit(300))
        ));
    }

    #[test]
    fn manifest_rejects_memory_limit_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        write_manifest(&dir, "fake", "b.exe", "memory_limit_mb = 0\n");
        assert!(matches!(
            load_manifest(&dir),
            Err(ManifestError::MemoryLimit(0))
        ));
    }

    #[test]
    fn manifest_rejects_bad_id() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = bridge_dir(tmp.path(), "fake");
        for id in ["../x", "UPPER", "", "a", "9abc", &"a".repeat(33)] {
            write_manifest(&dir, id, "b.exe", "");
            assert!(
                matches!(load_manifest(&dir), Err(ManifestError::InvalidId(_))),
                "{id:?}"
            );
        }
        write_manifest(&dir, &"a".repeat(32), "b.exe", "");
        assert!(load_manifest(&dir).is_ok());
    }

    #[test]
    fn discover_filters_sorts_and_skips_invalid() {
        let tmp = tempfile::tempdir().unwrap();
        for id in ["zeta", "alpha", "off"] {
            write_manifest(&bridge_dir(tmp.path(), id), id, "b.exe", "");
        }
        write_manifest(
            &bridge_dir(tmp.path(), "bad"),
            "bad",
            "b.exe",
            "memory_limit_mb = 999\n",
        );
        write_manifest(&bridge_dir(tmp.path(), "other"), "mismatch", "b.exe", "");
        bridge_dir(tmp.path(), "empty");
        let found = discover(tmp.path(), &|id| id != "off");
        let ids: Vec<_> = found.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["alpha", "zeta"]);
        assert!(discover(&tmp.path().join("missing"), &|_| true).is_empty());
    }
}
