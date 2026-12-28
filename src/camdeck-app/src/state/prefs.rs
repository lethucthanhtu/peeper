//! App preferences: the settings page values and the messages that change them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use camdeck_config::areas::{Area, MapPoint};
use camdeck_config::model::{
    AccentPref, AudioConfig, BridgeConfig, CameraPresetSchedule, DetectionConfig, GamepadConfig, LanguagePref,
    ListMode, MapConfig, McpConfirmation, NotificationConfig, PresetArea, PresetViewMode,
    SharperZoom, ShortcutsConfig, ThemePref, UpdatesConfig,
};
use camdeck_core::caps::{DecodeMode, LiveQuality};

use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, day_events_request, unrouted};

/// Settings that are saved to `config.toml`, plus the default snapshot folder.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsView {
    pub language: LanguagePref,
    pub theme: ThemePref,
    pub accent: AccentPref,
    pub system_title_bar: bool,
    /// Keep floating popups above every window (strict mode), not only on arrival.
    pub popups_on_top: bool,
    /// Closing the window hides Peeper to the Windows tray instead of quitting.
    pub close_to_tray: bool,
    /// Launch Peeper minimised to the tray when Windows start-up runs it.
    pub start_minimized: bool,
    /// Calmer motion: no fades or spinners (`[ui] reduce_motion`).
    pub reduce_motion: bool,
    /// Camera sidebar display mode: rows or cards with a preview (ADR-0058).
    pub list_mode: ListMode,
    /// PTZ preset picker display mode: thumbnail cards, compact list, or table.
    pub preset_view_mode: PresetViewMode,
    pub decode: DecodeMode,
    /// The GPU that decodes (`GpuAdapter::id`); `None` is the system default. Used by Auto and GPU.
    pub decode_adapter: Option<String>,
    /// Mute the talking tile's live audio while talk is on (half duplex, ADR-0054).
    pub mute_live_while_talking: bool,
    /// Sharper digital zoom (ADR-0053).
    pub sharper_zoom: SharperZoom,
    pub snapshot_dir: Option<PathBuf>,
    /// `None` means the snapshot folder.
    pub record_dir: Option<PathBuf>,
    /// The last folder a clip was exported to.
    pub clip_dir: Option<PathBuf>,
    /// The user's Videos folder, the default for clips when allowed.
    pub videos_dir: Option<PathBuf>,
    pub log_level: Option<String>,
    pub notifications: NotificationConfig,
    pub gamepad: GamepadConfig,
    /// Keyboard shortcut overrides (see `crate::actions`).
    pub shortcuts: ShortcutsConfig,
    pub updates: UpdatesConfig,
    /// Eco mode (ADR-0034): the lowest resource use that still raises alarms.
    pub eco: bool,
    /// AI agents may read status, cameras, snapshots and alarms over loopback HTTP on
    /// `127.0.0.1:mcp_http_port` (ADR-0047). The listener runs only while this is on.
    pub mcp_allow: bool,
    /// AI agents may also change things (focus, layout, recording, Eco, detection, PTZ). Needs
    /// mcp_allow.
    pub mcp_control: bool,
    pub mcp_confirmation: McpConfirmation,
    /// The HTTP port; `0` until agents are first allowed, then kept (never changed silently).
    pub mcp_http_port: u16,
    /// "Turn off cloud sync completely": the client never calls the sync backend and the account
    /// UI is hidden (local mode). Offered only while signed out.
    pub cloud_off: bool,
    /// "Sync camera passwords" (ADR-0081): LAN camera passwords travel through the record sync.
    /// Device-local and on by default; never set from the server or from the synced preferences.
    pub sync_passwords: bool,
    /// The Easy or Strict choice made on the sign-in form, and when. Used only if that sign-in
    /// creates the account; `None` means no record (Strict).
    pub sync_choice: Option<camdeck_config::model::ModeChoice>,
    /// Whether the Windows Run key starts Peeper at sign-in. Read from the registry, not saved
    /// to config.toml.
    pub run_on_startup: bool,
    /// Local motion and object detection (ADR-0025).
    pub detection: DetectionConfig,
    /// Experimental per-camera speech analysis settings.
    pub audio: AudioConfig,
    /// The switches of the 2D map.
    pub map: MapConfig,
    pub bridges: BTreeMap<String, BridgeConfig>,
    /// User-assigned PTZ preset names: `device_id -> (preset_id -> name)`.
    pub preset_names: BTreeMap<String, BTreeMap<String, String>>,
    /// Local detection areas per PTZ preset: `device_id -> (preset_id -> area)`.
    pub preset_areas: BTreeMap<String, BTreeMap<String, PresetArea>>,
    /// Cameras whose own detection area follows the active preset's area (ADR-0027, opt-in).
    pub preset_area_sync: BTreeSet<String>,
    /// Per-camera live quality; a camera without an entry plays on `Auto`.
    pub live_quality: BTreeMap<String, LiveQuality>,
    /// Per-camera scheduled PTZ presets: `device_id -> schedule`.
    pub preset_schedules: BTreeMap<String, CameraPresetSchedule>,
    /// User-defined camera areas (ADR-0060). Each physical camera belongs to at most one area.
    pub areas: Vec<Area>,
    /// Saved 2D sketch map marker positions (`device_id` -> logical map point, ADR-0060 addendum).
    pub map_cameras: BTreeMap<String, MapPoint>,
    /// `DataDir::snapshots_default()`, used when `snapshot_dir` is `None`.
    pub snapshots_default: PathBuf,
    /// `DataDir::recordings_default()`, used when `record_dir` is `None`.
    pub recordings_default: PathBuf,
    /// `DataDir::detect_gpu_marker()`: the GPU crash marker of the detection worker.
    pub detect_gpu_marker: PathBuf,
    /// `<DataDir>/sitemap/learned.json`: what the story engine learned.
    pub learned_file: PathBuf,
}

/// Changes an app preference and saves the config.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::SetRunOnStartup(on) => {
            if state.settings.run_on_startup == on {
                return Vec::new();
            }
            state.settings.run_on_startup = on;
            vec![Effect::SetRunOnStartup(on)]
        }
        Msg::RunOnStartupIs(on) => {
            state.settings.run_on_startup = on;
            Vec::new()
        }
        Msg::SetAutoUpdates(on) => {
            if state.settings.updates.auto_check == on {
                return Vec::new();
            }
            state.settings.updates.auto_check = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetAutoDownload(on) => {
            if state.settings.updates.auto_download == on {
                return Vec::new();
            }
            state.settings.updates.auto_download = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetLanguage(language) => {
            state.settings.language = language;
            crate::i18n::sync_lang(language);
            vec![Effect::SaveConfig]
        }
        Msg::SetTheme(theme) => {
            state.settings.theme = theme;
            vec![Effect::SaveConfig]
        }
        Msg::SetAccent(accent) => {
            state.settings.accent = accent;
            vec![Effect::SaveConfig]
        }
        Msg::SetListMode(mode) => {
            if state.settings.list_mode == mode {
                return Vec::new();
            }
            state.settings.list_mode = mode;
            vec![Effect::SaveConfig]
        }
        Msg::SetPresetViewMode(mode) => {
            if state.settings.preset_view_mode == mode {
                return Vec::new();
            }
            state.settings.preset_view_mode = mode;
            vec![Effect::SaveConfig]
        }
        Msg::SetSystemTitleBar(use_system) => {
            state.settings.system_title_bar = use_system;
            vec![Effect::SaveConfig]
        }
        Msg::SetPopupsOnTop(on_top) => {
            state.settings.popups_on_top = on_top;
            vec![Effect::SaveConfig]
        }
        Msg::SetCloseToTray(on) => {
            if state.settings.close_to_tray == on {
                return Vec::new();
            }
            state.settings.close_to_tray = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetReduceMotion(on) => {
            if state.settings.reduce_motion == on {
                return Vec::new();
            }
            state.settings.reduce_motion = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetStartMinimized(on) => {
            if state.settings.start_minimized == on {
                return Vec::new();
            }
            state.settings.start_minimized = on;
            let mut fx = vec![Effect::SaveConfig];
            if state.settings.run_on_startup {
                fx.push(Effect::SetRunOnStartup(true));
            }
            fx
        }
        Msg::SetEco(on) => {
            if state.settings.eco == on {
                return Vec::new();
            }
            state.settings.eco = on;
            let mut fx = vec![Effect::SaveConfig];
            if on {
                fx.extend(super::scan::on_eco(state));
            }
            // Eco off lifts the gate: a fetch it held back goes out now, once.
            if !on && state.day_events.take_deferred() {
                fx.extend(day_events_request(state));
            }
            // So does the automatic scan of an open Map.
            if !on {
                fx.extend(crate::sitemap::update(
                    state,
                    crate::sitemap::SitemapMsg::AutoScanSwitched,
                ));
            }
            fx
        }
        Msg::SetMcpAllow(on) => {
            // Without agent access there is nothing to control, so control goes off with it.
            let control = state.settings.mcp_control && on;
            if state.settings.mcp_allow == on && state.settings.mcp_control == control {
                return Vec::new();
            }
            state.settings.mcp_allow = on;
            state.settings.mcp_control = control;
            if on && state.settings.mcp_http_port == 0 {
                state.settings.mcp_http_port = crate::mcp_http::random_port(0);
            }
            vec![Effect::SaveConfig]
        }
        Msg::McpHttpNewPort => {
            if !state.settings.mcp_allow {
                return Vec::new();
            }
            state.settings.mcp_http_port =
                crate::mcp_http::random_port(state.settings.mcp_http_port);
            vec![Effect::SaveConfig]
        }
        Msg::McpHttpRegenerate => {
            if !state.settings.mcp_allow {
                return Vec::new();
            }
            state.mcp_http_epoch += 1;
            Vec::new()
        }
        Msg::SetMcpControl(on) => {
            if state.settings.mcp_control == on || (on && !state.settings.mcp_allow) {
                return Vec::new();
            }
            state.settings.mcp_control = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetMcpConfirmation(mode) => {
            let changed = std::mem::replace(&mut state.settings.mcp_confirmation, mode) != mode;
            changed.then_some(Effect::SaveConfig).into_iter().collect()
        }
        Msg::SetDecodeMode(mode) => {
            if state.settings.decode == mode {
                return Vec::new();
            }
            state.settings.decode = mode;
            // The running tiles keep their decoder until reopened, so apply it now.
            vec![Effect::SaveConfig, Effect::ApplyDecoder]
        }
        Msg::SetDecodeAdapter(adapter) => {
            if state.settings.decode_adapter == adapter {
                return Vec::new();
            }
            state.settings.decode_adapter = adapter;
            let mut fx = vec![Effect::SaveConfig];
            // In CPU mode the adapter is not used, so nothing needs to restart.
            if state.settings.decode != DecodeMode::Cpu {
                fx.push(Effect::ApplyDecoder);
            }
            fx
        }
        Msg::GpuAdaptersFound(adapters) => {
            state.gpu_adapters = adapters;
            Vec::new()
        }
        Msg::SetSharperZoom(mode) => {
            if state.settings.sharper_zoom == mode {
                return Vec::new();
            }
            state.settings.sharper_zoom = mode;
            vec![Effect::SaveConfig]
        }
        Msg::SetMuteLiveWhileTalking(on) => {
            if state.settings.mute_live_while_talking == on {
                return Vec::new();
            }
            state.settings.mute_live_while_talking = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetSnapshotDir(dir) => {
            state.settings.snapshot_dir = dir;
            vec![Effect::SaveConfig]
        }
        Msg::SetRecordDir(dir) => {
            state.settings.record_dir = dir;
            vec![Effect::SaveConfig]
        }
        Msg::SetLogLevel(level) => {
            state.settings.log_level = level;
            vec![Effect::SaveConfig]
        }
        Msg::SetNotificationConfig(cfg) => {
            state.settings.notifications = cfg;
            vec![Effect::SaveConfig]
        }
        Msg::SetGamepadConfig(cfg) => {
            if state.settings.gamepad == cfg {
                return vec![];
            }
            state.settings.gamepad = cfg;
            vec![Effect::SaveConfig]
        }
        Msg::SetShortcuts(cfg) => {
            if state.settings.shortcuts == cfg {
                return vec![];
            }
            state.settings.shortcuts = cfg;
            vec![Effect::SaveConfig]
        }
        Msg::RememberPopupRect(kind, rect) => {
            if kind.is_empty() || rect.width == 0 || rect.height == 0 {
                return vec![];
            }
            if state.layout.popups.get(&kind) == Some(&rect) {
                return vec![];
            }
            state.layout.popups.insert(kind, rect);
            vec![Effect::SaveLayout]
        }
        other => unrouted(other),
    }
}

/// The saved map positions, each one clamped to the map; a position that cannot be used is dropped.
pub(super) fn sanitized_map_cameras(
    saved: &BTreeMap<String, MapPoint>,
) -> BTreeMap<String, MapPoint> {
    saved
        .iter()
        .filter_map(|(k, v)| v.sanitize().map(|p| (k.clone(), p)))
        .collect()
}

/// Agent access as loaded. Before ADR-0047's addendum, access meant a same-user pipe and HTTP was a
/// second switch; now access opens a loopback port. A config that allowed agents without HTTP
/// never agreed to a port, so access starts off (once: the next save records `http = allow`).
/// Agent access stays on only for a config that agreed to HTTP and has a port: a stdio-era file
/// (`http = false`) or one without a port (`http_port = 0`) starts with access off, so the switch
/// never shows on while nothing listens, and turning it on again picks a port.
pub(super) fn mcp_allow_after_migration(mcp: &camdeck_config::model::McpConfig) -> bool {
    mcp.allow && mcp.http && mcp.http_port != 0
}
