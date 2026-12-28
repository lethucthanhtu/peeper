use super::*;
use crate::paths::DataDir;
use crate::store::ConfigStore;

fn data_dir(root: &std::path::Path) -> DataDir {
    DataDir::resolve(Some(root.into()), root)
}

fn cam() -> DeviceId {
    DeviceId::new("lan:one")
}

/// Loads `text` as `config.toml` the way the app does: from disk, migrated, not set aside as
/// corrupt.
fn load(text: &str) -> Config {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(tmp.path());
    std::fs::write(dir.config(), text).unwrap();
    let out = ConfigStore::new(dir).load_config();
    assert!(out.backup.is_none(), "set aside as corrupt: {text}");
    assert!(!out.read_only);
    assert_eq!(out.value.version, CURRENT);
    out.value
}

fn assert_audio_off(c: &Config) {
    assert!(c.audio.is_default());
    assert_eq!(c.audio.camera(&cam()), CameraAudio::default());
    assert!(!c.audio.camera(&cam()).speech);
}

fn loaded_cooldown(value: &str) -> u16 {
    let c = load(&format!(
        "version = 2\n[audio.cameras.\"lan:one\"]\nspeech = true\ncooldown_s = {value}\n"
    ));
    let audio = c.audio.camera(&cam());
    assert!(audio.speech, "the opt-in survives cooldown_s = {value}");
    audio.cooldown_s
}

#[test]
fn files_without_an_audio_table_load_with_speech_off() {
    for text in [
        "",
        "version = 1\n",
        "version = 2\n",
        "version = 2\n[audio]\n",
    ] {
        assert_audio_off(&load(text));
    }
}

#[test]
fn notification_kind_lists_never_opt_a_camera_in() {
    for version in [1, 2] {
        let c = load(&format!(
            "version = {version}\n[notifications]\nenabled = true\n\
             kinds = [\"person\"]\noff_kinds = [\"online\", \"pet\"]\n"
        ));
        assert_eq!(c.notifications.kinds, ["person"]);
        assert_eq!(c.notifications.off_kinds, ["online", "pet"]);
        // An unlisted kind is on, so only the per-camera opt-in keeps speech off.
        assert!(c.notifications.kind_enabled("speech"));
        assert_audio_off(&c);
    }
}

#[test]
fn missing_camera_keys_take_their_defaults() {
    let c = load("version = 2\n[audio.cameras.\"lan:one\"]\n");
    assert_eq!(c.audio.camera(&cam()), CameraAudio::default());

    let c = load("version = 2\n[audio.cameras.\"lan:one\"]\nspeech = true\n");
    assert_eq!(
        c.audio.camera(&cam()),
        CameraAudio {
            speech: true,
            sensitivity: AudioSensitivity::Normal,
            cooldown_s: 60,
        }
    );

    let c =
        load("version = 2\n[audio.cameras.\"lan:one\"]\nsensitivity = \"low\"\ncooldown_s = 30\n");
    assert_eq!(
        c.audio.camera(&cam()),
        CameraAudio {
            speech: false,
            sensitivity: AudioSensitivity::Low,
            cooldown_s: 30,
        }
    );
    // Another camera is not opted in by its neighbour.
    assert_eq!(
        c.audio.camera(&DeviceId::new("lan:two")),
        CameraAudio::default()
    );
}

#[test]
fn loaded_cooldown_is_clamped_and_rounded_down_to_the_step() {
    for (value, want) in [
        ("-5", 10),
        ("0", 10),
        ("9", 10),
        ("10", 10),
        ("19", 10),
        ("20", 20),
        ("65", 60),
        ("69", 60),
        ("599", 590),
        ("600", 600),
        ("601", 600),
        // Beyond u16: must not make the whole file corrupt.
        ("70000", 600),
        ("9223372036854775807", 600),
        ("-9223372036854775808", 10),
    ] {
        assert_eq!(loaded_cooldown(value), want, "cooldown_s = {value}");
    }
}

#[test]
fn cooldown_that_is_not_a_whole_number_loads_as_the_default() {
    for value in ["\"soon\"", "90.5", "true"] {
        assert_eq!(loaded_cooldown(value), 60, "cooldown_s = {value}");
    }
}

#[test]
fn set_camera_normalises_the_cooldown() {
    for (value, want) in [(0, 10), (65, 60), (127, 120), (u16::MAX, 600)] {
        let mut audio = AudioConfig::default();
        audio.set_camera(
            &cam(),
            CameraAudio {
                speech: true,
                cooldown_s: value,
                ..CameraAudio::default()
            },
        );
        assert_eq!(audio.camera(&cam()).cooldown_s, want, "set {value}");
    }
}

#[test]
fn set_camera_drops_an_entry_that_normalises_to_the_default() {
    let mut audio = AudioConfig::default();
    audio.set_camera(
        &cam(),
        CameraAudio {
            speech: true,
            ..CameraAudio::default()
        },
    );
    assert!(!audio.is_default());
    audio.set_camera(
        &cam(),
        CameraAudio {
            cooldown_s: 65,
            ..CameraAudio::default()
        },
    );
    assert!(audio.is_default());
}

#[test]
fn removing_a_camera_forgets_its_audio_opt_in() {
    let mut audio = AudioConfig::default();
    audio.set_camera(
        &cam(),
        CameraAudio {
            speech: true,
            ..CameraAudio::default()
        },
    );
    audio.remove_camera(&cam());
    assert!(audio.is_default());
    assert!(!audio.camera(&cam()).speech);
}

#[test]
fn saved_audio_settings_survive_a_store_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(data_dir(tmp.path()));
    let mut c = Config::default();
    let want = CameraAudio {
        speech: true,
        sensitivity: AudioSensitivity::Low,
        cooldown_s: 600,
    };
    c.audio.set_camera(&cam(), want.clone());
    store.save_config(&c).unwrap();
    let back = store.load_config();
    assert!(back.backup.is_none());
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(back.value.audio.camera(&cam()), want);
    assert_eq!(back.value.audio, c.audio);
}

#[test]
fn default_build_preserves_preview_audio_settings_when_saving_loaded_config() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(tmp.path());
    let path = dir.config();
    std::fs::write(
        &path,
        r#"version = 2

[audio.cameras."lan:one"]
speech = true
sensitivity = "low"
cooldown_s = 230
"#,
    )
    .unwrap();

    let store = ConfigStore::new(dir);
    let loaded = store.load_config();
    assert!(loaded.backup.is_none());
    let want = CameraAudio {
        speech: true,
        sensitivity: AudioSensitivity::Low,
        cooldown_s: 230,
    };
    assert_eq!(loaded.value.audio.camera(&cam()), want);

    store.save_config(&loaded.value).unwrap();
    let saved = store.load_config();
    assert!(saved.backup.is_none());
    assert_eq!(saved.value.audio, loaded.value.audio);
    assert_eq!(saved.value.audio.camera(&cam()), want);
}

#[test]
fn camera_table_holds_only_the_s2_fields() {
    let table = toml::Table::try_from(CameraAudio::default()).unwrap();
    let mut keys: Vec<&str> = table.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["cooldown_s", "sensitivity", "speech"]);
}

#[test]
fn default_config_writes_no_audio_table() {
    let text = toml::to_string(&Config::default()).unwrap();
    assert!(!text.contains("[audio"), "{text}");
}

#[test]
fn audio_is_off_by_default_and_round_trips() {
    let c: Config = toml::from_str("version = 2\n").unwrap();
    assert!(c.audio.is_default());
    let id = DeviceId::new("lan:one");
    let mut audio = AudioConfig::default();
    audio.set_camera(
        &id,
        CameraAudio {
            speech: true,
            sensitivity: AudioSensitivity::High,
            cooldown_s: 120,
        },
    );
    let c = Config {
        audio,
        ..Config::default()
    };
    let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
    assert_eq!(back.audio.camera(&id).cooldown_s, 120);
    assert!(back.audio.camera(&id).speech);
}

#[test]
fn areas_wrong_top_level_type_does_not_corrupt_config() {
    let c: Config =
        toml::from_str("version = 2\nareas = \"not-a-list\"\nmap_cameras = \"not-a-table\"\n")
            .unwrap();
    assert!(c.areas.is_empty());
    assert!(c.map_cameras.is_empty());
}
