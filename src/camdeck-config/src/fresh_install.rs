//! First-install configuration defaults.

use std::io;

use crate::paths::DataDir;
use crate::store::{Config, ConfigStore, SaveError};

impl ConfigStore {
    /// Seeds tracking and appearance for a new empty data folder, including after another folder
    /// was used on this PC. A failed first write leaves them off because logging creates `logs/`.
    pub fn seed_fresh_install_defaults(&self) -> Result<(), SaveError> {
        if !is_fresh(self.data_dir())? {
            return Ok(());
        }

        let mut config = Config::default();
        config.detection.story_tracking = true;
        config.detection.story_appearance = true;
        self.save_config(&config)
    }
}

fn is_fresh(dir: &DataDir) -> io::Result<bool> {
    match std::fs::read_dir(dir.root()) {
        Ok(mut entries) => match entries.next() {
            Some(entry) => {
                entry?;
                Ok(false)
            }
            None => Ok(true),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn config_store() -> (tempfile::TempDir, ConfigStore) {
        let temp = tempfile::tempdir().unwrap();
        let dir = DataDir::resolve(
            Some(temp.path().join("data").into()),
            Path::new("E:\\unused"),
        );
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
        store.seed_fresh_install_defaults().unwrap();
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
        store.seed_fresh_install_defaults().unwrap();
        store
            .modify_config(|config| {
                config.detection.story_tracking = false;
                config.detection.story_appearance = false;
            })
            .unwrap();
        store.seed_fresh_install_defaults().unwrap();
        assert_story_off(&store.load_config().value);

        let (_temp, store) = config_store();
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        let bytes = "version = 2\n[detection]\nenabled = true\n";
        std::fs::write(store.data_dir().config(), bytes).unwrap();
        store.seed_fresh_install_defaults().unwrap();
        assert_story_off(&store.load_config().value);
        assert_eq!(
            std::fs::read_to_string(store.data_dir().config()).unwrap(),
            bytes
        );
    }

    #[test]
    fn corrupt_and_newer_config_remain_off() {
        let (_temp, store) = config_store();
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        let corrupt = b"not = [toml";
        std::fs::write(store.data_dir().config(), corrupt).unwrap();
        store.seed_fresh_install_defaults().unwrap();
        assert_eq!(
            std::fs::read(store.data_dir().config()).unwrap(),
            corrupt,
            "seeding must preserve the user's corrupt config before it is loaded"
        );
        assert_story_off(&store.load_config().value);
        store.seed_fresh_install_defaults().unwrap();
        assert_story_off(&store.load_config().value);

        let (_temp, store) = config_store();
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        let newer = "version = 99\n";
        std::fs::write(store.data_dir().config(), newer).unwrap();
        store.seed_fresh_install_defaults().unwrap();
        let loaded = store.load_config();
        assert!(loaded.read_only);
        assert_story_off(&loaded.value);
        assert_eq!(
            std::fs::read_to_string(store.data_dir().config()).unwrap(),
            newer
        );
    }

    #[test]
    fn config_directory_is_preserved_as_existing_data() {
        let (_temp, store) = config_store();
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        std::fs::create_dir(store.data_dir().config()).unwrap();
        store.seed_fresh_install_defaults().unwrap();
        let loaded = store.load_config();
        assert!(loaded.read_only);
        assert_story_off(&loaded.value);
        assert!(store.data_dir().config().is_dir());
    }

    #[test]
    fn a_regular_file_at_the_data_root_returns_an_error_without_changing_bytes() {
        let (_temp, store) = config_store();
        let root = store.data_dir().root();
        let bytes = b"not a data directory";
        std::fs::write(root, bytes).unwrap();

        let error = is_fresh(store.data_dir()).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::NotFound);
        assert!(store.seed_fresh_install_defaults().is_err());
        assert_eq!(std::fs::read(root).unwrap(), bytes);
    }

    #[test]
    fn prior_use_signs_leave_story_settings_off() {
        enum EntryKind {
            File,
            Directory,
        }

        let cases = [
            ("logs", EntryKind::Directory),
            ("layout.toml", EntryKind::File),
            ("config.toml.bak-20261226-000000", EntryKind::File),
            ("unknown", EntryKind::File),
        ];
        for (name, kind) in cases {
            let (_temp, store) = config_store();
            std::fs::create_dir_all(store.data_dir().root()).unwrap();
            let entry = store.data_dir().root().join(name);
            match kind {
                EntryKind::File => std::fs::write(&entry, "prior use").unwrap(),
                EntryKind::Directory => std::fs::create_dir(&entry).unwrap(),
            }
            store.seed_fresh_install_defaults().unwrap();
            assert_story_off(&store.load_config().value);
            assert!(!store.data_dir().config().exists());
        }
    }

    #[test]
    fn missing_data_root_enables_story_tracking_and_appearance() {
        let (_temp, store) = config_store();
        assert!(!store.data_dir().root().exists());
        store.seed_fresh_install_defaults().unwrap();
        let loaded = store.load_config().value;
        assert!(loaded.detection.story_tracking);
        assert!(loaded.detection.story_appearance);
        assert!(!loaded.detection.story_alerts);
    }

    #[test]
    fn existing_empty_data_root_enables_story_tracking_and_appearance() {
        let (_temp, store) = config_store();
        std::fs::create_dir_all(store.data_dir().root()).unwrap();
        store.seed_fresh_install_defaults().unwrap();
        let loaded = store.load_config().value;
        assert!(loaded.detection.story_tracking);
        assert!(loaded.detection.story_appearance);
        assert!(!loaded.detection.story_alerts);
    }

    #[test]
    fn detection_defaults_keep_all_story_settings_off() {
        assert_story_off(&Config::default());
    }
}
