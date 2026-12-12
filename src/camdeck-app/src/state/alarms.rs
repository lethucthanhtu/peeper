//! Alarms: receiving them, the notification center, alarm pictures and toasts.

use std::collections::{HashMap, HashSet};

use camdeck_core::caps::EventKind;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::{AlarmEvent, Image};

use super::effect::Effect;
use super::msg::Msg;
use super::playback::PlaybackStatus;
use super::{AppState, unrouted, update};

mod wake;
#[cfg(test)]
pub use wake::CATCH_UP_START;
pub use wake::Wake;

/// One alarm entry in the notification history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlarmView {
    pub id: AlarmId,
    pub device_id: DeviceId,
    pub camera_name: String,
    pub kind: EventKind,
    pub at: std::time::SystemTime,
    pub has_picture: bool,
    pub read: bool,
    /// Optional local status detail (e.g. a failed scheduled preset move).
    pub detail: Option<String>,
}

/// A downscaled alarm preview: straight-alpha RGBA8, shared so a message can be cloned cheaply.
#[derive(Clone, PartialEq, Eq)]
pub struct ThumbPixels {
    pub size: [usize; 2],
    pub rgba: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for ThumbPixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbPixels")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Why a preview could not be produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbFailure {
    /// The picture is encrypted and the camera's verification code is missing or wrong.
    Locked,
    /// Anything else: offline, no such picture, undecodable.
    Failed,
}

/// Where a list preview stands. An entry is dropped once the UI has uploaded its pixels
/// (`Ready` is transient), so the state never holds more than a few decoded previews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbState {
    Loading,
    Ready(ThumbPixels),
    Locked,
    Failed,
}

/// In-app notification centre state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationCenter {
    pub open: bool,
    pub alarms: Vec<AlarmView>,
    pub unread: usize,
    /// UI-only filter by camera
    pub filter_camera: Option<DeviceId>,
    /// UI-only filter by event kind
    pub filter_kind: Option<EventKind>,
    /// Active picture viewer popup: device, alarm, decoded image (`None` while loading or on
    /// error) and the alarm's index among that device's picture-bearing alarms (for prev/next).
    pub viewing_picture: Option<(DeviceId, AlarmId, Option<Image>, Option<usize>)>,
    /// List previews that are loading, waiting for upload, or known to be unavailable.
    pub thumbs: HashMap<(DeviceId, AlarmId), ThumbState>,
    /// The last-seen marker read at start-up (when Peeper last ran). `None` on the first
    /// run, and then nothing counts as missed.
    pub seen_before: Option<std::time::SystemTime>,
    /// Old events stamped after `seen_before` that would have toasted.
    pub missed: usize,
    /// Whether the start-up summary wait has been scheduled.
    pub summary_scheduled: bool,
    /// Per camera, when its history batch opened: the arrival of its first event stamped
    /// before start-up. History is classified by this batch, not only by the camera clock.
    pub history_since: HashMap<DeviceId, std::time::SystemTime>,
    /// Alarms that came from a camera while it was scanned or just after: filed, but never
    /// toasted (ADR-0046 section 7).
    pub during_scan: HashSet<AlarmId>,
    /// The last wake-up from sleep; its catch-up window decides which events are late.
    pub wake: Option<Wake>,
    /// Events from the sleep that would have toasted, for the summary.
    pub missed_asleep: usize,
}

impl NotificationCenter {
    pub const MAX_ALARMS: usize = 500;
    /// Preview fetches that may run at once; each one holds a full-size picture while decoding.
    pub const MAX_THUMBS_IN_FLIGHT: usize = 3;

    /// Whether another preview fetch may start.
    pub fn can_request_thumb(&self) -> bool {
        self.thumbs
            .values()
            .filter(|t| matches!(t, ThumbState::Loading))
            .count()
            < Self::MAX_THUMBS_IN_FLIGHT
    }

    pub fn mark_all_read(&mut self) {
        for a in &mut self.alarms {
            a.read = true;
        }
        self.unread = 0;
    }

    pub fn mark_read(&mut self, alarm_id: &AlarmId) {
        if let Some(a) = self.alarms.iter_mut().find(|a| &a.id == alarm_id)
            && !a.read
        {
            a.read = true;
            self.unread = self.unread.saturating_sub(1);
        }
    }

    /// Adds an alarm newest first, by time. Returns `false` and changes nothing when the
    /// centre already holds this id (the bridge resends history after a restart).
    pub fn push(&mut self, alarm: AlarmView) -> bool {
        if self.alarms.iter().any(|a| a.id == alarm.id) {
            return false;
        }
        let at = self
            .alarms
            .iter()
            .position(|a| a.at <= alarm.at)
            .unwrap_or(self.alarms.len());
        self.alarms.insert(at, alarm);
        if self.alarms.len() > Self::MAX_ALARMS {
            self.alarms.truncate(Self::MAX_ALARMS);
            let alarms = &self.alarms;
            self.during_scan
                .retain(|id| alarms.iter().any(|a| &a.id == id));
        }
        self.unread = self.alarms.iter().filter(|a| !a.read).count();
        true
    }
}

/// How long after the first missed event the start-up summary shows; history comes in
/// pages, so this lets the count settle.
pub const STARTUP_SUMMARY_DELAY: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a camera's history batch stays open after its first old event arrives. The
/// batch opens whenever that first old event comes (a slow login with MFA or a captcha
/// still gets its summary); old events after the batch closes (a reconnect replaying
/// history) are not counted, so a reconnect never raises another summary.
pub const HISTORY_WINDOW: std::time::Duration = std::time::Duration::from_secs(120);

/// A camera clock may run this far ahead of the PC: inside an open history batch, an
/// event stamped in the future, by less than this, still counts as history, not as live.
pub const CLOCK_SKEW_TOLERANCE: std::time::Duration = std::time::Duration::from_secs(300);

/// Receives alarms and drives the notification center.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::AlarmReceived(alarm) => receive_alarm(state, alarm, None, true),
        Msg::LocalAlarm(alarm, preview) => receive_alarm(state, alarm, preview, false),
        Msg::StartupSummaryDue => {
            // History that arrives after this (a slow second login) gets its own summary.
            state.notifications.summary_scheduled = false;
            let closed = std::mem::take(&mut state.notifications.missed);
            let asleep = std::mem::take(&mut state.notifications.missed_asleep);
            let n = closed + asleep;
            let cfg = &state.settings.notifications;
            if n == 0
                || !cfg.enabled
                || cfg.at_startup != camdeck_config::model::StartupNotify::Summary
                || dnd_active(cfg)
            {
                return Vec::new();
            }
            vec![Effect::ShowToast {
                camera_name: crate::brand::APP_NAME.to_owned(),
                // Both at once only if the PC slept right after start-up; "closed" wins.
                kind_label: if closed > 0 {
                    crate::i18n::notify::closed_summary(n)
                } else {
                    crate::i18n::notify::asleep_summary(n)
                },
                time_label: String::new(),
                picture_path: None,
                // Clicking it runs the Notifications action instead of focusing a camera.
                device_id: DeviceId::new(crate::actions::toast_launch(
                    crate::actions::ActionId::Notifications,
                )),
                alarm_id: None,
            }]
        }
        Msg::WokeFromSleep { woke_at } => {
            // A new sleep starts a new catch-up: the old batches are dropped.
            state.notifications.wake = Some(Wake::new(woke_at));
            Vec::new()
        }
        Msg::ToggleNotificationCenter => {
            let open = !state.notifications.open;
            set_notification_center(state, open);
            Vec::new()
        }
        Msg::OpenNotificationCenter => {
            set_notification_center(state, true);
            Vec::new()
        }
        Msg::CloseNotificationCenter => {
            state.notifications.open = false;
            Vec::new()
        }
        Msg::MarkAllAlarmsRead => {
            state.notifications.mark_all_read();
            Vec::new()
        }
        Msg::MarkAlarmRead(id) => {
            state.notifications.mark_read(&id);
            Vec::new()
        }
        Msg::FilterAlarmsCamera(id) => {
            state.notifications.filter_camera = id;
            Vec::new()
        }
        Msg::FilterAlarmsKind(kind) => {
            state.notifications.filter_kind = kind;
            Vec::new()
        }
        Msg::FetchAlarmPicture(dev_id, alarm_id, index) => {
            vec![Effect::FetchAlarmPicture(dev_id, alarm_id, index)]
        }
        Msg::FetchPrevPicture(dev_id, alarm_id) => {
            vec![Effect::FetchPrevPicture(dev_id, alarm_id)]
        }
        Msg::FetchNextPicture(dev_id, alarm_id) => {
            vec![Effect::FetchNextPicture(dev_id, alarm_id)]
        }
        Msg::AlarmPictureLoaded(dev_id, alarm_id, res, index) => {
            match res {
                Ok(img) => {
                    // Cache thumbnail for list/toast
                    // The picture cache itself is populated by the UI layer, which has
                    // access to the live `egui::Context` needed to allocate a texture.
                    state.notifications.viewing_picture =
                        Some((dev_id, alarm_id, Some(img), index));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "failed to load alarm picture");
                    state.notifications.viewing_picture = Some((dev_id, alarm_id, None, index));
                }
            }
            Vec::new()
        }
        Msg::CloseAlarmPicture => {
            state.notifications.viewing_picture = None;
            Vec::new()
        }
        Msg::RequestAlarmThumb(dev_id, alarm_id) => {
            let n = &mut state.notifications;
            let key = (dev_id, alarm_id);
            if n.thumbs.contains_key(&key) || !n.can_request_thumb() {
                return Vec::new();
            }
            n.thumbs.insert(key.clone(), ThumbState::Loading);
            vec![Effect::FetchAlarmThumb(key.0, key.1)]
        }
        Msg::AlarmThumbLoaded(dev_id, alarm_id, res) => {
            if let Some(slot) = state.notifications.thumbs.get_mut(&(dev_id, alarm_id))
                && matches!(slot, ThumbState::Loading)
            {
                *slot = match res {
                    Ok(px) => ThumbState::Ready(px),
                    Err(ThumbFailure::Locked) => ThumbState::Locked,
                    Err(ThumbFailure::Failed) => ThumbState::Failed,
                };
            }
            Vec::new()
        }
        Msg::AlarmThumbTaken(dev_id, alarm_id) => {
            let key = (dev_id, alarm_id);
            if matches!(
                state.notifications.thumbs.get(&key),
                Some(ThumbState::Ready(_))
            ) {
                state.notifications.thumbs.remove(&key);
            }
            Vec::new()
        }
        Msg::NotificationClick(dev_id, alarm_id) => {
            state.notifications.mark_read(&alarm_id);
            // If the device has picture and playback is not triggered, fetch picture
            // Click action from UI will handle opening playback if capable, or dispatching this
            let index = state
                .notifications
                .alarms
                .iter()
                .filter(|a| a.device_id == dev_id && a.has_picture)
                .position(|a| a.id == alarm_id);
            vec![Effect::FetchAlarmPicture(dev_id, alarm_id, index)]
        }
        Msg::ToastEventActivated(dev_id, alarm_id) => {
            // Only an alarm we filed for that camera opens; a stale or forged id focuses the camera.
            let known = state
                .notifications
                .alarms
                .iter()
                .any(|a| a.id == alarm_id && a.device_id == dev_id);
            if known {
                vec![Effect::ActivateWindow, Effect::OpenEvent(dev_id, alarm_id)]
            } else {
                vec![Effect::ActivateWindow, Effect::FocusCamera(dev_id)]
            }
        }
        Msg::ToastActivated(dev_id) => {
            vec![Effect::ActivateWindow, Effect::FocusCamera(dev_id)]
        }
        other => unrouted(other),
    }
}

/// Starts the recording around the alarm once both the day's segments and the alarm time are
/// known, so opening a notification plays right away. Does nothing when something already plays,
/// the list is not ready, or no recording is at (or within five minutes of) the alarm.
pub(super) fn autoplay_alarm(state: &mut AppState) -> Vec<Effect> {
    let Some(pb) = &state.playback else {
        return Vec::new();
    };
    if pb.status != PlaybackStatus::Ready || pb.playing.is_some() {
        return Vec::new();
    }
    let Some((from_unix, to_unix)) = pb
        .alarm_unix
        .and_then(|t| crate::ui::playback::event_target(&pb.segments, t))
    else {
        return Vec::new();
    };
    update(state, Msg::PlaybackPlay { from_unix, to_unix })
}

/// Whether the Do Not Disturb schedule covers the current local time.
fn dnd_active(cfg: &camdeck_config::model::NotificationConfig) -> bool {
    cfg.dnd.is_some_and(|dnd| {
        let now =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        dnd.is_active_at(now.hour(), now.minute())
    })
}

/// Files an alarm in the notification centre and decides on its toast.
///
/// An alarm stamped before start-up (`started_at`), or one in the same camera's open
/// history batch stamped in the future by less than [`CLOCK_SKEW_TOLERANCE`] (a camera
/// clock running ahead), is *old*: it never toasts on its own.
/// If it is newer than the last-seen marker and would have toasted, it is counted for the
/// start-up summary instead. `preview` is the local frame for alarms from detection.
/// Opens or closes the notification centre. Opening is a fresh chance for previews that failed
/// or were locked (the verification code may have been entered since).
fn set_notification_center(state: &mut AppState, open: bool) {
    let n = &mut state.notifications;
    n.open = open;
    if open {
        n.thumbs
            .retain(|_, t| !matches!(t, ThumbState::Locked | ThumbState::Failed));
    }
}

/// Schedules the summary wait once; later missed events only raise the count.
fn schedule_summary(n: &mut NotificationCenter) -> Vec<Effect> {
    if n.summary_scheduled {
        return Vec::new();
    }
    n.summary_scheduled = true;
    vec![Effect::StartupSummaryAfter(STARTUP_SUMMARY_DELAY)]
}

fn receive_alarm(
    state: &mut AppState,
    alarm: AlarmEvent,
    preview: Option<crate::notify_toast::Preview>,
    from_camera: bool,
) -> Vec<Effect> {
    let cam_name = state.display_name(&alarm.device_id);
    let alarm_view = AlarmView {
        id: alarm.id.clone(),
        device_id: alarm.device_id.clone(),
        camera_name: cam_name.clone(),
        kind: alarm.kind.clone(),
        at: alarm.at,
        has_picture: alarm.has_picture,
        read: false,
        detail: None,
    };
    if !state.notifications.push(alarm_view) {
        return Vec::new();
    }
    let now = std::time::Instant::now();
    let hold = super::scan::on_alarm(state, &alarm.device_id, &alarm.kind, from_camera, now);
    if hold.quiet {
        state.notifications.during_scan.insert(alarm.id);
        return hold.effects;
    }

    let cfg = &state.settings.notifications;
    let camera_on = cfg
        .cameras
        .get(alarm.device_id.as_str())
        .copied()
        .unwrap_or(true);
    let wanted = cfg.enabled && camera_on && cfg.kind_enabled(alarm.kind.filter_key());
    if !wanted {
        return Vec::new();
    }

    let now = std::time::SystemTime::now();
    let n = &mut state.notifications;
    let batch_open = |since: &std::time::SystemTime| {
        now.duration_since(*since)
            .map_or(true, |age| age < HISTORY_WINDOW)
    };
    let in_batch = if alarm.at < state.started_at {
        // Truly old by the camera clock: opens this camera's batch on first arrival.
        let since = *n
            .history_since
            .entry(alarm.device_id.clone())
            .or_insert(now);
        batch_open(&since)
    } else {
        // A camera clock running ahead stamps history after start-up. Inside the batch, an
        // event stamped later than it arrived (impossible for a correct clock) by a small
        // lead still counts as history; one stamped by now is live. No batch: live.
        let skewed = alarm.at > now && alarm.at < now + CLOCK_SKEW_TOLERANCE;
        skewed
            && n.history_since
                .get(&alarm.device_id)
                .is_some_and(batch_open)
    };
    let old = alarm.at < state.started_at || in_batch;
    if old {
        let missed = n.seen_before.is_some_and(|seen| alarm.at > seen);
        if !missed || !in_batch || cfg.at_startup != camdeck_config::model::StartupNotify::Summary {
            return Vec::new();
        }
        n.missed += 1;
        return schedule_summary(n);
    }
    if let Some(wake) = n.wake.as_mut()
        && wake.admit_late(&alarm.device_id, alarm.at, now)
    {
        // Late from the sleep: filed, and counted into one summary (ADR-0076). Every late
        // event that passed the dedupe counts, also one from before the sleep that Peeper
        // never received.
        if cfg.at_startup != camdeck_config::model::StartupNotify::Summary {
            return Vec::new();
        }
        n.missed_asleep += 1;
        return schedule_summary(n);
    }

    if dnd_active(cfg) {
        return Vec::new();
    }

    let kind_label = crate::i18n::event_kind_label(&alarm.kind).to_owned();
    let time_label = crate::i18n::format_relative_time(alarm.at);

    if let Some(preview) = preview {
        vec![Effect::ShowPreviewToast {
            device_id: alarm.device_id,
            alarm_id: alarm.id,
            preview,
            camera_name: cam_name,
            kind_label,
            time_label,
        }]
    } else if alarm.has_picture {
        // Fetch the picture for the toast image (separate from the picture viewer's own
        // fetch so showing a toast never opens the viewer).
        vec![Effect::FetchToastPicture {
            device_id: alarm.device_id,
            alarm_id: alarm.id,
            camera_name: cam_name,
            kind_label,
            time_label,
        }]
    } else {
        vec![Effect::ShowToast {
            camera_name: cam_name,
            kind_label,
            time_label,
            picture_path: None,
            device_id: alarm.device_id,
            alarm_id: Some(alarm.id),
        }]
    }
}
