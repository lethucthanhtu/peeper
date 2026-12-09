//! Reducer tests: Settings that save, survive a reload and take effect.

use super::*;

#[test]
fn gamepad_settings_save_and_survive_a_reload() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let mut cfg = st.settings.gamepad.clone();
    cfg.deadzone = 0.3;
    cfg.bindings.insert("snapshot".into(), "south".into());
    let fx = update(&mut st, Msg::SetGamepadConfig(cfg.clone()));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetGamepadConfig(cfg.clone())).is_empty());
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
    assert_eq!(reloaded.settings.gamepad, cfg);
}

#[test]
fn shortcut_overrides_save_and_survive_a_reload() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let mut cfg = st.settings.shortcuts.clone();
    cfg.bindings
        .insert("camera.snapshot".into(), vec!["Ctrl+S".into()]);
    let fx = update(&mut st, Msg::SetShortcuts(cfg.clone()));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetShortcuts(cfg.clone())).is_empty());
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
    assert_eq!(reloaded.settings.shortcuts, cfg);
}

#[test]
fn detection_settings_save_and_survive_a_reload() {
    use camdeck_config::model::DetectMode;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert!(!st.settings.detection.enabled);
    let cam = CameraDetection {
        mode: DetectMode::Objects,
        vehicle: false,
        ..CameraDetection::default()
    };
    let fx = update(&mut st, Msg::SetCameraDetection(id.clone(), cam));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetCameraDetection(id.clone(), cam)).is_empty());
    // A batch saves once, and not at all when nothing differs.
    let other = CameraDetection {
        mode: DetectMode::Motion,
        ..CameraDetection::default()
    };
    let batch = vec![(id.clone(), cam), (DeviceId::lan("b"), other)];
    let fx = update(&mut st, Msg::SetCamerasDetection(batch.clone()));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetCamerasDetection(batch)).is_empty());
    st.settings
        .detection
        .set_camera(&DeviceId::lan("b"), CameraDetection::default());
    // The global section does not carry the per-camera map; it must not wipe it.
    let global = DetectionConfig {
        enabled: true,
        motion_sensitivity: 0.8,
        ..DetectionConfig::default()
    };
    let fx = update(&mut st, Msg::SetDetectionConfig(global.clone()));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetDetectionConfig(global)).is_empty());
    assert_eq!(st.settings.detection.camera(&id), cam);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
    assert_eq!(reloaded.settings.detection, st.settings.detection);
    assert!(reloaded.settings.detection.enabled);
    assert_eq!(
        reloaded.settings.detection.camera(&id).mode,
        DetectMode::Objects
    );
}

#[test]
fn run_on_startup_is_read_when_settings_open_and_follows_the_registry() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(!st.settings.run_on_startup);
    let fx = update(&mut st, Msg::OpenSettings);
    assert!(fx.iter().any(|e| matches!(e, Effect::ReadRunOnStartup)));
    assert!(update(&mut st, Msg::RunOnStartupIs(true)).is_empty());
    assert!(st.settings.run_on_startup);

    let fx = update(&mut st, Msg::SetRunOnStartup(false));
    assert!(matches!(fx.as_slice(), [Effect::SetRunOnStartup(false)]));
    assert!(!st.settings.run_on_startup);
    // No change, no registry write.
    assert!(update(&mut st, Msg::SetRunOnStartup(false)).is_empty());
    // The setting is never written to config.toml.
    let toml = serde_json::to_string(&st.to_config()).unwrap();
    assert!(!toml.contains("run_on_startup"), "{toml}");
}

#[test]
fn mute_live_while_talking_defaults_off_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(
        !st.settings.mute_live_while_talking,
        "full duplex by default"
    );
    let fx = update(&mut st, Msg::SetMuteLiveWhileTalking(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetMuteLiveWhileTalking(true)).is_empty());

    let cfg = st.to_config();
    assert!(cfg.media.mute_live_while_talking);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    assert!(
        AppState::new(&dir, &cfg, Layout::default())
            .settings
            .mute_live_while_talking
    );
}

#[test]
fn sharper_zoom_defaults_to_auto_and_is_saved() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert_eq!(st.settings.sharper_zoom, SharperZoom::Auto);
    let fx = update(&mut st, Msg::SetSharperZoom(SharperZoom::Off));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetSharperZoom(SharperZoom::Off)).is_empty());

    let cfg = st.to_config();
    assert_eq!(cfg.media.sharper_zoom, SharperZoom::Off);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    assert_eq!(
        AppState::new(&dir, &cfg, Layout::default())
            .settings
            .sharper_zoom,
        SharperZoom::Off
    );
}

#[test]
fn tray_settings_default_to_off_roundtrip_and_sync_autostart() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(!st.settings.close_to_tray);
    assert!(!st.settings.start_minimized);

    let fx = update(&mut st, Msg::SetCloseToTray(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetCloseToTray(true)).is_empty());

    // Changing start_minimized while run_on_startup is off only saves config.
    let fx = update(&mut st, Msg::SetStartMinimized(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetStartMinimized(true)).is_empty());

    // Round-trip through Config.
    let cfg = st.to_config();
    assert!(cfg.ui.close_to_tray);
    assert!(cfg.ui.start_minimized);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &cfg, Layout::default());
    assert!(again.settings.close_to_tray);
    assert!(again.settings.start_minimized);

    // Changing start_minimized while run_on_startup is on also rewrites the Run key.
    st.settings.run_on_startup = true;
    let fx = update(&mut st, Msg::SetStartMinimized(false));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::SetRunOnStartup(true)]
    ));
}

#[test]
fn a_sidebar_bridge_opens_accounts_and_bridges_on_its_card() {
    let mut st = state_with(&DeviceId::lan("a"));
    st.notifications.open = true;
    assert!(update(&mut st, Msg::OpenBridge("ezviz".into())).is_empty());
    assert_eq!(st.dialogs.open, Some(Dialog::Bridges));
    assert_eq!(st.dialogs.bridge_focus.as_deref(), Some("ezviz"));
    assert!(!st.notifications.open);
    // The plain entry points focus the first card again.
    update(&mut st, Msg::OpenBridges);
    assert_eq!(st.dialogs.bridge_focus, None);
    // Closing the dialog forgets the target too.
    update(&mut st, Msg::OpenBridge("imou".into()));
    update(&mut st, Msg::CloseDialog);
    assert_eq!(st.dialogs.open, None);
    assert_eq!(st.dialogs.bridge_focus, None);
}

#[test]
fn about_opens_as_a_dialog() {
    let mut st = state_with(&DeviceId::lan("a"));
    update(&mut st, Msg::OpenAbout);
    assert_eq!(st.dialogs.open, Some(Dialog::About));
    assert!(matches!(
        update(&mut st, Msg::OpenNotices).as_slice(),
        [Effect::OpenNotices]
    ));
}
#[test]
fn system_title_bar_setting_saves_and_roundtrips() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert!(!st.settings.system_title_bar);
    let fx = update(&mut st, Msg::SetSystemTitleBar(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.system_title_bar);
    assert!(st.to_config().ui.system_title_bar);
}

#[test]
fn popups_on_top_defaults_to_off_saves_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(
        !st.settings.popups_on_top,
        "default is raise-on-arrival only"
    );
    assert!(!st.to_config().ui.popups_on_top);
    let fx = update(&mut st, Msg::SetPopupsOnTop(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.popups_on_top);
    assert!(st.to_config().ui.popups_on_top);
    // The saved config loads back with the setting on.
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &st.to_config(), Layout::default());
    assert!(again.settings.popups_on_top);
}

#[test]
fn eco_defaults_to_off_saves_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(!st.settings.eco, "eco is opt-in");
    assert!(!st.to_config().performance.eco);
    let fx = update(&mut st, Msg::SetEco(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.eco);
    assert!(st.to_config().performance.eco);
    // Setting the same value again saves nothing.
    assert!(update(&mut st, Msg::SetEco(true)).is_empty());
    // The saved config loads back with eco on.
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &st.to_config(), Layout::default());
    assert!(again.settings.eco);
    let fx = update(&mut st, Msg::SetEco(false));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(!st.to_config().performance.eco);
}

#[test]
fn mcp_switches_default_to_off_save_and_roundtrip() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(!st.settings.mcp_allow && !st.settings.mcp_control, "opt-in");
    assert!(!st.to_config().mcp.allow && !st.to_config().mcp.control);
    let fx = update(&mut st, Msg::SetMcpAllow(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetMcpAllow(true)).is_empty());
    let fx = update(&mut st, Msg::SetMcpControl(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(update(&mut st, Msg::SetMcpControl(true)).is_empty());
    let cfg = st.to_config();
    assert!(cfg.mcp.allow && cfg.mcp.control);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &cfg, Layout::default());
    assert!(again.settings.mcp_allow && again.settings.mcp_control);
}

#[test]
fn control_cannot_go_on_while_agents_are_not_allowed() {
    let mut st = state_with(&DeviceId::lan("a"));
    update(&mut st, Msg::SetMcpAllow(false));
    assert!(update(&mut st, Msg::SetMcpControl(true)).is_empty());
    update(&mut st, Msg::SetMcpAllow(true));
    assert!(
        !st.settings.mcp_control,
        "allowing agents again must not bring control back without a new confirm"
    );
}

#[test]
fn allowing_agents_chooses_a_port_once_and_keeps_it() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert_eq!(
        st.settings.mcp_http_port, 0,
        "no port until agents are allowed"
    );
    let fx = update(&mut st, Msg::SetMcpAllow(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    let port = st.settings.mcp_http_port;
    assert!(port >= 49152, "chosen once from the dynamic range: {port}");
    update(&mut st, Msg::SetMcpAllow(false));
    update(&mut st, Msg::SetMcpAllow(true));
    assert_eq!(st.settings.mcp_http_port, port, "never changed silently");

    let cfg = st.to_config();
    assert!(cfg.mcp.allow && cfg.mcp.http && cfg.mcp.http_port == port);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &cfg, Layout::default());
    assert!(again.settings.mcp_allow && again.settings.mcp_http_port == port);
    assert!(!again.mcp_migrated_off);
}

#[test]
fn an_old_config_that_allowed_agents_without_http_starts_with_access_off_once() {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut old = Config::default();
    old.mcp.allow = true;
    old.mcp.control = true;
    old.mcp.http = false;
    let st = AppState::new(&dir, &old, Layout::default());
    assert!(
        !st.settings.mcp_allow && !st.settings.mcp_control,
        "no port by surprise"
    );
    assert!(st.mcp_migrated_off, "the user is told why");
    let saved = st.to_config();
    assert!(!saved.mcp.allow && !saved.mcp.http);
    let next = AppState::new(&dir, &saved, Layout::default());
    assert!(!next.mcp_migrated_off, "told once");

    old.mcp.http = true;
    old.mcp.http_port = 51_234;
    let kept = AppState::new(&dir, &old, Layout::default());
    assert!(kept.settings.mcp_allow && kept.settings.mcp_control);
    assert!(!kept.mcp_migrated_off, "HTTP was already agreed to");
}

#[test]
fn a_config_that_allows_agents_without_a_port_counts_as_off() {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut odd = Config::default();
    odd.mcp.allow = true;
    odd.mcp.control = true;
    odd.mcp.http = true;
    odd.mcp.http_port = 0;
    let mut st = AppState::new(&dir, &odd, Layout::default());
    assert!(
        !st.settings.mcp_allow && !st.settings.mcp_control,
        "the switch never shows on while nothing listens"
    );
    assert!(st.mcp_migrated_off, "the user is told access is off");
    let saved = st.to_config();
    assert!(!saved.mcp.allow && !saved.mcp.control);
    update(&mut st, Msg::SetMcpAllow(true));
    assert!(
        st.settings.mcp_http_port >= 49152,
        "turning it on picks a port"
    );
}

#[test]
fn a_new_port_is_offered_on_request_and_differs() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert!(
        update(&mut st, Msg::McpHttpNewPort).is_empty(),
        "agents are not allowed"
    );
    update(&mut st, Msg::SetMcpAllow(true));
    let old = st.settings.mcp_http_port;
    let fx = update(&mut st, Msg::McpHttpNewPort);
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_ne!(st.settings.mcp_http_port, old);
}

#[test]
fn regenerating_the_token_bumps_the_epoch_only_while_agents_are_allowed() {
    let mut st = state_with(&DeviceId::lan("a"));
    update(&mut st, Msg::McpHttpRegenerate);
    assert_eq!(st.mcp_http_epoch, 0);
    update(&mut st, Msg::SetMcpAllow(true));
    update(&mut st, Msg::McpHttpRegenerate);
    assert_eq!(st.mcp_http_epoch, 1);
}

#[test]
fn turning_agent_access_off_also_turns_control_off() {
    let mut st = state_with(&DeviceId::lan("a"));
    update(&mut st, Msg::SetMcpAllow(true));
    update(&mut st, Msg::SetMcpControl(true));
    let fx = update(&mut st, Msg::SetMcpAllow(false));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(!st.settings.mcp_allow && !st.settings.mcp_control);
    // Turning access on again does not bring control back.
    update(&mut st, Msg::SetMcpAllow(true));
    assert!(!st.settings.mcp_control);
}

#[test]
fn list_mode_defaults_to_list_saves_once_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert_eq!(st.settings.list_mode, ListMode::List);
    // Picking the mode already on screen saves nothing.
    assert!(update(&mut st, Msg::SetListMode(ListMode::List)).is_empty());
    let fx = update(&mut st, Msg::SetListMode(ListMode::Cards));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.settings.list_mode, ListMode::Cards);
    assert_eq!(st.to_config().ui.list_mode, ListMode::Cards);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let back = AppState::new(&dir, &st.to_config(), Layout::default());
    assert_eq!(back.settings.list_mode, ListMode::Cards);
}

#[test]
fn preset_view_mode_defaults_to_cards_saves_once_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert_eq!(st.settings.preset_view_mode, PresetViewMode::Cards);
    // Picking the mode already on screen saves nothing.
    assert!(update(&mut st, Msg::SetPresetViewMode(PresetViewMode::Cards)).is_empty());
    for mode in [PresetViewMode::List, PresetViewMode::Table] {
        let fx = update(&mut st, Msg::SetPresetViewMode(mode));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.settings.preset_view_mode, mode);
        assert_eq!(st.to_config().ui.preset_view_mode, mode);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let back = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(back.settings.preset_view_mode, mode);
    }
}

#[test]
fn accent_setting_defaults_to_blue_saves_and_roundtrips() {
    let mut st = state_with(&DeviceId::lan("a"));
    assert_eq!(st.settings.accent, AccentPref::Blue);
    let fx = update(&mut st, Msg::SetAccent(AccentPref::Rose));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.settings.accent, AccentPref::Rose);
    assert_eq!(st.to_config().ui.accent, AccentPref::Rose);
}

fn adapter(id: &str) -> GpuAdapter {
    GpuAdapter {
        id: id.into(),
        name: format!("GPU {id}"),
        vendor_id: 0x10de,
    }
}

#[test]
fn a_decode_mode_change_saves_and_reopens_the_tiles() {
    let mut st = plain_state();
    assert_eq!(st.settings.decode, DecodeMode::Auto);
    let fx = update(&mut st, Msg::SetDecodeMode(DecodeMode::Gpu));
    assert_eq!(st.settings.decode, DecodeMode::Gpu);
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::ApplyDecoder]
    ));
    assert!(
        update(&mut st, Msg::SetDecodeMode(DecodeMode::Gpu)).is_empty(),
        "same mode: nothing to do"
    );
}

#[test]
fn a_decode_adapter_change_saves_and_reopens_the_tiles() {
    let mut st = plain_state();
    assert_eq!(st.settings.decode_adapter, None);
    let id = "10de-2484-146b1458-a1".to_owned();
    let fx = update(&mut st, Msg::SetDecodeAdapter(Some(id.clone())));
    assert_eq!(st.settings.decode_adapter.as_deref(), Some(id.as_str()));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::ApplyDecoder]
    ));
    assert_eq!(st.to_config().media.decode_adapter, Some(id.clone()));
    assert!(update(&mut st, Msg::SetDecodeAdapter(Some(id))).is_empty());
    let fx = update(&mut st, Msg::SetDecodeAdapter(None));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::ApplyDecoder]
    ));
    assert_eq!(st.to_config().media.decode_adapter, None);
}

#[test]
fn in_cpu_mode_an_adapter_change_only_saves() {
    let mut st = plain_state();
    update(&mut st, Msg::SetDecodeMode(DecodeMode::Cpu));
    let fx = update(
        &mut st,
        Msg::SetDecodeAdapter(Some("8086-9a49-00000000-01".into())),
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
}

#[test]
fn found_gpus_land_in_the_state_and_the_saved_choice_loads() {
    let mut st = plain_state();
    assert!(st.gpu_adapters.is_empty());
    let list = vec![
        adapter("10de-2484-146b1458-a1"),
        adapter("8086-9a49-00000000-01"),
    ];
    assert!(update(&mut st, Msg::GpuAdaptersFound(list.clone())).is_empty());
    assert_eq!(st.gpu_adapters, list);

    let mut cfg = Config::default();
    cfg.media.decode = DecodeMode::Gpu;
    cfg.media.decode_adapter = Some("8086-9a49-00000000-01".into());
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let st = AppState::new(&dir, &cfg, Layout::default());
    assert_eq!(st.settings.decode, DecodeMode::Gpu);
    assert_eq!(
        st.settings.decode_adapter.as_deref(),
        Some("8086-9a49-00000000-01")
    );
}
