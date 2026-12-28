//! The config saved for `Effect::SaveConfig`.

use camdeck_config::model::{CameraConfig, Config};

use super::AppState;

impl AppState {
    /// The config to save for `Effect::SaveConfig`.
    pub fn to_config(&self) -> Config {
        let mut c = Config {
            log_level: self.settings.log_level.clone(),
            camera: self
                .cameras
                .iter()
                .map(|v| {
                    let mut c = CameraConfig::from(v);
                    c.group = self.group(&v.id).unwrap_or_default().to_owned();
                    c
                })
                .collect(),
            bridges: self.settings.bridges.clone(),
            ..Config::default()
        };
        c.ui.language = self.settings.language;
        c.ui.theme = self.settings.theme;
        c.ui.accent = self.settings.accent;
        c.ui.list_mode = self.settings.list_mode;
        c.ui.preset_view_mode = self.settings.preset_view_mode;
        c.ui.system_title_bar = self.settings.system_title_bar;
        c.ui.popups_on_top = self.settings.popups_on_top;
        c.ui.close_to_tray = self.settings.close_to_tray;
        c.ui.start_minimized = self.settings.start_minimized;
        c.ui.reduce_motion = self.settings.reduce_motion;
        c.media.decode = self.settings.decode;
        c.media.decode_adapter = self.settings.decode_adapter.clone();
        c.media.mute_live_while_talking = self.settings.mute_live_while_talking;
        c.media.sharper_zoom = self.settings.sharper_zoom;
        c.snapshots.dir = self.settings.snapshot_dir.clone();
        c.recordings.dir = self.settings.record_dir.clone();
        c.recordings.clip_dir = self.settings.clip_dir.clone();
        c.notifications = self.settings.notifications.clone();
        c.gamepad = self.settings.gamepad.clone();
        c.shortcuts = self.settings.shortcuts.clone();
        c.updates = self.settings.updates.clone();
        c.performance.eco = self.settings.eco;
        c.mcp.allow = self.settings.mcp_allow;
        c.mcp.control = self.settings.mcp_control;
        c.mcp.confirmation = self.settings.mcp_confirmation;
        // `http` now records that access was granted knowing it opens a port (ADR-0047).
        c.mcp.http = self.settings.mcp_allow;
        c.mcp.http_port = self.settings.mcp_http_port;
        c.sync.cloud_off = self.settings.cloud_off;
        c.sync.sync_passwords = self.settings.sync_passwords;
        c.sync.first_mode = self.settings.sync_choice.clone();
        c.detection = self.settings.detection.clone();
        c.audio = self.settings.audio.clone();
        c.map = self.settings.map.clone();
        c.preset_names = self.settings.preset_names.clone();
        c.preset_areas = self.settings.preset_areas.clone();
        c.preset_area_sync = self.settings.preset_area_sync.clone();
        c.live_quality = self.settings.live_quality.clone();
        c.preset_schedules = self.settings.preset_schedules.clone();
        c.areas = self.settings.areas.clone();
        c.map_cameras = self.settings.map_cameras.clone();
        c
    }
}
