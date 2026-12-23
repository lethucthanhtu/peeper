//! Playback: recorded days, segments, cloud clips and clip export.

use camdeck_core::ids::DeviceId;

use crate::clip::{ClipMsg, ClipOut};

use super::effect::Effect;
use super::msg::Msg;
use super::shell::{BannerKind, push_banner};
use super::{AppState, autoplay_alarm, unrouted, update};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackListError {
    Unsupported,
    Message(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Unsupported,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackState {
    pub device: DeviceId,
    /// Local calendar day (year, month 1..=12, day 1..=31).
    pub day: (i32, u8, u8),
    /// Start of `day` in UTC unix seconds.
    pub day_start_unix: i64,
    pub status: PlaybackStatus,
    /// Recorded segments as `(from_unix, to_unix)`, sorted.
    pub segments: Vec<(i64, i64)>,
    /// Currently playing range `(from_unix, to_unix)`.
    pub playing: Option<(i64, i64)>,
    /// Monotonic id to ignore stale list replies.
    pub request_id: u64,
    /// Cloud recordings of the day as `(from_unix, to_unix)`, sorted. Empty without a
    /// cloud plan.
    pub cloud_segments: Vec<(i64, i64)>,
    /// The alarm playback was opened from, for the default clip range.
    pub alarm_unix: Option<i64>,
    /// Position (unix seconds) where the user paused; the stream is closed while paused and
    /// `playing` keeps the range for resume.
    pub paused: Option<i64>,
    /// Clip range dragged on the timeline `(from_unix, to_unix)`, inside one recording.
    pub selection: Option<(i64, i64)>,
    /// Counts `playback.open`s, so the play clock starts over when the same range reopens.
    pub open_gen: u64,
}

/// Opens playback, loads days and segments, and plays them.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::OpenPlayback {
            device,
            day,
            day_start_unix,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            // Playback hides every live tile, so their audio stops.
            let mut fx = super::map::close(state);
            state.audio.on = None;
            state.playback_seq += 1;
            let request_id = state.playback_seq;
            state.playback = Some(PlaybackState {
                device: device.clone(),
                day,
                day_start_unix,
                status: PlaybackStatus::Loading,
                segments: Vec::new(),
                playing: None,
                request_id,
                cloud_segments: Vec::new(),
                alarm_unix: None,
                paused: None,
                selection: None,
                open_gen: 0,
            });
            fx.extend(cancel_clip(state));
            fx.extend([
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    device,
                    from_unix: day_start_unix,
                    to_unix: day_start_unix + 86_400,
                    request_id,
                },
            ]);
            fx.extend(day_events_request(state));
            fx
        }
        Msg::ClosePlayback => close_playback(state),
        Msg::PlaybackSelectDay {
            day,
            day_start_unix,
        } => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            state.playback_seq += 1;
            let request_id = state.playback_seq;
            pb.day = day;
            pb.day_start_unix = day_start_unix;
            pb.status = PlaybackStatus::Loading;
            pb.segments.clear();
            pb.cloud_segments.clear();
            pb.alarm_unix = None;
            pb.playing = None;
            pb.paused = None;
            pb.selection = None;
            pb.request_id = request_id;
            let device = pb.device.clone();
            let mut fx = cancel_clip(state);
            fx.extend([
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    device,
                    from_unix: day_start_unix,
                    to_unix: day_start_unix + 86_400,
                    request_id,
                },
            ]);
            fx.extend(day_events_request(state));
            fx
        }
        Msg::DayEventsLoaded {
            device,
            day_start_unix,
            day_end_unix,
            fetched_unix,
            events,
        } => {
            // A reply that lands after the camera was removed is dropped, not cached.
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state
                .day_events
                .loaded((device, day_start_unix), day_end_unix, fetched_unix, events);
            Vec::new()
        }
        Msg::WindowAway(away) => {
            // Every pass starts with this one; a hidden window follows it with `MapHidden`.
            state.map_hidden = false;
            if state.window_away == away {
                return Vec::new();
            }
            state.window_away = away;
            // Back from away: make the fetch Eco held back, once.
            if !away && state.day_events.take_deferred() {
                return day_events_request(state);
            }
            Vec::new()
        }
        Msg::PlaybackSegmentsLoaded { request_id, result } => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            if pb.request_id != request_id {
                return Vec::new();
            }
            match result {
                Ok(mut segs) => {
                    segs.sort_unstable();
                    pb.segments = segs;
                    pb.status = PlaybackStatus::Ready;
                    return autoplay_alarm(state);
                }
                Err(PlaybackListError::Unsupported) => {
                    pb.segments.clear();
                    pb.status = PlaybackStatus::Unsupported;
                }
                Err(PlaybackListError::Message(msg)) => {
                    pb.segments.clear();
                    pb.status = PlaybackStatus::Failed(msg);
                }
            }
            Vec::new()
        }
        Msg::PlaybackPlay { from_unix, to_unix } => {
            if from_unix >= to_unix {
                return Vec::new();
            }
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            pb.playing = Some((from_unix, to_unix));
            pb.paused = None;
            pb.open_gen += 1;
            let device = pb.device.clone();
            let mut fx = cancel_clip(state);
            fx.push(Effect::PlaybackOpen {
                device,
                from_unix,
                to_unix,
            });
            fx
        }
        Msg::PlaybackPause(at) => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            let Some((from, to)) = pb.playing else {
                return Vec::new();
            };
            if pb.paused.is_some() || state.clip.busy() {
                return Vec::new();
            }
            pb.paused = Some(at.clamp(from, to));
            vec![Effect::PlaybackStop]
        }
        Msg::PlaybackResume => {
            let Some(pb) = &state.playback else {
                return Vec::new();
            };
            match (pb.paused, pb.playing) {
                (Some(at), Some((_, to))) if at < to => update(
                    state,
                    Msg::PlaybackPlay {
                        from_unix: at,
                        to_unix: to,
                    },
                ),
                (Some(_), Some((from, to))) => update(
                    state,
                    Msg::PlaybackPlay {
                        from_unix: from,
                        to_unix: to,
                    },
                ),
                _ => Vec::new(),
            }
        }
        Msg::PlaybackSelect(sel) => {
            if let Some(pb) = state.playback.as_mut() {
                pb.selection = sel.filter(|(a, b)| a < b);
            }
            Vec::new()
        }
        Msg::PlaybackCloudLoaded {
            request_id,
            mut segments,
        } => {
            if let Some(pb) = state
                .playback
                .as_mut()
                .filter(|p| p.request_id == request_id)
            {
                segments.retain(|(a, b)| a < b);
                segments.sort_unstable();
                pb.cloud_segments = segments;
            }
            Vec::new()
        }
        Msg::PlaybackAlarm(t) => {
            if let Some(pb) = state.playback.as_mut() {
                pb.alarm_unix = Some(t);
            }
            // The segments may have arrived first.
            autoplay_alarm(state)
        }
        Msg::PlaybackSnapshot => {
            if state
                .playback
                .as_ref()
                .is_some_and(|p| p.playing.is_some() && p.paused.is_none())
            {
                vec![Effect::PlaybackSnapshot(state.snapshot_dir())]
            } else {
                Vec::new()
            }
        }
        Msg::OpenClipExport => {
            let Some(pb) = &state.playback else {
                return Vec::new();
            };
            let (from_unix, to_unix) = pb.selection.unwrap_or_else(|| {
                crate::clip::default_range(
                    pb.alarm_unix,
                    pb.playing.map(|p| p.0),
                    pb.segments.last().copied(),
                    pb.day_start_unix,
                )
            });
            let msg = ClipMsg::Open {
                device: pb.device.clone(),
                day_start_unix: pb.day_start_unix,
                from_unix,
                to_unix,
                dir: state.clip_dir(),
            };
            let out = state.clip.update(msg);
            clip_effects(state, out)
        }
        Msg::Clip(m) => {
            if let ClipMsg::Open { device, .. } = &m
                && state.camera(device).is_none()
            {
                return Vec::new();
            }
            // The export plays the range on the playback tile, so playback must be open on
            // the dialog's device.
            if matches!(m, ClipMsg::Confirm)
                && state.playback.as_ref().map(|p| &p.device)
                    != state.clip.dialog.as_ref().map(|d| &d.device)
            {
                state.clip.dialog = None;
                return Vec::new();
            }
            let out = state.clip.update(m);
            clip_effects(state, out)
        }
        Msg::PlaybackRetry => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            if matches!(pb.status, PlaybackStatus::Failed(_)) {
                state.playback_seq += 1;
                let request_id = state.playback_seq;
                pb.request_id = request_id;
                pb.status = PlaybackStatus::Loading;
                vec![Effect::PlaybackList {
                    device: pb.device.clone(),
                    from_unix: pb.day_start_unix,
                    to_unix: pb.day_start_unix + 86_400,
                    request_id,
                }]
            } else if pb.playing.is_some() {
                vec![Effect::PlaybackRetry]
            } else {
                Vec::new()
            }
        }
        Msg::OpenPlaybackAt(dev_id, alarm_id, alarm_unix) => {
            state.notifications.open = false;
            vec![Effect::OpenPlaybackAt(dev_id, alarm_id, alarm_unix)]
        }
        other => unrouted(other),
    }
}

fn clip_effects(state: &mut AppState, out: Vec<ClipOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            ClipOut::Start {
                seq,
                device,
                from_unix,
                to_unix,
                dir,
            } => {
                let camera = state.display_name(&device);
                if let Some(pb) = state.playback.as_mut().filter(|p| p.device == device) {
                    pb.playing = Some((from_unix, to_unix));
                    pb.paused = None;
                }
                fx.push(Effect::ClipStart {
                    seq,
                    device,
                    camera,
                    from_unix,
                    to_unix,
                    dir,
                });
            }
            ClipOut::Cancel(seq) => fx.push(Effect::ClipCancel(seq)),
            ClipOut::RememberDir(dir) => {
                if state.settings.clip_dir.as_ref() != Some(&dir) {
                    state.settings.clip_dir = Some(dir);
                    fx.push(Effect::SaveConfig);
                }
            }
            ClipOut::Saved(_) => {}
            ClipOut::OpenFolder(dir) => fx.push(Effect::OpenFolder(dir)),
            ClipOut::Failed(f) => {
                push_banner(
                    state,
                    BannerKind::Error,
                    crate::i18n::clip_failed(f).to_owned(),
                );
            }
        }
    }
    fx
}

/// Cancels a running clip export and closes its dialog; playback is about to change.
pub(super) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Asks for the shown day's alarm list when it is not cached and fresh. Eco with the window
/// away parks the ask until the window is back; there is never more than one fetch per ask.
pub(super) fn day_events_request(state: &mut AppState) -> Vec<Effect> {
    let Some(pb) = &state.playback else {
        return Vec::new();
    };
    let key = (pb.device.clone(), pb.day_start_unix);
    let gated = state.settings.eco && state.window_away;
    if state.day_events.request(&key, unix_now(), gated) {
        vec![Effect::DayEventsFetch {
            device: key.0,
            day_start_unix: key.1,
        }]
    } else {
        Vec::new()
    }
}

/// Closes the open playback, if any: drops a parked day-events fetch (no panel is left to
/// fill), cancels a running clip export and stops the stream. Every way out of playback uses it.
pub(super) fn close_playback(state: &mut AppState) -> Vec<Effect> {
    if state.playback.take().is_none() {
        return Vec::new();
    }
    state.day_events.forget_deferred();
    let mut fx = cancel_clip(state);
    fx.push(Effect::PlaybackStop);
    fx
}

fn cancel_clip(state: &mut AppState) -> Vec<Effect> {
    state.clip.dialog = None;
    state
        .clip
        .update(ClipMsg::Cancel)
        .into_iter()
        .filter_map(|o| match o {
            ClipOut::Cancel(seq) => Some(Effect::ClipCancel(seq)),
            _ => None,
        })
        .collect()
}
