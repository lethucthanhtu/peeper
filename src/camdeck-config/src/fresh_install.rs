//! First-install configuration defaults.

use std::io;
use std::path::PathBuf;

use crate::paths::DataDir;
use crate::store::{Config, ConfigStore, SaveError};

impl ConfigStore {
    /// Writes the explicit privacy defaults for a data directory with no prior-use signs.
    pub fn enable_story_tracking_for_fresh_install(&self) -> Result<(), SaveError> {
        if !is_fresh(self.data_dir())? {
            return Ok(());
        }

        let mut config = Config::default();
        config.detection.story_tracking = true;
        config.detection.story_appearance = true;
        self.save_config(&config)
    }
}

/// Returns the paths whose presence proves the data directory has been used before.
pub(crate) fn prior_use_signs(dir: &DataDir) -> Vec<PathBuf> {
    vec![
        dir.layout(),
        dir.import_done(),
        dir.logs(),
        dir.root().join("bridges"),
        dir.snapshots_default(),
        dir.recordings_default(),
        dir.detect_gpu_marker(),
        dir.toast_cache(),
        dir.scans(),
        dir.preset_thumbs(),
        dir.notify_seen(),
        dir.root().join("sitemap"),
        dir.root().join("bridge-replay.json"),
        dir.root().join("record-sync.json"),
        dir.root().join("sync-profile-id"),
        dir.root().join("updates"),
    ]
}

pub(crate) fn is_fresh(dir: &DataDir) -> io::Result<bool> {
    if dir.config().try_exists()? {
        return Ok(false);
    }
    for sign in prior_use_signs(dir) {
        if sign.try_exists()? {
            return Ok(false);
        }
    }

    let entries = match std::fs::read_dir(dir.root()) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let name = entry?.file_name();
        if name.to_string_lossy().starts_with("config.toml.bak-") {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn config_store() -> (tempfile::TempDir, ConfigStore) {
        let temp = tempfile::tempdir().unwrap();
        let dir = DataDir::resolve(Some(temp.path().into()), Path::new("E:\\unused"));
        (temp, ConfigStore::new(dir))
    }

    fn assert_story_off(config: &Config) {
        assert!(!config.detection.story_tracking);
        assert!(!config.detection.story_appearance);
        assert!(!config.detection.story_alerts);
    }

    #[test]
    fn fresh_install_enables_story_tracking_and_appearance() {
        let (_temp, store) = config_store();
        store.enable_story_tracking_for_fresh_install().unwrap();
        let loaded = store.load_config().value;
        assert!(loaded.detection.story_tracking && loaded.detection.story_appearance);
        assert!(!loaded.detection.story_alerts);
        store
            .modify_config(|config| config.detection.enabled = true)
            .unwrap();
        let reloaded = store.load_config().value;
        assert!(reloaded.detection.story_tracking && reloaded.detection.story_appearance);
    }

    #[test]
    fn user_opt_out_and_old_config_remain_off() {
        let (_temp, store) = config_store();
        store.enable_story_tracking_for_fresh_install().unwrap();
        store
            .modify_config(|config| {
                config.detection.story_tracking = false;
                config.detection.story_appearance = false;
            })
            .unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert_story_off(&store.load_config().value);

        let (_temp, store) = config_store();
        let bytes = "version = 2\n[detection]\nenabled = true\n";
        std::fs::write(store.data_dir().config(), bytes).unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert_story_off(&store.load_config().value);
        assert_eq!(
            std::fs::read_to_string(store.data_dir().config()).unwrap(),
            bytes
        );
    }

    #[test]
    fn corrupt_newer_and_unreadable_config_remain_off() {
        let (_temp, store) = config_store();
        std::fs::write(store.data_dir().config(), "not = [toml").unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert_story_off(&store.load_config().value);
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert_story_off(&store.load_config().value);

        let (_temp, store) = config_store();
        let newer = "version = 99\n";
        std::fs::write(store.data_dir().config(), newer).unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        let loaded = store.load_config();
        assert!(loaded.read_only);
        assert_story_off(&loaded.value);
        assert_eq!(
            std::fs::read_to_string(store.data_dir().config()).unwrap(),
            newer
        );
        std::fs::remove_file(store.data_dir().config()).unwrap();
        std::fs::create_dir(store.data_dir().config()).unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert!(store.load_config().read_only);
    }

    #[test]
    fn prior_use_signs_leave_story_settings_off() {
        let (_temp, store) = config_store();
        for sign in prior_use_signs(store.data_dir()) {
            std::fs::create_dir_all(sign.parent().unwrap()).unwrap();
            if sign.extension().is_some() {
                std::fs::write(&sign, "prior use").unwrap();
            } else {
                std::fs::create_dir_all(&sign).unwrap();
            }
            store.enable_story_tracking_for_fresh_install().unwrap();
            assert_story_off(&store.load_config().value);
            std::fs::remove_dir_all(store.data_dir().root()).unwrap();
        }
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        std::fs::write(
            store
                .data_dir()
                .root()
                .join("config.toml.bak-20261226-000000"),
            "prior use",
        )
        .unwrap();
        store.enable_story_tracking_for_fresh_install().unwrap();
        assert_story_off(&store.load_config().value);
    }

    #[test]
    fn detection_defaults_keep_all_story_settings_off() {
        assert_story_off(&Config::default());
    }
}
