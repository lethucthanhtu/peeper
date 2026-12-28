//! App state and effects.
//!
//! [`update`] is a pure reducer: it changes [`AppState`] and returns the [`Effect`]s the
//! composition root (`wiring::apply`) executes. It does no I/O. Secrets pass through
//! as effects only and are never stored in the state.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use camdeck_config::areas::sanitize_areas;
use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::StreamId;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;
use camdeck_media::path::{GpuAdapter, TileView};

use crate::sync_flow::SyncFlow;

mod alarms;
mod app_update;
mod areas;
mod audio;
mod bridges;
mod cameras;
mod controls;
mod detection;
mod effect;
mod live;
mod map;
mod msg;
pub mod pan_measure;
mod playback;
mod prefs;
mod presets;
pub mod preview;
mod ptz;
mod recording;
mod rename;
mod router;
pub mod scan;
mod schedule;
mod shell;
mod speech;
mod sync;
mod to_config;

pub use alarms::{
    AlarmView, CLOCK_SKEW_TOLERANCE, HISTORY_WINDOW, NotificationCenter, STARTUP_SUMMARY_DELAY,
    ThumbFailure, ThumbPixels, ThumbState,
};
pub use app_update::UpdateStatus;
pub use areas::AreaSummary;
pub use audio::AudioState;
pub use bridges::AccountOp;
pub use cameras::{CameraView, GROUP_MAX_CHARS, clean_group};
pub use detection::DetectView;
pub use effect::Effect;
pub(crate) use map::window_msgs;
pub use msg::Msg;
pub use playback::{PlaybackListError, PlaybackState, PlaybackStatus};
pub use prefs::SettingsView;
pub use presets::{PRESET_THUMB_GOTO_SETTLE, PRESET_THUMB_OBSERVED_SETTLE};
pub(crate) use ptz::OWN_MOVE_WINDOW;
pub use ptz::{PtzCmd, PtzObservation};
pub use recording::RecordEvent;
pub use router::update;
pub use shell::{Banner, BannerKind, Dialog, Dialogs};
pub use speech::SpeechStatus;

use alarms::autoplay_alarm;
use cameras::load_groups;
use controls::quick_effects;
use detection::{area_sync_schedule, set_preset_area};
use playback::day_events_request;
use prefs::{mcp_allow_after_migration, sanitized_map_cameras};

/// Everything the UI draws from. [`update`] changes it; the app also sets a few live
/// fields (such as `mcp_agents`) each frame.
#[derive(Clone, Debug)]
pub struct AppState {
    pub cameras: Vec<CameraView>,
    /// The list group (room) of each camera that has one; saved as `[[camera]] group`. Kept
    /// apart from [`CameraView`] so editing a camera's connection never loses it.
    pub groups: HashMap<DeviceId, String>,
    pub layout: Layout,
    /// Current page of `layout.pages`.
    pub page: usize,
    /// Fullscreen slot on the current page.
    pub fullscreen: Option<usize>,
    pub banners: Vec<Banner>,
    /// The file behind each "saved" banner, for the toast's **Open folder** button (UX-45).
    pub saved_paths: crate::saved_folder::SavedPaths,
    pub tiles: HashMap<DeviceId, TileView>,
    /// Hardware GPUs found at startup (empty until [`Msg::GpuAdaptersFound`] arrives, and on
    /// machines without one). The Settings picker shows when there are two or more.
    pub gpu_adapters: Vec<GpuAdapter>,
    pub dialogs: Dialogs,
    pub settings: SettingsView,
    /// Last stream sent per device, so `StreamChosen` switches only on change.
    pub chosen: HashMap<DeviceId, StreamId>,
    /// PTZ presets per device, fetched when its tile goes live.
    pub presets: HashMap<DeviceId, Vec<Preset>>,
    /// Preset IDs per LAN device whose names were borrowed from a linked cloud twin (ADR-0059).
    pub cloud_named_presets: HashMap<DeviceId, HashSet<PresetId>>,
    /// Decoded preset preview thumbnails keyed by `(device, preset)` with a monotonic revision
    /// so the UI texture cache uploads refreshed frames cleanly (ADR-0056).
    pub preset_thumbs: HashMap<(DeviceId, PresetId), (u64, ThumbPixels)>,
    preset_thumb_rev: u64,
    /// Active playback view, if open.
    pub playback: Option<PlaybackState>,
    /// Whether the 2D area sketch map is open in the central pane (ADR-0060 addendum).
    pub map_open: bool,
    /// The owner pressed Stop on the open Map: no camera turns by itself until the Map is left.
    /// Hiding the window does not clear it.
    pub map_stopped: bool,
    /// The window is hidden, so a Map screen that is still drawn starts no visit.
    pub map_hidden: bool,
    /// Whether developer-preview features (the 3D build) are on: [`preview::PREVIEW`] at start.
    pub preview: bool,
    /// When each running recording started.
    pub recordings: HashMap<DeviceId, Instant>,
    pub audio: AudioState,
    /// The speech analyzer's last report per camera. Show [`AppState::speech_status`] instead: a
    /// report outlives neither the stream nor the switch.
    pub analyzer_status: HashMap<DeviceId, SpeechStatus>,
    /// Push-to-talk (ADR-0017).
    pub talk: crate::talk::TalkState,
    pub quick: crate::quick::QuickState,
    pub cam_settings: crate::cam_settings::CamSettingsState,
    pub area: crate::detection_area::AreaState,
    /// Pacing of preset-area pushes to the cameras (ADR-0027).
    pub area_sync: crate::area_sync::AreaSync,
    pub maint: crate::maintenance::MaintState,
    pub clip: crate::clip::ClipState,
    pub notifications: NotificationCenter,
    /// What running devices report about themselves, for [`AppState::display_name`].
    pub names: crate::names::NameBook,
    /// The update check shown in the About dialog.
    pub update: UpdateStatus,
    /// Sign-in and sync (ADR-0061).
    pub sync: SyncFlow,
    /// When the next record round runs by itself.
    pub sync_auto: crate::record_sync::schedule::AutoSync,
    /// Cloud accounts that keep no sign-in for sync yet; the host asks for one sign-in.
    pub unsynced_sign_ins: Vec<crate::record_sync::bridge_login_store::UnsyncedSignIn>,
    /// The cloud accounts and camera links of the config file, for the sync status (ADR-0084).
    pub sync_inventory: Option<crate::record_sync::status::Inventory>,
    /// Rounds in a row that pushed nothing while an account could not sync.
    pub sync_anomaly: crate::record_sync::anomaly::Anomaly,
    /// How many AI agents are connected through `peeper-mcp` right now (ADR-0038). The app sets it each frame.
    pub mcp_agents: usize,
    /// How the HTTP helper is doing, for the connect panel. The app sets it each frame.
    pub mcp_http_status: crate::mcp_http::HttpStatus,
    /// Counts token replacements; the app restarts the HTTP listener when it changes.
    pub mcp_http_epoch: u64,
    /// Agent access was switched off once at startup because the saved config allowed agents
    /// before access meant an open loopback port (ADR-0047). The app shows a notice and clears it.
    pub mcp_migrated_off: bool,
    /// A developer build: updates are offered as a download link, never installed in place.
    pub dev_build: bool,
    /// An automatic check is running while an update is ready to install (ADR-0039).
    recheck: bool,
    /// The preset each camera was last sent to; cleared by a manual move, so a camera whose
    /// view is unknown has no entry.
    pub active_preset: HashMap<DeviceId, PresetId>,
    /// How many times each camera was moved; detection lets the picture settle after a change.
    pub ptz_moves: HashMap<DeviceId, u64>,
    ptz_activity: HashMap<DeviceId, Instant>,
    /// The camera's `ptz_moves` when its scheduled goto was sent: a late "reached" counts only
    /// when no other move came in between.
    pending_scheduled: HashMap<DeviceId, u64>,
    /// Cameras whose position is being polled: only there can a preset cleared by a scene jump
    /// be found again.
    pub(crate) ptz_observing: HashSet<DeviceId>,
    /// Preset moves on their way or seen arriving (only cameras whose position is polled, so
    /// the arrival can be seen); see [`DetectView::travelling`] and [`DetectView::arrived`].
    arrivals: crate::preset_arrival::Arrivals,
    /// Cameras whose PTZ commands fail right now; see [`crate::ptz_failure`].
    pub ptz_failures: crate::ptz_failure::PtzFailures,
    pub preset_undo: crate::preset_undo::PresetUndo,
    /// Pure scheduler for timed PTZ preset moves.
    pub preset_scheduler: crate::preset_schedule::PresetScheduler,
    playback_seq: u64,
    /// The alarm lists read for the playback timeline, per camera and day (ADR-0037).
    pub day_events: crate::day_events::DayEvents,
    /// The window is minimised, covered or unfocused (`eco::Window::away`).
    pub window_away: bool,
    /// When the app started. Alarms older than this go to the centre without a toast.
    pub started_at: std::time::SystemTime,
    /// The spatial site map (ADR-0064).
    pub sitemap: crate::sitemap::SitemapState,
    /// PTZ panorama scan (ADR-0046).
    pub scan: scan::ScanState,
    /// Measuring how far a PTZ camera can turn (ADR-0074).
    pub pan_measure: pan_measure::MeasureState,
}

impl AppState {
    pub fn new(dir: &DataDir, config: &Config, layout: Layout) -> AppState {
        let mut s = AppState {
            cameras: config
                .camera
                .iter()
                .cloned()
                .map(CameraView::from)
                .collect(),
            groups: load_groups(&config.camera),
            layout,
            page: 0,
            fullscreen: None,
            banners: Vec::new(),
            saved_paths: Default::default(),
            tiles: HashMap::new(),
            gpu_adapters: Vec::new(),
            dialogs: Dialogs::default(),
            settings: SettingsView {
                language: config.ui.language,
                theme: config.ui.theme,
                accent: config.ui.accent,
                system_title_bar: config.ui.system_title_bar,
                popups_on_top: config.ui.popups_on_top,
                close_to_tray: config.ui.close_to_tray,
                start_minimized: config.ui.start_minimized,
                reduce_motion: config.ui.reduce_motion,
                list_mode: config.ui.list_mode,
                preset_view_mode: config.ui.preset_view_mode,
                decode: config.media.decode,
                decode_adapter: config.media.decode_adapter.clone(),
                mute_live_while_talking: config.media.mute_live_while_talking,
                sharper_zoom: config.media.sharper_zoom,
                snapshot_dir: config.snapshots.dir.clone(),
                record_dir: config.recordings.dir.clone(),
                clip_dir: config.recordings.clip_dir.clone(),
                videos_dir: crate::paths::videos_dir(),
                log_level: config.log_level.clone(),
                notifications: config.notifications.clone(),
                gamepad: config.gamepad.clone(),
                shortcuts: config.shortcuts.clone(),
                updates: config.updates.clone(),
                eco: config.performance.eco,
                mcp_allow: mcp_allow_after_migration(&config.mcp),
                mcp_control: config.mcp.control && mcp_allow_after_migration(&config.mcp),
                mcp_confirmation: config.mcp.confirmation,
                mcp_http_port: config.mcp.http_port,
                cloud_off: config.sync.cloud_off,
                sync_passwords: config.sync.sync_passwords,
                sync_choice: config.sync.first_mode.clone(),
                run_on_startup: false,
                detection: config.detection.clone(),
                audio: config.audio.clone(),
                map: config.map.clone(),
                bridges: config.bridges.clone(),
                preset_names: config.preset_names.clone(),
                preset_areas: config.preset_areas.clone(),
                preset_area_sync: config.preset_area_sync.clone(),
                live_quality: config.live_quality.clone(),
                preset_schedules: config.preset_schedules.clone(),
                areas: sanitize_areas(config.areas.clone()),
                map_cameras: sanitized_map_cameras(&config.map_cameras),
                snapshots_default: dir.snapshots_default(),
                recordings_default: dir.recordings_default(),
                detect_gpu_marker: dir.detect_gpu_marker(),
                learned_file: dir.root().join("sitemap").join("learned.json"),
            },
            chosen: HashMap::new(),
            presets: HashMap::new(),
            cloud_named_presets: HashMap::new(),
            preset_thumbs: HashMap::new(),
            preset_thumb_rev: 0,
            active_preset: HashMap::new(),
            ptz_moves: HashMap::new(),
            ptz_activity: HashMap::new(),
            pending_scheduled: HashMap::new(),
            ptz_observing: HashSet::new(),
            arrivals: crate::preset_arrival::Arrivals::default(),
            ptz_failures: crate::ptz_failure::PtzFailures::default(),
            preset_undo: crate::preset_undo::PresetUndo::default(),
            playback: None,
            map_open: false,
            map_stopped: false,
            map_hidden: false,
            preview: preview::PREVIEW,
            recordings: HashMap::new(),
            audio: AudioState::default(),
            analyzer_status: HashMap::new(),
            talk: crate::talk::TalkState::default(),
            quick: crate::quick::QuickState::default(),
            cam_settings: crate::cam_settings::CamSettingsState::default(),
            area: crate::detection_area::AreaState::default(),
            area_sync: crate::area_sync::AreaSync::default(),
            maint: crate::maintenance::MaintState::default(),
            clip: crate::clip::ClipState::default(),
            notifications: NotificationCenter::default(),
            names: Default::default(),
            update: UpdateStatus::Idle,
            sync: SyncFlow::default(),
            sync_auto: Default::default(),
            unsynced_sign_ins: Vec::new(),
            sync_inventory: None,
            sync_anomaly: Default::default(),
            mcp_agents: 0,
            mcp_http_status: crate::mcp_http::HttpStatus::Off,
            mcp_http_epoch: 0,
            mcp_migrated_off: config.mcp.allow && !mcp_allow_after_migration(&config.mcp),
            dev_build: false,
            recheck: false,
            preset_scheduler: crate::preset_schedule::PresetScheduler::new(),
            playback_seq: 0,
            day_events: Default::default(),
            window_away: false,
            started_at: std::time::SystemTime::now(),
            sitemap: Default::default(),
            scan: Default::default(),
            pan_measure: Default::default(),
        };
        s.normalize_layout();
        if let Some((page, slot)) = s.layout.fullscreen
            && page < s.layout.pages.len()
        {
            s.page = page;
            s.fullscreen = Some(slot);
        }
        s
    }
}

/// The fallback of every feature reducer. [`update`] routes each message to the one
/// reducer that handles it, so this only runs after a routing mistake: it fails debug
/// builds and logs in release builds. It never logs the message, which may hold a secret.
fn unrouted(_msg: Msg) -> Vec<Effect> {
    debug_assert!(false, "a message reached a reducer that does not handle it");
    tracing::error!("state: a message reached a reducer that does not handle it");
    Vec::new()
}

#[cfg(test)]
mod tests;
