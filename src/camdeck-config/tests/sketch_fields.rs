//! ADR-0078 §1a: the retired area sketch's saved fields (`areas[].map_rect`, `map_cameras`)
//! stay readable and are carried through a save unchanged; a fresh config writes neither, and
//! the file version stays 2.

use std::path::Path;

use camdeck_config::areas::{MapPoint, MapRect};
use camdeck_config::migrate::CURRENT;
use camdeck_config::model::Config;
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;

const OLD_FILE: &str = r#"
version = 2

[[camera]]
id = "lan:1"
name = "Garden 1"
provider = "lan"
preset = "ezviz-h8c"
host = "192.0.2.10"

[[areas]]
id = "area:garden"
name = "Garden"
cameras = ["lan:1"]
map_rect = { x = 40.0, y = 60.0, w = 320.0, h = 180.0 }

[map_cameras]
"lan:1" = { x = 150.0, y = 210.0 }
"#;

fn store_in(dir: &Path) -> ConfigStore {
    ConfigStore::new(DataDir::resolve(Some(dir.into()), Path::new("E:\\unused")))
}

#[test]
fn an_old_file_with_sketch_fields_loads_and_keeps_them_through_a_save() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store_in(tmp.path());
    std::fs::write(store.data_dir().config(), OLD_FILE).unwrap();

    let loaded = store.load_config().value;
    let rect = MapRect {
        x: 40.0,
        y: 60.0,
        w: 320.0,
        h: 180.0,
    };
    let point = MapPoint { x: 150.0, y: 210.0 };
    assert_eq!(loaded.areas[0].map_rect, Some(rect));
    assert_eq!(loaded.map_cameras.get("lan:1"), Some(&point));

    store.save_config(&loaded).unwrap();
    let saved = std::fs::read_to_string(store.data_dir().config()).unwrap();
    assert!(saved.contains("map_rect"), "{saved}");
    assert!(saved.contains("map_cameras"), "{saved}");

    let again = store.load_config().value;
    assert_eq!(again.version, 2);
    assert_eq!(again.areas[0].map_rect, Some(rect));
    assert_eq!(again.map_cameras, loaded.map_cameras);
}

#[test]
fn a_fresh_config_saves_no_sketch_fields_and_stays_version_two() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store_in(tmp.path());

    store.save_config(&Config::default()).unwrap();
    let saved = std::fs::read_to_string(store.data_dir().config()).unwrap();

    assert_eq!(CURRENT, 2);
    assert!(saved.contains("version = 2"), "{saved}");
    assert!(!saved.contains("map_rect"), "{saved}");
    assert!(!saved.contains("map_cameras"), "{saved}");
}
