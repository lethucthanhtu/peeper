//! Load and save with corrupt-file backup.
//!
//! - Missing file: defaults.
//! - Unparsable file (bad TOML, wrong types, bad `version`): renamed to
//!   `<name>.bak-YYYYMMDD-HHMMSS` (UTC; `-2`, `-3`, … if taken), the newest 3 backups are kept,
//!   defaults load and `backup` names the file for the banner.
//! - Newer `version`: parsed best-effort and opened read-only; saving it is refused.
//! - Unknown keys: tolerated, reported as one warning (and one WARN log line).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use camdeck_core::accounts::{BridgeAccountMeta, BridgeAccountStore};
use camdeck_core::error::Error;
use camdeck_core::sync::lock;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::atomic::write_atomic;
use crate::migrate::{MigrateError, migrate};
use crate::model::AccountMeta;
pub use crate::model::{Config, Layout};
use crate::paths::DataDir;

const KEEP_BACKUPS: usize = 3;

#[derive(Debug)]
pub struct LoadOutcome<T> {
    pub value: T,
    /// The file was written by a newer CamDeck (or could not be read); saves are refused.
    pub read_only: bool,
    /// Where a corrupt file was moved to.
    pub backup: Option<PathBuf>,
    /// Human-readable notes, e.g. unknown keys that were ignored.
    pub warnings: Vec<String>,
}

impl<T: Default> LoadOutcome<T> {
    fn defaults() -> Self {
        LoadOutcome {
            value: T::default(),
            read_only: false,
            backup: None,
            warnings: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("the file was written by a newer CamDeck and is open read-only")]
    ReadOnly,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug)]
pub struct ConfigStore {
    dir: DataDir,
    config_read_only: AtomicBool,
    layout_read_only: AtomicBool,
    /// Serialises `config.toml` read-modify-write cycles ([`Self::modify_config`]) across
    /// threads (ADR-U02): the UI's `Effect::SaveConfig` and bridge account updates both go
    /// through it instead of a mutex the caller must remember to take.
    write_lock: Mutex<()>,
}

impl ConfigStore {
    pub fn new(dir: DataDir) -> ConfigStore {
        ConfigStore {
            dir,
            config_read_only: AtomicBool::new(false),
            layout_read_only: AtomicBool::new(false),
            write_lock: Mutex::new(()),
        }
    }

    pub fn data_dir(&self) -> &DataDir {
        &self.dir
    }

    /// Loads `config.toml`. Storage folders saved with doubled separators (an escaped path
    /// pasted or imported earlier) come back with single ones; the next save writes them clean.
    pub fn load_config(&self) -> LoadOutcome<Config> {
        let mut o: LoadOutcome<Config> = load_file(&self.dir.config(), &self.config_read_only);
        let c = &mut o.value;
        for dir in [
            &mut c.snapshots.dir,
            &mut c.recordings.dir,
            &mut c.recordings.clip_dir,
        ]
        .into_iter()
        .flatten()
        {
            *dir = crate::paths::collapse_separators(dir);
        }
        o
    }

    pub fn load_layout(&self) -> LoadOutcome<Layout> {
        load_file(&self.dir.layout(), &self.layout_read_only)
    }

    pub fn save_config(&self, c: &Config) -> Result<(), SaveError> {
        save_file(&self.dir, &self.dir.config(), &self.config_read_only, c)
    }

    pub fn save_layout(&self, l: &Layout) -> Result<(), SaveError> {
        save_file(&self.dir, &self.dir.layout(), &self.layout_read_only, l)
    }

    /// Loads `config.toml`, lets `f` mutate it, then saves it, holding [`Self::write_lock`]
    /// for the whole cycle so concurrent callers never interleave a read and a write.
    pub fn modify_config(&self, f: impl FnOnce(&mut Config)) -> Result<(), SaveError> {
        let _guard = lock(&self.write_lock);
        let mut config = self.load_config().value;
        f(&mut config);
        self.save_config(&config)
    }
}

fn save_error(e: SaveError) -> Error {
    match e {
        SaveError::ReadOnly => Error::Io("config.toml is read-only".into()),
        SaveError::Io(e) => Error::Io(e.kind().to_string()),
    }
}

impl BridgeAccountStore for ConfigStore {
    fn accounts(&self, bridge_id: &str) -> Vec<BridgeAccountMeta> {
        self.load_config()
            .value
            .bridges
            .get(bridge_id)
            .map(|b| {
                b.accounts
                    .iter()
                    .map(|a| BridgeAccountMeta {
                        account_id: a.account_id.clone(),
                        display_name: a.display_name.clone().unwrap_or_default(),
                        credential_refs: a.credential_refs.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn save_account(&self, bridge_id: &str, meta: BridgeAccountMeta) -> Result<(), Error> {
        self.modify_config(|c| {
            let accounts = &mut c.bridges.entry(bridge_id.to_owned()).or_default().accounts;
            let entry = AccountMeta {
                account_id: meta.account_id,
                display_name: (!meta.display_name.is_empty()).then_some(meta.display_name),
                credential_refs: meta.credential_refs,
            };
            match accounts
                .iter_mut()
                .find(|a| a.account_id == entry.account_id)
            {
                Some(a) => *a = entry,
                None => accounts.push(entry),
            }
        })
        .map_err(save_error)
    }

    fn remove_account(&self, bridge_id: &str, account_id: &str) -> Result<(), Error> {
        self.modify_config(|c| {
            if let Some(b) = c.bridges.get_mut(bridge_id) {
                b.accounts.retain(|a| a.account_id != account_id);
            }
        })
        .map_err(save_error)
    }
}

enum Parsed<T> {
    Ok { value: T, unknown: Vec<String> },
    Newer { value: T, version: u32 },
}

fn parse<T: Serialize + DeserializeOwned + Default>(bytes: Vec<u8>) -> Result<Parsed<T>, String> {
    let text = String::from_utf8(bytes).map_err(|_| "file is not valid UTF-8".to_owned())?;
    let table: toml::Table = toml::from_str(&text).map_err(|e| e.message().to_owned())?;
    match migrate(table.clone()) {
        Ok(migrated) => {
            let input = toml::Value::Table(migrated);
            let value: T = input
                .clone()
                .try_into()
                .map_err(|e: toml::de::Error| e.message().to_owned())?;
            let known = toml::Value::try_from(&value).map_err(|e| e.to_string())?;
            let mut unknown = Vec::new();
            unknown_keys(&input, &known, "", &mut unknown);
            Ok(Parsed::Ok { value, unknown })
        }
        Err(MigrateError::Newer(version)) => {
            let value = toml::Value::Table(table).try_into().unwrap_or_default();
            Ok(Parsed::Newer { value, version })
        }
        Err(e @ MigrateError::InvalidVersion) => Err(e.to_string()),
    }
}

/// Fuzz and corpus-test entry: the config and layout load path on raw file bytes.
#[doc(hidden)]
pub fn exercise_parse(bytes: &[u8]) {
    let _ = parse::<Config>(bytes.to_vec());
    let _ = parse::<Layout>(bytes.to_vec());
}

/// Keys present in `input` but not produced by re-serializing the parsed value.
fn unknown_keys(input: &toml::Value, known: &toml::Value, prefix: &str, out: &mut Vec<String>) {
    match (input, known) {
        (toml::Value::Table(i), toml::Value::Table(k)) => {
            for (key, v) in i {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                match k.get(key) {
                    Some(kv) => unknown_keys(v, kv, &path, out),
                    None => out.push(path),
                }
            }
        }
        (toml::Value::Array(i), toml::Value::Array(k)) => {
            for (n, (iv, kv)) in i.iter().zip(k).enumerate() {
                unknown_keys(iv, kv, &format!("{prefix}[{n}]"), out);
            }
        }
        _ => {}
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn load_file<T: Serialize + DeserializeOwned + Default>(
    path: &Path,
    latch: &AtomicBool,
) -> LoadOutcome<T> {
    let outcome = load_inner(path);
    latch.store(outcome.read_only, Ordering::SeqCst);
    outcome
}

fn load_inner<T: Serialize + DeserializeOwned + Default>(path: &Path) -> LoadOutcome<T> {
    let name = file_name(path);
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return LoadOutcome::defaults(),
        Err(e) => {
            // Never overwrite a file we could not read.
            tracing::warn!(file = %name, error = %e, "cannot read file; opening read-only");
            let mut o = LoadOutcome::defaults();
            o.read_only = true;
            o.warnings.push(format!("{name}: cannot read file: {e}"));
            return o;
        }
    };
    match parse::<T>(bytes) {
        Ok(Parsed::Ok { value, unknown }) => {
            let mut warnings = Vec::new();
            if !unknown.is_empty() {
                let keys = unknown.join(", ");
                tracing::warn!(file = %name, keys = %keys, "unknown keys ignored");
                warnings.push(format!("{name}: unknown keys ignored: {keys}"));
            }
            LoadOutcome {
                value,
                read_only: false,
                backup: None,
                warnings,
            }
        }
        Ok(Parsed::Newer { value, version }) => {
            tracing::warn!(file = %name, version, "file is from a newer CamDeck; opening read-only");
            LoadOutcome {
                value,
                read_only: true,
                backup: None,
                warnings: Vec::new(),
            }
        }
        Err(reason) => {
            let mut o = LoadOutcome::defaults();
            match backup_corrupt(path) {
                Ok(bak) => {
                    tracing::warn!(file = %name, reason = %reason, backup = %bak.display(),
                        "corrupt file backed up; defaults loaded");
                    o.backup = Some(bak);
                }
                Err(e) => {
                    tracing::warn!(file = %name, error = %e, "corrupt file could not be backed up; opening read-only");
                    o.read_only = true;
                    o.warnings
                        .push(format!("{name}: corrupt file could not be backed up: {e}"));
                }
            }
            o
        }
    }
}

fn backup_corrupt(path: &Path) -> io::Result<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let prefix = format!("{}.bak-", file_name(path));
    let fmt = time::macros::format_description!("[year][month][day]-[hour][minute][second]");
    let stamp = time::OffsetDateTime::now_utc()
        .format(&fmt)
        .map_err(io::Error::other)?;
    let base = format!("{prefix}{stamp}");
    let mut bak = dir.join(&base);
    let mut n = 2;
    while bak.exists() {
        bak = dir.join(format!("{base}-{n}"));
        n += 1;
    }
    std::fs::rename(path, &bak)?;
    prune_backups(dir, &prefix, &bak)?;
    Ok(bak)
}

/// Keeps the newest [`KEEP_BACKUPS`], ordered by the `YYYYMMDD-HHMMSS` stamp in the file name
/// (not the file's mtime, which a rename preserves), then the numeric `-N` suffix. The backup
/// just created (`keep`) is never removed.
fn prune_backups(dir: &Path, prefix: &str, keep: &Path) -> io::Result<()> {
    let keep_name = file_name(keep);
    let mut found = Vec::new();
    let mut total = 0usize;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(prefix) else {
            continue;
        };
        total += 1;
        if name == keep_name {
            continue;
        }
        // The stamp is fixed width (15 chars); a first backup has no suffix (counts as 1).
        let (stamp, suffix) = match (rest.get(..15), rest.get(15..)) {
            (Some(s), Some(r)) => (s.to_owned(), r),
            _ => (rest.to_owned(), ""),
        };
        let n = suffix
            .strip_prefix('-')
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1);
        found.push((stamp, n, name, entry.path()));
    }
    found.sort();
    let excess = total.saturating_sub(KEEP_BACKUPS);
    for (_, _, _, p) in found.into_iter().take(excess) {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

fn save_file<T: Serialize>(
    dir: &DataDir,
    path: &Path,
    latch: &AtomicBool,
    value: &T,
) -> Result<(), SaveError> {
    if latch.load(Ordering::SeqCst) {
        return Err(SaveError::ReadOnly);
    }
    let text = toml::to_string(value).map_err(io::Error::other)?;
    std::fs::create_dir_all(dir.root())?;
    write_atomic(path, text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CameraConfig;
    use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
    use std::path::Path;

    fn store() -> (tempfile::TempDir, ConfigStore) {
        let t = tempfile::tempdir().unwrap();
        let d = DataDir::resolve(Some(t.path().into()), Path::new("E:\\unused"));
        (t, ConfigStore::new(d))
    }

    fn cam(name: &str) -> CameraConfig {
        CameraConfig::new(
            DeviceId::lan("6f1c"),
            name,
            ProviderId::from("lan"),
            PresetKey::from("ezviz-h8c"),
            "192.168.1.20",
        )
    }

    fn backups(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("config.toml.bak-"))
            .collect()
    }

    #[test]
    fn missing_file_loads_defaults() {
        let (_t, s) = store();
        let o = s.load_config();
        assert_eq!(o.value, Config::default());
        assert!(!o.read_only && o.backup.is_none() && o.warnings.is_empty());
        assert_eq!(s.load_layout().value, Layout::default());
    }

    #[test]
    fn roundtrip_vietnamese_name() {
        let (_t, s) = store();
        let mut c = Config::default();
        c.camera.push(cam("Cổng trước"));
        s.save_config(&c).unwrap();
        let s2 = ConfigStore::new(s.data_dir().clone());
        let o = s2.load_config();
        assert_eq!(o.value, c);
        assert!(o.warnings.is_empty() && o.backup.is_none());
    }

    #[test]
    fn layout_roundtrip() {
        let (_t, s) = store();
        let mut l = Layout::default();
        l.pages[0][2] = Some(DeviceId::lan("6f1c"));
        l.fullscreen = Some((0, 2));
        s.save_layout(&l).unwrap();
        let o = s.load_layout();
        assert_eq!(o.value, l);
        assert!(o.warnings.is_empty());
    }

    #[test]
    fn corrupt_file_backed_up_keep_three() {
        let (t, s) = store();
        let mut last = None;
        for _ in 0..4 {
            std::fs::write(s.data_dir().config(), "not = [toml").unwrap();
            let o = s.load_config();
            assert_eq!(o.value, Config::default());
            assert!(!o.read_only);
            last = o.backup;
            assert!(last.as_ref().is_some_and(|p| p.exists()));
        }
        let b = backups(t.path());
        assert_eq!(b.len(), 3, "{b:?}");
        assert!(!s.data_dir().config().exists());
        let last = last.unwrap();
        let last = last.file_name().unwrap().to_string_lossy().into_owned();
        assert!(b.contains(&last), "{b:?} lacks {last}");
    }

    #[test]
    fn backup_of_old_mtime_file_is_not_pruned() {
        let (t, s) = store();
        for n in 0..3 {
            let name = format!("config.toml.bak-20991231-00000{n}");
            std::fs::write(t.path().join(name), "old backup").unwrap();
        }
        let cfg = s.data_dir().config();
        std::fs::write(&cfg, "not = [toml").unwrap();
        let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&cfg)
            .unwrap()
            .set_modified(day_ago)
            .unwrap();
        let o = s.load_config();
        let bak = o.backup.expect("corrupt file should be backed up");
        assert!(bak.exists(), "reported backup {} was pruned", bak.display());
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), "not = [toml");
        let b = backups(t.path());
        assert_eq!(b.len(), 3, "{b:?}");
        // The oldest of the other backups is the one that goes.
        assert!(!b.iter().any(|n| n.ends_with("-000000")), "{b:?}");
    }

    #[test]
    fn wrong_type_is_corrupt() {
        let (t, s) = store();
        std::fs::write(s.data_dir().config(), "camera = 5\n").unwrap();
        let o = s.load_config();
        assert!(o.backup.is_some());
        assert_eq!(backups(t.path()).len(), 1);
    }

    #[test]
    fn newer_version_opens_read_only() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            "version = 99\nlog_level = \"debug\"\nshiny = true\n",
        )
        .unwrap();
        let o = s.load_config();
        assert!(o.read_only);
        assert!(o.backup.is_none());
        assert_eq!(o.value.log_level.as_deref(), Some("debug"));
    }

    #[test]
    fn read_only_refuses_save() {
        let (_t, s) = store();
        let bytes = "version = 99\n[[camera]]\nfuture = 1\n";
        std::fs::write(s.data_dir().config(), bytes).unwrap();
        let o = s.load_config();
        assert!(o.read_only);
        assert!(matches!(
            s.save_config(&Config::default()),
            Err(SaveError::ReadOnly)
        ));
        assert_eq!(
            std::fs::read_to_string(s.data_dir().config()).unwrap(),
            bytes
        );
        // The layout file has its own latch.
        s.save_layout(&Layout::default()).unwrap();
    }

    #[test]
    fn unknown_keys_are_not_corrupt() {
        let (t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            "version = 1\nfoo = 1\n\n[[camera]]\nid = \"lan:6f1c\"\nname = \"Cổng trước\"\n\
             provider = \"lan\"\npreset = \"ezviz-h8c\"\nhost = \"192.168.1.20\"\nfoo = 2\n",
        )
        .unwrap();
        let o = s.load_config();
        assert!(o.backup.is_none() && !o.read_only);
        assert!(backups(t.path()).is_empty());
        assert_eq!(o.warnings.len(), 1, "{:?}", o.warnings);
        assert!(o.warnings[0].contains("camera[0].foo"), "{:?}", o.warnings);
        assert_eq!(o.value.camera[0].name, "Cổng trước");
    }

    #[test]
    fn missing_optional_fields_default() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            "[[camera]]\nid = \"lan:6f1c\"\nname = \"x\"\nprovider = \"lan\"\n\
             preset = \"ezviz-h8c\"\nhost = \"192.168.1.20\"\n",
        )
        .unwrap();
        let o = s.load_config();
        assert!(
            o.warnings.is_empty() && o.backup.is_none(),
            "{:?}",
            o.warnings
        );
        let c = &o.value.camera[0];
        assert_eq!((c.rtsp_port, c.onvif_port), (554, 80));
        assert_eq!(c.username, None);
        assert!(!c.needs_secret);
        assert_eq!(o.value.version, crate::migrate::CURRENT);
    }

    #[test]
    fn config_accounts_roundtrip() {
        let (_t, s) = store();
        assert!(s.accounts("fake").is_empty());

        let meta = BridgeAccountMeta {
            account_id: "acc-1".into(),
            display_name: "Fake user".into(),
            credential_refs: vec![
                "bridge/fake/acc-1/token".into(),
                "device-key/bridge/fake/cam-1".into(),
            ],
        };
        s.save_account("fake", meta.clone()).expect("save");
        assert_eq!(s.accounts("fake"), vec![meta.clone()]);

        let renamed = BridgeAccountMeta {
            display_name: String::new(),
            ..meta.clone()
        };
        s.save_account("fake", renamed.clone()).expect("replace");
        assert_eq!(s.accounts("fake"), vec![renamed]);
        let on_disk = s.load_config().value;
        assert_eq!(on_disk.bridges["fake"].accounts[0].display_name, None);

        s.remove_account("fake", "acc-1").expect("remove");
        assert!(s.accounts("fake").is_empty());
        assert!(s.accounts("other").is_empty());
    }

    #[test]
    fn ui_language_and_theme_roundtrip_and_old_config_defaults_to_system() {
        use crate::model::{LanguagePref, ThemePref, UiConfig};

        let (_t, s) = store();
        // Old config without [ui] loads cleanly with System defaults and zero warnings.
        std::fs::write(
            s.data_dir().config(),
            "version = 1\n\n[media]\ndecode = \"auto\"\n",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert!(old.backup.is_none());
        assert_eq!(old.value.ui.language, LanguagePref::System);
        assert_eq!(old.value.ui.theme, ThemePref::System);
        assert!(!old.value.ui.system_title_bar);
        assert!(
            !old.value.ui.popups_on_top,
            "popups are not pinned by default"
        );
        assert!(
            !old.value.ui.close_to_tray,
            "close-to-tray is off by default"
        );
        assert!(
            !old.value.ui.start_minimized,
            "start-minimised is off by default"
        );
        assert!(old.value.preset_names.is_empty());

        // Round-trip every combination of language, theme, title bar, popup pinning and tray.
        for (language, theme, system_title_bar, popups_on_top, close_to_tray, start_minimized) in [
            (
                LanguagePref::System,
                ThemePref::System,
                false,
                false,
                false,
                false,
            ),
            (LanguagePref::Vi, ThemePref::Light, true, true, true, true),
            (LanguagePref::En, ThemePref::Dark, false, true, true, false),
        ] {
            let ui = UiConfig {
                language,
                theme,
                system_title_bar,
                popups_on_top,
                close_to_tray,
                start_minimized,
                ..UiConfig::default()
            };
            let c = Config {
                ui,
                ..Config::default()
            };
            s.save_config(&c).unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            assert_eq!(loaded.value.ui, ui);
        }
    }

    #[test]
    fn old_config_without_performance_loads_unchanged_with_eco_off() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            "version = 1

[ui]
language = \"en\"
",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert!(old.backup.is_none());
        assert!(!old.value.performance.eco);

        let mut c = old.value;
        c.performance.eco = true;
        s.save_config(&c).unwrap();
        let loaded = s.load_config();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(loaded.value.performance.eco);
    }

    #[test]
    fn ui_accent_defaults_to_blue_roundtrips_and_unknown_value_falls_back() {
        use crate::model::{AccentPref, UiConfig};

        let (_t, s) = store();
        // An old config with a [ui] table but no accent key loads as Blue with no warnings.
        std::fs::write(
            s.data_dir().config(),
            "version = 1

[ui]
language = \"en\"
theme = \"dark\"
",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert!(old.backup.is_none());
        assert_eq!(old.value.ui.accent, AccentPref::Blue);
        assert_eq!(AccentPref::default(), AccentPref::Blue);

        // Every accent survives a save/load round trip.
        for accent in AccentPref::ALL {
            let c = Config {
                ui: UiConfig {
                    accent,
                    ..UiConfig::default()
                },
                ..Config::default()
            };
            s.save_config(&c).unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            assert_eq!(loaded.value.ui.accent, accent);
        }

        // An unknown value (for example written by a newer build) falls back to Blue and keeps
        // the rest of the config, without a warning or a backup.
        std::fs::write(
            s.data_dir().config(),
            "version = 1

[ui]
theme = \"light\"
accent = \"chartreuse\"
",
        )
        .unwrap();
        let unknown = s.load_config();
        assert!(unknown.warnings.is_empty(), "{:?}", unknown.warnings);
        assert_eq!(unknown.value.ui.accent, AccentPref::Blue);
        assert_eq!(unknown.value.ui.theme, crate::model::ThemePref::Light);
    }

    #[test]
    fn ui_list_mode_defaults_to_list_roundtrips_and_unknown_value_falls_back() {
        use crate::model::{ListMode, ThemePref, UiConfig};

        let (_t, s) = store();
        // An old config without the key loads as List.
        std::fs::write(
            s.data_dir().config(),
            "version = 1

[ui]
theme = \"dark\"
",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert_eq!(old.value.ui.list_mode, ListMode::List);

        for mode in [ListMode::List, ListMode::Cards] {
            let c = Config {
                ui: UiConfig {
                    list_mode: mode,
                    ..UiConfig::default()
                },
                ..Config::default()
            };
            s.save_config(&c).unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            assert_eq!(loaded.value.ui.list_mode, mode);
        }

        // Unknown tokens and non-strings fall back to List and keep the rest of [ui].
        for bad in ["\"grid\"", "5", "true", "[\"cards\"]"] {
            std::fs::write(
                s.data_dir().config(),
                format!(
                    "version = 1

[ui]
theme = \"light\"
list_mode = {bad}
"
                ),
            )
            .unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{bad}: {:?}", loaded.warnings);
            assert!(loaded.backup.is_none(), "{bad}: config was set aside");
            assert_eq!(loaded.value.ui.list_mode, ListMode::List, "{bad}");
            assert_eq!(loaded.value.ui.theme, ThemePref::Light, "{bad}");
        }
    }

    #[test]
    fn ui_preset_view_mode_defaults_to_cards_roundtrips_and_unknown_value_falls_back() {
        use crate::model::{PresetViewMode, ThemePref, UiConfig};

        let (_t, s) = store();
        // An old v1 config without the key migrates cleanly and defaults to Cards.
        std::fs::write(
            s.data_dir().config(),
            "version = 1

[ui]
theme = \"dark\"
",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert_eq!(old.value.ui.preset_view_mode, PresetViewMode::Cards);

        for mode in [
            PresetViewMode::Cards,
            PresetViewMode::List,
            PresetViewMode::Table,
        ] {
            let c = Config {
                ui: UiConfig {
                    preset_view_mode: mode,
                    ..UiConfig::default()
                },
                ..Config::default()
            };
            s.save_config(&c).unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            assert_eq!(loaded.value.ui.preset_view_mode, mode);
        }

        // Unknown tokens and non-strings fall back to Cards and keep the rest of [ui].
        for bad in ["\"grid\"", "5", "true", "[\"table\"]"] {
            std::fs::write(
                s.data_dir().config(),
                format!(
                    "version = 2

[ui]
theme = \"light\"
preset_view_mode = {bad}
"
                ),
            )
            .unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{bad}: {:?}", loaded.warnings);
            assert!(loaded.backup.is_none(), "{bad}: config was set aside");
            assert_eq!(
                loaded.value.ui.preset_view_mode,
                PresetViewMode::Cards,
                "{bad}"
            );
            assert_eq!(loaded.value.ui.theme, ThemePref::Light, "{bad}");
        }
    }

    #[test]
    fn ui_accent_that_is_not_a_string_falls_back_to_blue_and_keeps_the_rest() {
        use crate::model::{AccentPref, LanguagePref, ThemePref};

        let (_t, s) = store();
        for bad in ["5", "true", "1.5", "[\"teal\"]", "{ name = \"teal\" }"] {
            std::fs::write(
                s.data_dir().config(),
                format!(
                    "version = 1

[ui]
language = \"vi\"
theme = \"light\"
accent = {bad}
"
                ),
            )
            .unwrap();
            let loaded = s.load_config();
            assert!(loaded.warnings.is_empty(), "{bad}: {:?}", loaded.warnings);
            assert!(loaded.backup.is_none(), "{bad}: config was set aside");
            assert_eq!(loaded.value.ui.accent, AccentPref::Blue, "{bad}");
            assert_eq!(loaded.value.ui.theme, ThemePref::Light, "{bad}");
            assert_eq!(loaded.value.ui.language, LanguagePref::Vi, "{bad}");
        }
    }

    #[test]
    fn preset_names_roundtrip_and_old_config_loads_cleanly() {
        let (_t, s) = store();
        let mut c = Config::default();
        c.preset_names
            .entry("lan:6f1c".into())
            .or_default()
            .insert("1".into(), "Cổng trước".into());
        c.preset_names
            .entry("bridge:ezviz:CAM1".into())
            .or_default()
            .insert("2".into(), "Backyard".into());
        s.save_config(&c).unwrap();
        let loaded = s.load_config();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.value.preset_names, c.preset_names);
    }

    #[test]
    fn live_quality_roundtrips_and_old_config_loads_cleanly() {
        use camdeck_core::caps::LiveQuality;
        let (_t, s) = store();
        let mut c = Config::default();
        c.live_quality
            .insert("lan:6f1c".into(), LiveQuality::Smooth);
        c.live_quality
            .insert("bridge:ezviz:CAM1".into(), LiveQuality::High);
        s.save_config(&c).unwrap();
        let loaded = s.load_config();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.value.live_quality, c.live_quality);
        // A config without the table keeps every camera on Auto.
        s.save_config(&Config::default()).unwrap();
        assert!(s.load_config().value.live_quality.is_empty());
    }

    #[test]
    fn preset_schedules_roundtrip_and_old_config_loads_unchanged() {
        use crate::model::{CameraPresetSchedule, PresetScheduleEntry, ScheduleTime, Weekday};

        let (_t, s) = store();
        // Existing pre-schedule config.toml loads with zero warnings and empty schedules.
        std::fs::write(
            s.data_dir().config(),
            "version = 1\n\n\
             [[camera]]\n\
             id = \"lan:6f1c\"\n\
             name = \"Front gate\"\n\
             provider = \"lan\"\n\
             preset = \"ezviz-h8c\"\n\
             host = \"192.0.2.20\"\n\n\
             [media]\n\
             decode = \"auto\"\n",
        )
        .unwrap();
        let old = s.load_config();
        assert!(old.warnings.is_empty(), "{:?}", old.warnings);
        assert!(old.backup.is_none());
        assert!(!old.read_only);
        assert_eq!(old.value.camera.len(), 1);
        assert!(old.value.preset_schedules.is_empty());

        // Saving and reloading a schedule produces zero warnings and exact equality.
        let mut c = old.value;
        c.preset_schedules.insert(
            "lan:6f1c".into(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![
                    PresetScheduleEntry {
                        time: ScheduleTime::new(7, 0).unwrap(),
                        days: Weekday::ALL.to_vec(),
                        preset: 1,
                        enabled: true,
                    },
                    PresetScheduleEntry {
                        time: ScheduleTime::new(17, 0).unwrap(),
                        days: vec![Weekday::Sat, Weekday::Sun],
                        preset: 3,
                        enabled: true,
                    },
                ],
            },
        );
        s.save_config(&c).unwrap();
        let loaded = s.load_config();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.value.preset_schedules, c.preset_schedules);
    }

    #[test]
    fn bad_schedule_time_does_not_discard_the_whole_config() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            r#"version = 1

[[camera]]
id = "lan:6f1c"
name = "Front gate"
provider = "lan"
preset = "ezviz-h8c"
host = "192.0.2.20"

[[preset_schedules."lan:6f1c".entries]]
time = "7:00"
preset = 1
[[preset_schedules."lan:6f1c".entries]]
time = "08:00"
preset = 2
"#,
        )
        .unwrap();
        let loaded = s.load_config();
        assert!(loaded.backup.is_none(), "must not be treated as corrupt");
        assert!(!loaded.read_only);
        assert_eq!(loaded.value.camera.len(), 1);
        let sched = &loaded.value.preset_schedules["lan:6f1c"];
        assert_eq!(sched.entries.len(), 1);
        assert_eq!(sched.entries[0].preset, 2);
        assert!(s.data_dir().config().exists(), "config.toml stays in place");
    }

    /// A storage folder saved with doubled backslashes (a TOML literal string keeps them) loads
    /// with single ones, and saving it again round-trips cleanly. Test config only.
    #[test]
    fn storage_folders_with_doubled_backslashes_load_normalised_and_round_trip() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            r"version = 1

[snapshots]
dir = 'E:\\Media\\captrue'

[recordings]
dir = 'E:\\Media\\rec'
clip_dir = 'E:\\Media\\clips'
",
        )
        .unwrap();
        // Compared as text: `Path` equality ignores repeated separators.
        let text_of = |p: &Option<PathBuf>| p.as_deref().map(|p| p.as_os_str().to_owned());
        let o = s.load_config();
        assert!(o.warnings.is_empty(), "{:?}", o.warnings);
        assert_eq!(
            text_of(&o.value.snapshots.dir),
            Some(r"E:\Media\captrue".into())
        );
        assert_eq!(
            text_of(&o.value.recordings.dir),
            Some(r"E:\Media\rec".into())
        );
        assert_eq!(
            text_of(&o.value.recordings.clip_dir),
            Some(r"E:\Media\clips".into())
        );
        s.save_config(&o.value).unwrap();
        let text = std::fs::read_to_string(s.data_dir().config()).unwrap();
        let saved: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(
            saved["snapshots"]["dir"].as_str(),
            Some(r"E:\Media\captrue"),
            "{text}"
        );
        let again = s.load_config();
        assert_eq!(
            text_of(&again.value.snapshots.dir),
            text_of(&o.value.snapshots.dir)
        );
        assert_eq!(again.value, o.value);
    }

    #[test]
    fn old_config_without_areas_migrates_with_no_areas_and_no_warnings() {
        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            r#"version = 1

[[camera]]
id = "lan:6f1c"
name = "Garden 1"
provider = "lan"
preset = "ezviz-h8c"
host = "192.0.2.10"
group = "Outside"
"#,
        )
        .unwrap();
        let loaded = s.load_config();
        assert!(loaded.backup.is_none() && !loaded.read_only);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(loaded.value.areas.is_empty());
        assert_eq!(loaded.value.camera[0].group, "Outside");
    }

    #[test]
    fn areas_save_and_reload_without_unknown_key_warnings() {
        use crate::areas::{Area, MapPoint, MapRect};

        let (_t, s) = store();
        let mut cfg = Config::default();
        assert_eq!(cfg.version, 2);
        cfg.areas.push(Area {
            id: "area:garden".into(),
            name: "Sân vườn".into(),
            cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
            map_rect: Some(MapRect {
                x: 48.0,
                y: 48.0,
                w: 360.0,
                h: 240.0,
            }),
        });
        cfg.areas.push(Area {
            id: "area:empty".into(),
            name: "Porch".into(),
            cameras: vec![],
            map_rect: None,
        });
        cfg.map_cameras
            .insert("lan:1".into(), MapPoint { x: 140.0, y: 150.0 });
        s.save_config(&cfg).unwrap();
        let loaded = s.load_config();
        assert!(loaded.backup.is_none() && !loaded.read_only);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.value.version, 2);
        assert_eq!(loaded.value.areas, cfg.areas);
        assert_eq!(loaded.value.map_cameras, cfg.map_cameras);
    }

    #[test]
    fn v1_config_with_areas_and_v1_layout_migrate_cleanly_to_v2() {
        use crate::areas::{Area, MapPoint, MapRect};

        let (_t, s) = store();
        std::fs::write(
            s.data_dir().config(),
            r#"version = 1

[[camera]]
id = "lan:1"
name = "Garden 1"
provider = "lan"
preset = "ezviz-h8c"
host = "192.168.1.20"

[[areas]]
id = "area:garden"
name = "Garden"
cameras = ["lan:1"]
"#,
        )
        .unwrap();
        std::fs::write(
            s.data_dir().layout(),
            "version = 1\ngrid = 4\npages = [[\"lan:1\", \"\", \"\", \"\"]]\n",
        )
        .unwrap();

        let cfg = s.load_config();
        assert!(cfg.backup.is_none() && !cfg.read_only);
        assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
        assert_eq!(cfg.value.version, 2);
        assert_eq!(
            cfg.value.areas,
            vec![Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                cameras: vec![DeviceId::new("lan:1")],
                map_rect: None,
            }]
        );
        assert!(cfg.value.map_cameras.is_empty());

        let lay = s.load_layout();
        assert!(lay.backup.is_none() && !lay.read_only);
        assert!(lay.warnings.is_empty(), "{:?}", lay.warnings);
        assert_eq!(lay.value.version, 2);
        assert_eq!(lay.value.pages[0][0], Some(DeviceId::new("lan:1")));

        // Saving after adding 2D map positions writes schema version 2 and reloads cleanly.
        let mut updated = cfg.value;
        updated.areas[0].map_rect = Some(MapRect {
            x: 64.0,
            y: 64.0,
            w: 320.0,
            h: 220.0,
        });
        updated
            .map_cameras
            .insert("lan:1".into(), MapPoint { x: 180.0, y: 160.0 });
        s.save_config(&updated).unwrap();
        let reloaded = s.load_config();
        assert!(reloaded.warnings.is_empty(), "{:?}", reloaded.warnings);
        assert_eq!(reloaded.value.version, 2);
        assert_eq!(reloaded.value.areas, updated.areas);
        assert_eq!(reloaded.value.map_cameras, updated.map_cameras);
    }
}
