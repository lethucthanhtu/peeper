//! Settings that must survive a save and reload through `Config`.

use std::path::Path;

use super::*;

fn reload(cfg: &Config) -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    AppState::new(&dir, cfg, Layout::default())
}

#[test]
fn reduce_motion_survives_a_save_and_reload() {
    let mut cfg = Config::default();
    cfg.ui.reduce_motion = true;
    let st = reload(&cfg);
    assert!(st.settings.reduce_motion);
    assert!(st.to_config().ui.reduce_motion);
}

#[test]
fn single_key_switch_survives_a_save_and_reload() {
    let mut cfg = Config::default();
    cfg.shortcuts.single_keys_off = true;
    let st = reload(&cfg);
    assert!(st.settings.shortcuts.single_keys_off);
    assert!(st.to_config().shortcuts.single_keys_off);
}
