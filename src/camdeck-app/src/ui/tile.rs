//! UI: tile.
//!
//! One tile: the latest frame (or a quiet placeholder while there is none), the name bar
//! (status dot, name, LAN/Cloud badge), a state card with what went wrong and what to do,
//! the F3 debug overlay, the PTZ note, and the session-password field.

use eframe::egui::{self, Color32, Rect, Stroke};

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{DeviceId, ProviderId};
use camdeck_core::secret::SecretString;
use camdeck_media::path::{CpuReason, DecodePath, DecoderInfo, TileView};
use camdeck_media::session::{Hint, Reason, StateKind};

use super::icons::{self, Icon};
use super::theme::{self, Palette, color, radius, size, space, text};
use super::tile_caption::{NAME_HALO, caption_fade, scrim_color};
use super::{tile_help, tile_ptz, tile_res, tile_wait};
use crate::i18n::{self, Key};
use crate::links::ProjectLink;
use crate::state::Msg;

/// Shown when the camera's capability probe could not tell whether it has PTZ (Vietnamese default).
pub const PTZ_PROBE_FAILED: &str = "Không dò được PTZ";

/// What the grid knows about one tile this frame.
pub struct TileInput<'a> {
    pub id: &'a DeviceId,
    pub name: &'a str,
    pub view: Option<&'a TileView>,
    /// Texture and the size of the last uploaded frame.
    pub texture: Option<(egui::TextureId, (u32, u32))>,
    /// The part of the source the texture shows: full-frame unless the decoder crops the
    /// zoomed view (ADR-0053).
    pub crop: camdeck_core::frame::CropRect,
    pub caps: Option<&'a Capabilities>,
    pub debug: bool,
    /// The last capability probe failed before it could detect PTZ.
    pub ptz_probe_failed: bool,
    /// The PTZ controls drive the matching cloud device, not the camera's own ONVIF PTZ:
    /// the display name of that device's bridge.
    pub ptz_cloud: Option<String>,
    /// Where the video comes from, for the badge.
    pub source: Source,
    /// The tile is the selected one (toolbar actions and keyboard PTZ go to it).
    pub selected: bool,
    /// How long this tile has been recording, if it is.
    pub recording: Option<std::time::Duration>,
    /// The push-to-talk phase, while this tile talks.
    pub talking: Option<crate::talk::TalkPhase>,
    /// The camera's privacy mode is on: a calm card instead of a stream error.
    pub privacy_on: bool,
    /// The camera was asked to restart and has not come back yet.
    pub restarting: bool,
    /// The camera's siren sounds: a pill that stops it.
    pub siren_on: bool,
    /// What this tile's speaker is doing, for the always-visible status badge.
    pub speaker: Speaker,
    /// App-side digital zoom and pan crop.
    pub zoom: super::zoom::TileZoom,
    /// Draw the picture with the sharpening pass instead of the bilinear mesh (ADR-0053).
    pub sharp: bool,
    /// The "Sharp" chip under the zoom pill, when it shows: its column stays free of badges.
    pub sharp_chip: Option<super::sharp_chip::SharpChip>,
    /// The detection area to draw over the picture, while its overlay is on.
    pub detection_area: Option<&'a camdeck_core::area::DetectionArea>,
    /// A detection alarm shows on this camera right now: the state chip says so.
    pub alarm: bool,
    /// The tile has the keyboard focus: it gets a ring that does not depend on colour alone
    /// (white inside the accent ring).
    pub focused: bool,
    /// 0..1, how far the hover actions have faded in. The header chips fade out by the same
    /// amount so the two never draw over each other.
    pub reveal: f32,
    /// Draw the name bar (dot, name and chips). Off in the fullscreen view, whose top bar says
    /// the same (ADR-0041).
    pub header: bool,
    /// Replaces "Camera offline": the cloud account to sign in to ([`super::bridges::tile_hint`]).
    pub sign_in: Option<&'a str>,
}

/// Where a camera's video comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Lan,
    Cloud,
}

impl Source {
    /// `lan` is the LAN provider; every bridge provider is a cloud account.
    pub fn of(provider: &ProviderId) -> Source {
        if provider.bridge_id().is_some() {
            Source::Cloud
        } else {
            Source::Lan
        }
    }

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            Source::Lan => Key::SourceLan,
            Source::Cloud => Key::SourceCloud,
        })
    }
}

/// The colour family of a status: the dot, the card icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Online,
    Busy,
    Info,
    Danger,
    Offline,
}

impl Tone {
    pub fn color(self) -> Color32 {
        self.color_for(theme::dark())
    }

    pub fn color_for(self, p: &Palette) -> Color32 {
        match self {
            Tone::Online => p.online,
            Tone::Busy => p.warning,
            Tone::Info => p.info,
            Tone::Danger => p.danger,
            Tone::Offline => p.offline,
        }
    }
}

/// The freshest view of a camera: the live session's own view, else the last one the app
/// state holds. The grid, the fullscreen bars and the camera list all read it, so they always
/// show the same state.
pub fn view_now(
    state: &crate::state::AppState,
    tiles: &dyn super::TileSource,
    id: &DeviceId,
) -> Option<TileView> {
    tiles.view(id).or_else(|| state.tiles.get(id).cloned())
}

/// The status dot of a tile or a sidebar row.
pub fn status_tone(view: Option<&TileView>) -> Tone {
    let Some(v) = view else {
        return Tone::Offline;
    };
    match v.state {
        StateKind::Live | StateKind::Refreshing => Tone::Online,
        StateKind::Opening | StateKind::Reconnecting | StateKind::DeviceLost => Tone::Busy,
        StateKind::AuthFailed
        | StateKind::SecretStoreUnavailable
        | StateKind::ProviderUnavailable => Tone::Danger,
        StateKind::Paused | StateKind::Closed | StateKind::DeviceOffline => Tone::Offline,
    }
}

/// What a camera is doing, in the words and icon of the Hearth design: never colour alone,
/// every state has a dot, an icon and a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    Live,
    Connecting,
    Waking,
    Failed,
    Alarm,
    Offline,
    Paused,
}

impl TileState {
    pub const ALL: [TileState; 7] = [
        TileState::Live,
        TileState::Connecting,
        TileState::Waking,
        TileState::Failed,
        TileState::Alarm,
        TileState::Offline,
        TileState::Paused,
    ];

    /// `alarm`: a detection alarm is showing on the camera right now.
    pub fn of(view: Option<&TileView>, alarm: bool) -> TileState {
        if alarm {
            return TileState::Alarm;
        }
        let Some(v) = view else {
            return TileState::Offline;
        };
        if matches!(
            v.hint,
            Some(
                Hint::EncryptionKey
                    | Hint::ImageEncryption
                    | Hint::EnterPassword
                    | Hint::SecretStoreUnavailable
                    | Hint::ProviderUnavailable
                    | Hint::FfmpegMissing
            )
        ) {
            return TileState::Failed;
        }
        match v.state {
            StateKind::Live | StateKind::Refreshing => TileState::Live,
            StateKind::Opening | StateKind::Reconnecting | StateKind::DeviceLost => {
                if matches!(v.hint, Some(Hint::Waking)) {
                    TileState::Waking
                } else {
                    TileState::Connecting
                }
            }
            StateKind::AuthFailed
            | StateKind::SecretStoreUnavailable
            | StateKind::ProviderUnavailable => TileState::Failed,
            StateKind::Paused => TileState::Paused,
            StateKind::Closed | StateKind::DeviceOffline => TileState::Offline,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TileState::Live => i18n::t(Key::StateLive),
            TileState::Connecting => i18n::t(Key::TileStateOpening),
            TileState::Waking => i18n::t(Key::StateWaking),
            TileState::Failed => i18n::t(Key::StateFailed),
            TileState::Alarm => i18n::t(Key::StateAlarm),
            TileState::Offline => i18n::t(Key::TileStateClosed),
            TileState::Paused => i18n::t(Key::TileStatePaused),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            TileState::Live => Icon::Video,
            TileState::Connecting => Icon::Refresh,
            TileState::Waking => Icon::Moon,
            TileState::Failed => Icon::Warning,
            TileState::Alarm => Icon::Siren,
            TileState::Offline => Icon::CloudOff,
            TileState::Paused => Icon::Minus,
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            TileState::Live => Tone::Online,
            TileState::Connecting | TileState::Waking => Tone::Busy,
            TileState::Failed | TileState::Alarm => Tone::Danger,
            TileState::Offline | TileState::Paused => Tone::Offline,
        }
    }
}

/// A button on the state card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileAction {
    Retry,
    /// Skip the wait of a pending automatic retry (ADR-0035).
    RetryNow,
    EnterVerificationCode,
    OpenBridges,
    AddCamera,
}

impl TileAction {
    pub fn label(self) -> &'static str {
        match self {
            TileAction::Retry => i18n::retry(),
            TileAction::RetryNow => i18n::retry_now(),
            TileAction::EnterVerificationCode => i18n::enter_verification_code(),
            TileAction::OpenBridges => i18n::open_bridges(),
            TileAction::AddCamera => i18n::add_lan_camera(),
        }
    }

    pub fn msg(self, id: &DeviceId) -> Msg {
        match self {
            TileAction::Retry | TileAction::RetryNow => Msg::Retry(id.clone()),
            TileAction::EnterVerificationCode => Msg::OpenVerifyCode(id.clone()),
            TileAction::OpenBridges => Msg::OpenBridges,
            TileAction::AddCamera => Msg::OpenAddCamera,
        }
    }
}

/// The card over a tile that is not playing: what happened, what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileOverlay {
    pub tone: Tone,
    pub icon: Icon,
    /// From [`i18n::tile_text`], so hint wording stays in one place.
    pub title: &'static str,
    pub detail: Option<&'static str>,
    /// The reconnect attempt, shown under the detail as "Lần thử {n}". The slot is reserved: the
    /// bridge does not report its attempt count yet, so every card has `None` (ADR-0041).
    pub attempts: Option<u32>,
    /// The card spins instead of showing an icon.
    pub busy: bool,
    /// The camera is waking up: a moon and a progress bar instead of the spinner (ADR-0041).
    pub waking: bool,
    /// Ask for a session password.
    pub password: bool,
    /// Primary first.
    pub actions: Vec<TileAction>,
    /// A help page for a problem the user fixes outside Peeper: the card shows a "How to fix"
    /// button for it (UX-30).
    pub help: Option<ProjectLink>,
}

/// The card of a camera in privacy mode: nothing is wrong, nothing to do.
pub fn privacy_overlay() -> TileOverlay {
    TileOverlay {
        tone: Tone::Info,
        icon: Icon::EyeOff,
        title: i18n::privacy_on(),
        detail: None,
        attempts: None,
        busy: false,
        waking: false,
        password: false,
        actions: Vec::new(),
        help: None,
    }
}

/// The card of a camera that is restarting: wait, it reconnects by itself.
pub fn restarting_overlay() -> TileOverlay {
    TileOverlay {
        tone: Tone::Info,
        icon: Icon::EyeOff,
        title: i18n::t(i18n::Key::TileRestarting),
        detail: None,
        attempts: None,
        busy: true,
        waking: false,
        password: false,
        actions: Vec::new(),
        help: None,
    }
}

/// The card over the tile, if any: restarting, privacy, then the stream state.
pub fn overlay_of(input: &TileInput<'_>) -> Option<TileOverlay> {
    if input.restarting {
        return Some(restarting_overlay());
    }
    if input.privacy_on {
        return Some(privacy_overlay());
    }
    input.view.and_then(overlay_for)
}

/// The message of the siren pill: stop the siren.
pub fn siren_stop(id: &DeviceId) -> Msg {
    Msg::Quick(crate::quick::QuickMsg::Set(
        id.clone(),
        camdeck_core::caps::QuickControl::Siren,
        false,
    ))
}

/// The state card of a tile, or `None` while the video plays with nothing to say.
pub fn overlay_for(view: &TileView) -> Option<TileOverlay> {
    let title = i18n::tile_text(view);
    if title.is_empty() {
        return None;
    }
    let retry = needs_retry(view.state);
    let mut o = TileOverlay {
        tone: status_tone(Some(view)),
        icon: Icon::Warning,
        title,
        detail: None,
        attempts: None,
        busy: false,
        waking: false,
        password: needs_password(view),
        actions: Vec::new(),
        help: tile_help::link_for(view.hint),
    };
    match view.hint {
        Some(Hint::EncryptionKey) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Lock;
            o.detail = Some(i18n::encryption_key_detail());
            o.actions
                .extend([TileAction::EnterVerificationCode, TileAction::Retry]);
        }
        Some(Hint::ImageEncryption) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Lock;
            o.detail = Some(i18n::image_encryption_detail());
            o.actions.push(TileAction::Retry);
        }
        Some(Hint::EnterPassword) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Lock;
            o.detail = Some(i18n::auth_failed_detail());
            o.actions.push(TileAction::Retry);
        }
        Some(Hint::SecretStoreUnavailable) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Lock;
            o.detail = Some(i18n::secret_store_detail());
            o.actions.push(TileAction::Retry);
        }
        Some(Hint::ProviderUnavailable) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Link;
            o.detail = Some(i18n::provider_detail());
            o.actions
                .extend([TileAction::OpenBridges, TileAction::Retry]);
        }
        Some(Hint::LiveNotSupported) => {
            o.tone = Tone::Info;
            o.icon = Icon::CloudOff;
            o.detail = Some(i18n::live_not_supported_detail());
            o.actions.push(TileAction::AddCamera);
        }
        Some(Hint::FfmpegMissing) => {
            o.tone = Tone::Danger;
            o.icon = Icon::Warning;
            o.detail = Some(i18n::ffmpeg_missing_detail());
        }
        // The provider lists the camera offline: nothing is retrying; the list or Retry restarts it.
        Some(Hint::DeviceOffline) => {
            o.tone = Tone::Offline;
            o.icon = Icon::CloudOff;
            o.detail = Some(i18n::t(i18n::Key::TileDeviceOfflineDetail));
            o.actions.push(TileAction::Retry);
        }
        // Gave up fast retries: say so, offer Retry; a slow retry runs meanwhile.
        Some(Hint::Unreachable(r)) if view.state == StateKind::Reconnecting => {
            o.tone = Tone::Offline;
            o.icon = reason_icon(r);
            o.detail = Some(i18n::reason(r));
            o.actions.push(TileAction::Retry);
        }
        // The camera is waking up: connecting, no failure, no Retry (ADR-0028).
        Some(Hint::Waking)
            if matches!(view.state, StateKind::Opening | StateKind::Reconnecting) =>
        {
            o.icon = Icon::Moon;
            o.detail = Some(i18n::t(i18n::Key::TileWakingDetail));
            o.busy = true;
            o.waking = true;
        }
        // Still trying: the title is why the last attempt failed.
        Some(Hint::Retrying(r) | Hint::Unreachable(r))
            if matches!(view.state, StateKind::Opening | StateKind::Reconnecting) =>
        {
            o.icon = reason_icon(r);
            o.detail = Some(i18n::t(i18n::Key::TileStateReconnecting));
            o.busy = true;
        }
        Some(Hint::Retrying(_) | Hint::Unreachable(_) | Hint::Waking) | None => match view.state {
            StateKind::DeviceOffline => {
                o.icon = Icon::CloudOff;
                o.detail = Some(i18n::t(i18n::Key::TileDeviceOfflineDetail));
                o.actions.push(TileAction::Retry);
            }
            StateKind::Opening | StateKind::Reconnecting | StateKind::DeviceLost => {
                o.busy = true;
            }
            StateKind::AuthFailed => {
                o.icon = Icon::Lock;
                o.detail = Some(i18n::auth_failed_detail());
            }
            StateKind::SecretStoreUnavailable => {
                o.icon = Icon::Lock;
                o.detail = Some(i18n::secret_store_detail());
            }
            StateKind::ProviderUnavailable => {
                o.icon = Icon::Link;
                o.detail = Some(i18n::provider_detail());
                o.actions.push(TileAction::OpenBridges);
            }
            StateKind::Closed => {
                o.icon = Icon::CloudOff;
                o.detail = Some(i18n::offline_detail());
                o.actions.push(TileAction::Retry);
            }
            StateKind::Paused => {
                o.icon = Icon::Video;
            }
            StateKind::Live | StateKind::Refreshing => {}
        },
    }
    if retry && !o.actions.contains(&TileAction::Retry) {
        o.actions.push(TileAction::Retry);
    }
    if auto_retry_pending(view) {
        o.actions.retain(|a| *a != TileAction::Retry);
        o.actions.insert(0, TileAction::RetryNow);
    }
    Some(o)
}

/// The tile waits for an automatic retry the user can skip. A waking camera is left alone
/// (ADR-0028), and states that need the user never schedule one (ADR-0035).
fn auto_retry_pending(view: &TileView) -> bool {
    view.state == StateKind::Reconnecting && view.retry.is_some() && view.hint != Some(Hint::Waking)
}

/// What the failed-tile card says about the next automatic retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryCountdown {
    /// Whole seconds until the next attempt, rounded up and at least 1.
    pub secs: u64,
    /// Failed attempts so far, starting at 1.
    pub attempt: u32,
}

/// The countdown of the next automatic retry, or `None` when none is pending.
pub fn retry_countdown(view: &TileView, now: std::time::Instant) -> Option<RetryCountdown> {
    if !auto_retry_pending(view) {
        return None;
    }
    let retry = view.retry?;
    let left = retry.at.saturating_duration_since(now);
    let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    Some(RetryCountdown {
        secs: secs.max(1),
        attempt: retry.attempt,
    })
}

fn reason_icon(r: Reason) -> Icon {
    match r {
        Reason::Offline | Reason::Cloud => Icon::CloudOff,
        Reason::Stream | Reason::Kicked => Icon::Warning,
    }
}

pub fn needs_retry(state: StateKind) -> bool {
    matches!(
        state,
        StateKind::AuthFailed | StateKind::SecretStoreUnavailable | StateKind::ProviderUnavailable
    )
}

pub fn needs_password(view: &TileView) -> bool {
    view.state == StateKind::SecretStoreUnavailable
        || view.hint == Some(Hint::SecretStoreUnavailable)
}

/// Moves the typed password into a message. The buffer is left empty either way, so the
/// value never stays in the UI and never reaches `AppState`.
pub fn submit_password(id: &DeviceId, buf: &mut String) -> Option<Msg> {
    let typed = std::mem::take(buf);
    (!typed.is_empty()).then(|| Msg::EphemeralSecret(id.clone(), SecretString::from(typed)))
}

/// The decoder part of the F3 overlay: `HW <adapter>` or `CPU (<short reason>)`. Without the
/// live decoder (a tile that has not decoded yet) it falls back to the bare path.
fn decoder_text(view: Option<&TileView>) -> String {
    match view.and_then(|v| v.decoder.as_ref()) {
        // The name can be empty (a pipeline that never learned it): plain "HW", no trailing space.
        Some(DecoderInfo::Gpu { adapter, .. }) if adapter.is_empty() => "HW".to_owned(),
        Some(DecoderInfo::Gpu { adapter, .. }) => format!("HW {adapter}"),
        Some(DecoderInfo::Cpu(reason)) => format!("CPU ({})", short_reason(reason)),
        None => match view.and_then(|v| v.path) {
            Some(DecodePath::Hw) => "HW".to_owned(),
            Some(DecodePath::Cpu) => "CPU".to_owned(),
            None => "-".to_owned(),
        },
    }
}

/// A few words for the overlay (English like the rest of it); Settings has the full sentence.
fn short_reason(reason: &CpuReason) -> &'static str {
    match reason {
        CpuReason::ModeCpu => "set to CPU",
        CpuReason::EnvOverride => "CAMDECK_DECODE",
        CpuReason::NoHardwareGpu => "no GPU",
        CpuReason::SoftwareAdapter => "software GPU",
        CpuReason::Unsupported { .. } => "unsupported",
        CpuReason::OpenFailed(_) => "open failed",
        CpuReason::NoFirstFrame => "no frame",
        CpuReason::DeviceLost => "device lost",
    }
}

/// The F3 overlay text: the decoder (see [`decoder_text`]), codec of the playing stream, stream
/// and frame size.
pub fn debug_text(
    view: Option<&TileView>,
    caps: Option<&Capabilities>,
    size: Option<(u32, u32)>,
) -> String {
    let path = decoder_text(view);
    let codec = view
        .and_then(|v| {
            let live = caps?.live.as_ref()?;
            live.streams.iter().find(|s| s.id == v.stream)?.codec
        })
        .map_or_else(|| "-".to_owned(), |c| format!("{c:?}"));
    let stream = view.map_or_else(|| "-".to_owned(), |v| format!("{:?}", v.stream));
    let size = size.map_or_else(|| "-".to_owned(), |(w, h)| format!("{w}x{h}"));
    format!("{path} {codec} {stream} {size}")
}

/// How far the hover action bar keeps from the tile's top and right edges.
pub const ACTIONS_INSET: f32 = space::SM;
/// The corner radius of the hover action bar's backing pill.
pub const ACTIONS_RADIUS: u8 = radius::CONTROL;

/// Where a tile's hover action bar of size `wh` goes: in the top right corner of `tile`,
/// `ACTIONS_INSET` in from both edges. With that inset the pill's own corners (radius
/// `ACTIONS_RADIUS`) stay inside the tile's rounded corner, so it never pokes out; centring it
/// on the 30 px caption put its 32 px height 1 px above the tile.
pub fn actions_rect(tile: Rect, wh: egui::Vec2) -> Rect {
    Rect::from_min_size(
        egui::pos2(
            tile.right() - ACTIONS_INSET - wh.x,
            tile.top() + ACTIONS_INSET,
        ),
        wh,
    )
}

/// The tile outline and how far inside the tile edge it sits: a 3 px accent ring when selected,
/// a hairline when hovered. The ring sits on the page, so it follows the current theme. While
/// a detection alarm draws its 3 px border on the edge, the selection moves 3 px in and thins
/// to 2 px, so both stay visible (the mockup's `.s-alarm.sel`).
pub fn outline(selected: bool, hovered: bool, alarm: bool) -> Option<(Stroke, f32)> {
    let p = theme::palette();
    if selected && alarm {
        Some((Stroke::new(2.0, p.accent), 3.0))
    } else if selected {
        Some((Stroke::new(3.0, p.accent), 0.0))
    } else if hovered && !alarm {
        Some((Stroke::new(1.0, p.border_strong), 0.0))
    } else {
        None
    }
}

/// The keyboard focus rings of a video tile, outer first: a 2 px accent ring on the edge and a
/// 2 px white ring inside it (blueprint 2.3), so focus reads on any picture in both themes. A
/// selected tile already has its 3 px accent ring on the edge; the white ring then sits inside it.
pub fn focus_rings(selected: bool) -> Vec<(Stroke, f32)> {
    let p = theme::palette();
    let white = Stroke::new(2.0, color::TEXT);
    if selected {
        vec![(white, 3.0)]
    } else {
        vec![(Stroke::new(2.0, p.accent), 0.0), (white, 2.0)]
    }
}

/// Outline of the visible part of `picture` inside `tile`, whose corners are rounded by `r`:
/// the tile's rounded outline cut to the picture rect. Both are convex, so the result is a
/// convex polygon. A picture letterboxed by less than `r` follows the arc too, instead of
/// showing a square corner past it.
pub fn picture_outline(tile: Rect, picture: Rect, r: f32) -> Vec<egui::Pos2> {
    let mut poly = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut poly,
        egui::epaint::RoundedRect::new(tile, egui::epaint::CornerRadiusF32::same(r)),
    );
    // Sutherland-Hodgman against the four picture edges. `inside(p)` > 0 keeps `p`.
    let edges: [&dyn Fn(egui::Pos2) -> f32; 4] = [
        &|p| p.x - picture.min.x,
        &|p| picture.max.x - p.x,
        &|p| p.y - picture.min.y,
        &|p| picture.max.y - p.y,
    ];
    for inside in edges {
        let src = std::mem::take(&mut poly);
        for (i, &cur) in src.iter().enumerate() {
            let prev = src[(i + src.len() - 1) % src.len()];
            let (dc, dp) = (inside(cur), inside(prev));
            if (dc >= 0.0) != (dp >= 0.0) {
                poly.push(prev + (cur - prev) * (dp / (dp - dc)));
            }
            if dc >= 0.0 {
                poly.push(cur);
            }
        }
    }
    poly
}

/// Paints `tex` (showing `uv` of the frame) over `picture`, clipped to `tile` rounded by `r`.
/// With `sharp` (the texture size in texels) the same mesh goes through the sharpening pass.
fn paint_picture(
    painter: &egui::Painter,
    tile: Rect,
    picture: Rect,
    r: f32,
    tex: egui::TextureId,
    uv: Rect,
    sharp: Option<(u32, u32)>,
) {
    let outline = picture_outline(tile, picture, r);
    if outline.len() < 3 || picture.width() <= 0.0 || picture.height() <= 0.0 {
        return;
    }
    let mut path = egui::epaint::tessellator::Path::default();
    path.add_line_loop(&outline);
    let mut mesh = egui::Mesh::with_texture(tex);
    let feathering = 1.0 / painter.pixels_per_point();
    path.fill_with_uv(
        feathering,
        color::IMAGE_TINT,
        tex,
        |p| {
            let t = (p - picture.min) / picture.size();
            uv.min + t * uv.size()
        },
        &mut mesh,
    );
    match sharp {
        Some(size) => painter.add(crate::gl_sharp::callback(mesh, size)),
        None => painter.add(egui::Shape::mesh(mesh)),
    };
}

/// What the header says about a tile, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Rec,
    Resolution,
    Source(Source),
    State(TileState),
}

/// One header chip: its kind, its text and the tip that carries the word when the chip is
/// too narrow for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub kind: ChipKind,
    pub text: String,
    pub tip: String,
}

/// The chips of a tile, in display order: recording, resolution (when a picture shows), the
/// source and, at the right edge, the state unless it is Live (then the header shows a dot).
pub fn header_chips(input: &TileInput<'_>) -> Vec<Chip> {
    let mut out = Vec::new();
    if let Some(elapsed) = input.recording {
        let text = i18n::rec_badge(elapsed);
        out.push(Chip {
            kind: ChipKind::Rec,
            tip: text.clone(),
            text,
        });
    }
    // The stream's own height, not the size the picture is drawn at (UX-28).
    let stream = input
        .view
        .and_then(|v| tile_res::stream_label(input.caps, &v.stream));
    if let Some(res) = stream {
        out.push(Chip {
            kind: ChipKind::Resolution,
            tip: res.clone(),
            text: res,
        });
    }
    out.push(Chip {
        kind: ChipKind::Source(input.source),
        text: input.source.label().to_owned(),
        tip: input.source.label().to_owned(),
    });
    let state = TileState::of(input.view, input.alarm);
    if shows_state_chip(state) {
        out.push(Chip {
            kind: ChipKind::State(state),
            text: state.label().to_owned(),
            tip: state.label().to_owned(),
        });
    }
    out
}

/// How much a chip matters when the header is narrow: lower is kept longer.
fn chip_priority(kind: ChipKind) -> u8 {
    match kind {
        ChipKind::State(_) => 0,
        ChipKind::Rec => 1,
        ChipKind::Source(_) => 2,
        ChipKind::Resolution => 3,
    }
}

/// The key of the "an action button has the focus or its menu is open" flag of a tile.
fn pinned_id(id: &DeviceId) -> egui::Id {
    egui::Id::unique(("camdeck.tile.pinned", id))
}

/// Whether the tile's hover actions must stay: the focus is on one of them, or its menu is open.
/// Set by the actions' own draw one frame earlier.
pub fn actions_pinned(ctx: &egui::Context, id: &DeviceId) -> bool {
    ctx.data(|d| d.get_temp::<bool>(pinned_id(id)))
        .unwrap_or(false)
}

/// Sets [`actions_pinned`] for the next frame.
pub fn set_actions_pinned(ctx: &egui::Context, id: &DeviceId, pinned: bool) {
    ctx.data_mut(|d| d.insert_temp(pinned_id(id), pinned));
}

/// The key of the rect of a tile's pinned speaker button.
fn volume_rect_id(id: &DeviceId) -> egui::Id {
    egui::Id::unique(("camdeck.tile.volume_rect", id))
}

/// Records where the tile's pinned speaker is drawn this frame (`None`: not shown), so a scroll
/// over it (its volume) does not also zoom the video. The rest of the bar ignores the wheel, so
/// a scroll there still zooms.
pub fn set_volume_rect(ctx: &egui::Context, id: &DeviceId, rect: Option<Rect>) {
    ctx.data_mut(|d| {
        if let Some(r) = rect {
            d.insert_temp(volume_rect_id(id), r);
        } else {
            d.remove::<Rect>(volume_rect_id(id));
        }
    });
}

/// Whether `pos` is on the tile's pinned speaker as last drawn.
pub fn over_volume(ctx: &egui::Context, id: &DeviceId, pos: Option<egui::Pos2>) -> bool {
    let Some(pos) = pos else { return false };
    ctx.data(|d| d.get_temp::<Rect>(volume_rect_id(id)))
        .is_some_and(|r| r.contains(pos))
}

/// Seconds before the bar reads a pinned quick control again whose state is still unknown (the
/// last read failed or has not answered).
pub const PIN_READ_RETRY: f64 = 30.0;

/// Whether the bar should read the pinned quick controls of `id` now, because their state is
/// unknown: the first time, again after [`PIN_READ_RETRY`] seconds, and right away once the
/// camera's quick state was forgotten (`epoch` is [`crate::quick::QuickState::epoch`]).
pub fn read_due(ctx: &egui::Context, id: &DeviceId, epoch: u64) -> bool {
    let key = egui::Id::unique(("camdeck.tile.pin_read", id));
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let due = match d.get_temp::<(u64, f64)>(key) {
            Some((e, at)) => e != epoch || now - at >= PIN_READ_RETRY,
            None => true,
        };
        if due {
            d.insert_temp(key, (epoch, now));
        }
        due
    })
}

const CHIP_H: f32 = 20.0;
const CHIP_PAD: f32 = 7.0;
const CHIP_GAP: f32 = 6.0;
const CHIP_ICON: f32 = 12.0;
const CHIP_DOT: f32 = 6.0;
/// The dark ring around the live dot in the caption, so the dot reads on a bright picture.
const CHIP_DOT_RING: f32 = 1.5;
/// The narrowest the name may get before chips are dropped.
const NAME_MIN_W: f32 = 56.0;

/// The colours and marks of a chip: dot, icon, text, background.
fn chip_look(kind: ChipKind) -> (Option<Color32>, Option<Icon>, Color32, Color32) {
    let d = theme::dark();
    match kind {
        ChipKind::Rec => (Some(d.danger), None, d.text, d.scrim_soft),
        ChipKind::Resolution => (None, None, d.text, d.scrim_soft),
        ChipKind::Source(_) => (None, None, d.text, d.scrim_soft),
        ChipKind::State(TileState::Alarm) => (
            Some(d.on_danger),
            Some(TileState::Alarm.icon()),
            d.on_danger,
            d.danger_fill,
        ),
        ChipKind::State(s) => (Some(s.tone().color()), Some(s.icon()), d.text, d.scrim_soft),
    }
}

/// A chip painted at its place, and the width it took. `word`: false draws the dot and icon only.
fn paint_chip(
    painter: &egui::Painter,
    right: f32,
    mid: f32,
    chip: &Chip,
    word: bool,
) -> (Rect, f32) {
    let (dot, icon, fg, bg) = chip_look(chip.kind);
    let bg = match chip.kind {
        ChipKind::Source(Source::Cloud) => color::BADGE_CLOUD_BG,
        ChipKind::Source(Source::Lan) => color::BADGE_LAN_BG,
        _ => bg,
    };
    let galley =
        word.then(|| painter.layout_no_wrap(chip.text.clone(), theme_font(text::CAPTION), fg));
    let mut w = 2.0 * CHIP_PAD;
    if dot.is_some() {
        w += CHIP_DOT + 4.0;
    }
    if icon.is_some() {
        w += CHIP_ICON + 4.0;
    }
    w += galley.as_ref().map_or(0.0, |g| g.size().x);
    if !word && (dot.is_some() || icon.is_some()) {
        w -= 4.0;
    }
    let r = Rect::from_min_max(
        egui::pos2(right - w, mid - CHIP_H / 2.0),
        egui::pos2(right, mid + CHIP_H / 2.0),
    );
    painter.rect_filled(r, egui::CornerRadius::same((CHIP_H / 2.0) as u8), bg);
    let mut x = r.min.x + CHIP_PAD;
    if let Some(dc) = dot {
        painter.circle_filled(egui::pos2(x + CHIP_DOT / 2.0, mid), CHIP_DOT / 2.0, dc);
        x += CHIP_DOT + 4.0;
    }
    if let Some(ic) = icon {
        icons::paint(
            painter,
            Rect::from_center_size(
                egui::pos2(x + CHIP_ICON / 2.0, mid),
                egui::vec2(CHIP_ICON, CHIP_ICON),
            ),
            ic,
            fg,
        );
        x += CHIP_ICON + 4.0;
    }
    if let Some(g) = galley {
        painter.galley(egui::pos2(x, mid - g.size().y / 2.0), g, fg);
    }
    (r, w)
}

/// Paints the header chips right-aligned to `right` and returns the left edge of the row. The
/// state chip always shows; the others drop in order (resolution, source, REC) when the width
/// runs out, and the state chip falls back to its dot and icon (its word moves to the tip).
fn paint_chips(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    chips: &[Chip],
    right: f32,
    left_limit: f32,
    mid: f32,
    id: egui::Id,
) -> f32 {
    // Measure, so the choice does not depend on what was painted.
    let measure = |chip: &Chip, word: bool| {
        let (dot, icon, fg, _) = chip_look(chip.kind);
        let mut w = 2.0 * CHIP_PAD;
        if dot.is_some() {
            w += CHIP_DOT + 4.0;
        }
        if icon.is_some() {
            w += CHIP_ICON + 4.0;
        }
        if word {
            w += painter
                .layout_no_wrap(chip.text.clone(), theme_font(text::CAPTION), fg)
                .size()
                .x;
        } else if dot.is_some() || icon.is_some() {
            w -= 4.0;
        }
        w
    };
    let budget = (right - left_limit).max(0.0);
    let mut order: Vec<usize> = (0..chips.len()).collect();
    order.sort_by_key(|&i| chip_priority(chips[i].kind));
    let mut keep = vec![false; chips.len()];
    let mut used = 0.0_f32;
    let mut state_word = true;
    for &i in &order {
        let is_state = matches!(chips[i].kind, ChipKind::State(_));
        let full = measure(&chips[i], true);
        let gap = if used > 0.0 { CHIP_GAP } else { 0.0 };
        if used + gap + full <= budget {
            keep[i] = true;
            used += gap + full;
        } else if is_state {
            keep[i] = true;
            state_word = false;
            used += gap + measure(&chips[i], false);
        }
    }
    let mut x = right;
    for (i, chip) in chips.iter().enumerate().rev() {
        if !keep[i] {
            continue;
        }
        let word = state_word || !matches!(chip.kind, ChipKind::State(_));
        let (r, w) = paint_chip(painter, x, mid, chip, word);
        if !word {
            ui.interact(r, id.with(("chip", i)), egui::Sense::hover())
                .on_hover_text(&chip.tip);
        }
        x -= w + CHIP_GAP;
    }
    x + CHIP_GAP
}

/// An empty slot: follows the active theme; on hover, "+ Assign camera". Returns its response.
pub fn empty(ui: &mut egui::Ui, rect: Rect, id: egui::Id, can_assign: bool) -> egui::Response {
    let p = theme::palette();
    let sense = if can_assign {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    let painter = ui.painter_at(rect);
    let r = egui::CornerRadius::same(radius::MD);
    painter.rect_filled(rect, r, p.bg_panel);
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    if !can_assign {
        return resp;
    }
    let hot = resp.hovered() || resp.has_focus();
    let fg = if hot { p.text } else { p.text_faint };
    if hot {
        painter.rect_stroke(
            rect.shrink(1.0),
            r,
            Stroke::new(1.0, p.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    let label =
        painter.layout_no_wrap(i18n::assign_camera().to_owned(), theme_font(text::BODY), fg);
    let icon = 14.0;
    let total = icon + space::SM + label.size().x;
    let x = rect.center().x - total / 2.0;
    icons::paint(
        &painter,
        Rect::from_center_size(
            egui::pos2(x + icon / 2.0, rect.center().y),
            egui::vec2(icon, icon),
        ),
        Icon::Plus,
        fg,
    );
    painter.galley(
        egui::pos2(x + icon + space::SM, rect.center().y - label.size().y / 2.0),
        label,
        fg,
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::assign_camera()));
    resp
}

fn theme_font(size: f32) -> egui::FontId {
    super::theme::font(size)
}

/// Whether the header names the state in a chip. A live tile shows only the green dot (the
/// state is "fine", so it needs no word); every other state is a chip with icon and word and
/// no dot, so the state is shown once (inspection 2026-12-05, item 7).
pub fn shows_state_chip(state: TileState) -> bool {
    state != TileState::Live
}

/// What a tile's speaker is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speaker {
    /// Muted, or the stream carries no sound: nothing to show.
    #[default]
    Off,
    /// The tile plays its sound.
    On,
    /// The tile should play but the sound output failed.
    Failed,
}

impl Speaker {
    pub fn of(button: super::audio::SpeakerButton) -> Self {
        use super::audio::SpeakerButton as B;
        match button {
            B::Mute => Speaker::On,
            B::Failed => Speaker::Failed,
            B::Hidden | B::Unmute => Speaker::Off,
        }
    }
}

/// The modes a tile is in that stay visible without hovering it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Talk,
    Speaker,
    SpeakerFailed,
    Siren,
}

/// One status badge: the mode, the text beside its icon (none for an icon-only badge) and
/// the hover tip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub kind: BadgeKind,
    pub label: Option<String>,
    pub tip: String,
}

/// The badges of a tile, in a fixed order: talking, speaker, siren. Recording is a header chip.
pub fn badges(input: &TileInput<'_>) -> Vec<Badge> {
    let mut out = Vec::new();
    if let Some(phase) = input.talking {
        out.push(Badge {
            kind: BadgeKind::Talk,
            label: Some(talking_label(phase)),
            tip: i18n::talking().to_owned(),
        });
    }
    match input.speaker {
        Speaker::Off => {}
        Speaker::On => out.push(Badge {
            kind: BadgeKind::Speaker,
            label: None,
            tip: i18n::audio_mute().to_owned(),
        }),
        Speaker::Failed => out.push(Badge {
            kind: BadgeKind::SpeakerFailed,
            label: None,
            tip: i18n::audio_failed().to_owned(),
        }),
    }
    if input.siren_on {
        out.push(Badge {
            kind: BadgeKind::Siren,
            label: Some(format!(
                "{} \u{00B7} {}",
                i18n::siren_on(),
                i18n::siren_stop()
            )),
            tip: i18n::siren_stop().to_owned(),
        });
    }
    out
}

/// Height of one status badge.
const BADGE_H: f32 = 22.0;
/// Space the zoom indicator takes at the top right, kept free of badges.
const ZOOM_RESERVE: f32 = 64.0;

/// Places badges of the given widths left to right from `origin`, wrapping onto a new line
/// when one would pass `max_x`. Returns the rects and the bottom edge of the last line.
fn layout_badges(widths: &[f32], origin: egui::Pos2, max_x: f32) -> (Vec<Rect>, f32) {
    let gap = space::XS;
    let mut rects = Vec::with_capacity(widths.len());
    let (mut x, mut y) = (origin.x, origin.y);
    for &w in widths {
        if x > origin.x && x + w > max_x {
            x = origin.x;
            y += BADGE_H + gap;
        }
        rects.push(Rect::from_min_size(
            egui::pos2(x, y),
            egui::vec2(w, BADGE_H),
        ));
        x += w + gap;
    }
    (rects, y + if widths.is_empty() { 0.0 } else { BADGE_H })
}

fn badge_colors(kind: BadgeKind) -> (Color32, Color32) {
    match kind {
        BadgeKind::Siren => (color::DANGER, color::DANGER_BG),
        BadgeKind::Talk => (theme::dark().accent, color::SCRIM),
        BadgeKind::Speaker => (color::TEXT, color::SCRIM),
        BadgeKind::SpeakerFailed => (color::WARNING, color::SCRIM),
    }
}

fn badge_icon(kind: BadgeKind) -> Icon {
    match kind {
        BadgeKind::Talk => Icon::Mic,
        BadgeKind::Speaker => Icon::Speaker,
        BadgeKind::SpeakerFailed => Icon::Warning,
        BadgeKind::Siren => Icon::Siren,
    }
}

/// Top of the badge row: under the name bar, or in fullscreen (no name bar) under the floating
/// top bar so it never covers them.
pub fn badges_top(rect: Rect, header: bool) -> f32 {
    let bar = if header {
        size::TILE_BAR_H
    } else {
        super::fullscreen::TOP_H
    };
    rect.min.y + bar + space::SM
}

/// Draws the status badges under the name bar and returns the bottom edge of the row (the
/// tile's top when there are none). The siren badge stops the siren when clicked.
fn show_badges(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    input: &TileInput<'_>,
    msgs: &mut Vec<Msg>,
) -> f32 {
    let list = badges(input);
    let top = badges_top(rect, input.header);
    if list.is_empty() {
        return top - space::SM;
    }
    const ICON: f32 = 14.0;
    const PAD: f32 = 6.0;
    let font = theme_font(text::CAPTION);
    let galleys: Vec<_> = list
        .iter()
        .map(|b| {
            let (fg, _) = badge_colors(b.kind);
            b.label
                .as_ref()
                .map(|l| painter.layout_no_wrap(l.clone(), font.clone(), fg))
        })
        .collect();
    let widths: Vec<f32> = list
        .iter()
        .zip(&galleys)
        .map(|(_, g)| 2.0 * PAD + ICON + g.as_ref().map_or(0.0, |g| 4.0 + g.size().x))
        .collect();
    // The zoom pill and the "Sharp" chip under it keep the top-right column free of badges.
    let reserve = if input.zoom.is_zoomed() {
        input.sharp_chip.map_or(ZOOM_RESERVE, |c| {
            ZOOM_RESERVE.max(c.width(painter) + space::SM)
        })
    } else {
        0.0
    };
    let max_x = rect.max.x - space::SM - reserve;
    let (rects, bottom) = layout_badges(&widths, egui::pos2(rect.min.x + space::SM, top), max_x);
    for ((b, g), r) in list.iter().zip(galleys).zip(rects) {
        let (fg, bg) = badge_colors(b.kind);
        painter.rect_filled(r, egui::CornerRadius::same(radius::MD), bg);
        let mut x = r.min.x + PAD;
        let ir = Rect::from_min_size(
            egui::pos2(x, r.center().y - ICON / 2.0),
            egui::vec2(ICON, ICON),
        );
        icons::paint(painter, ir, badge_icon(b.kind), fg);
        x += ICON;
        if let Some(g) = g {
            painter.galley(egui::pos2(x + 4.0, r.center().y - g.size().y / 2.0), g, fg);
        }
        let sense = if b.kind == BadgeKind::Siren {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let id = ui
            .scope_id()
            .with(("camdeck.tile.badge", input.id, b.kind as u8));
        let resp = ui.interact(r, id, sense).on_hover_text(&b.tip);
        if b.kind == BadgeKind::Siren {
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::siren_stop())
            });
            if resp.clicked() {
                msgs.push(siren_stop(input.id));
            }
        }
    }
    bottom
}

/// The talking pill text; an ellipsis while the backchannel connects.
fn talking_label(phase: crate::talk::TalkPhase) -> String {
    match phase {
        crate::talk::TalkPhase::Connecting => format!("{}\u{2026}", i18n::talking()),
        crate::talk::TalkPhase::Talking => i18n::talking().to_owned(),
    }
}

fn pill(painter: &egui::Painter, at: egui::Pos2, label: &str, fg: Color32, bg: Color32) -> Rect {
    let galley = painter.layout_no_wrap(label.to_owned(), theme_font(text::CAPTION), fg);
    let r = Rect::from_min_size(at, galley.size() + egui::vec2(12.0, 4.0));
    painter.rect_filled(r, egui::CornerRadius::same(radius::MD), bg);
    painter.galley(r.min + egui::vec2(6.0, 2.0), galley, fg);
    r
}

/// Draws one tile and returns its messages. `password` is the tile's field buffer.
/// `hovered` reveals the chrome that only matters while the pointer is on the tile.
/// `over_picture` paints right after the picture and before the chrome (the detection layer).
/// Also returns the bottom edge of the badge rows (and the PTZ hint under them), so a caller
/// can stack its own badge below without overlapping.
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    input: &TileInput<'_>,
    password: &mut String,
    hovered: bool,
    over_picture: impl FnOnce(&egui::Painter),
) -> (Vec<Msg>, f32) {
    let mut msgs = Vec::new();
    let painter = ui.painter_at(rect);
    let r = egui::CornerRadius::same(radius::TILE);
    painter.rect_filled(rect, r, color::BG_TILE);
    let picture = matches!(input.texture, Some((_, (w, h))) if w > 1 && h > 1);
    if let Some((tex, (w, h))) = input.texture.filter(|_| picture) {
        let fitted = super::zoom::fit(rect, w, h);
        if let Some((shown, uv)) =
            super::zoom::paint_mapping(input.zoom.uv_rect(), input.crop, fitted)
        {
            let sharp = (input.sharp && crate::gl_sharp::available()).then_some((w, h));
            paint_picture(&painter, rect, shown, radius::TILE as f32, tex, uv, sharp);
        }
        if let Some(area) = input.detection_area {
            super::detection_area::paint_overlay(&painter, fitted, input.zoom, area);
        }
    }
    over_picture(&painter);

    // Header: a 30 px caption row straight on the picture, with no strip behind it; the name has a
    // dark halo and the chips their own pills, and hovering fades in a soft scrim. The name sits
    // at the left behind a green dot (with a dark ring so it reads on a bright picture) when the
    // tile is live; any other state is a chip at the right instead, never both. The other
    // chips are REC, resolution and source. It is always there: it is how you tell tiles apart
    // and what they are doing.
    // The fullscreen view shows the name and chips in its own top bar instead.
    if input.header {
        let bar = Rect::from_min_size(rect.min, egui::vec2(rect.width(), size::TILE_BAR_H));
        // A scrim sits behind the caption at rest too, lighter than on hover (UX-70).
        caption_fade(
            &painter,
            rect,
            bar,
            radius::TILE as f32,
            scrim_color(hovered),
        );
        let mid = rect.min.y + size::TILE_BAR_H / 2.0;
        let state = TileState::of(input.view, input.alarm);
        let mut name_x = rect.min.x + space::MD;
        if !shows_state_chip(state) {
            let dot = egui::pos2(name_x + CHIP_DOT / 2.0, mid);
            painter.circle_filled(dot, CHIP_DOT / 2.0 + CHIP_DOT_RING, color::TEXT_HALO);
            painter.circle_filled(dot, CHIP_DOT / 2.0, state.tone().color());
            name_x = dot.x + CHIP_DOT / 2.0 + space::SM;
        }
        let chips_right = rect.max.x - space::MD;
        let chip_painter = {
            let mut p = painter.clone();
            p.multiply_opacity(1.0 - input.reveal.clamp(0.0, 1.0));
            p
        };
        let chips_left = if input.reveal < 1.0 {
            paint_chips(
                ui,
                &chip_painter,
                &header_chips(input),
                chips_right,
                name_x + NAME_MIN_W + space::SM,
                mid,
                ui.scope_id().with(("camdeck.tile.chips", input.id)),
            )
        } else {
            chips_right
        };
        let name_max = (chips_left - space::SM - name_x).max(24.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            input.name.to_owned(),
            theme_font(text::BODY),
            color::TEXT,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(name_max);
        let name = painter.layout_job(job);
        let at = egui::pos2(name_x, mid - name.size().y / 2.0);
        for off in NAME_HALO {
            painter.galley_with_override_text_color(at + off, name.clone(), color::TEXT_HALO);
        }
        painter.galley(at, name, color::TEXT);
    }

    if let Some(o) = overlay_of(input) {
        msgs.extend(card(ui, rect, input, &o, password, picture));
    } else if !picture {
        // Live but no frame yet.
        tile_wait::waiting_for_picture(ui, rect);
    }

    let badges_bottom = show_badges(ui, &painter, rect, input, &mut msgs);
    if input.recording.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }

    if input.debug {
        let text = debug_text(input.view, input.caps, input.texture.map(|t| t.1));
        let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.0), color::ONLINE);
        let at = egui::pos2(
            rect.min.x + space::SM,
            rect.max.y - galley.size().y - space::SM,
        );
        painter.rect_filled(
            Rect::from_min_size(at, galley.size()).expand(3.0),
            2.0,
            color::SCRIM,
        );
        painter.galley(at, galley, color::TEXT);
    }

    let mut stack_bottom = badges_bottom;
    let ptz_expected = tile_ptz::expected(ui.ctx(), input.id, input.caps);
    let ptz_note = tile_ptz::hint(
        input.ptz_cloud.as_deref(),
        input.ptz_probe_failed,
        ptz_expected,
    );
    if let Some(text) = ptz_note.filter(|_| hovered || input.selected) {
        let hint = pill(
            &painter,
            egui::pos2(rect.min.x + space::SM, badges_bottom + space::XS),
            &text,
            color::WARNING,
            color::SCRIM,
        );
        stack_bottom = hint.max.y;
    }

    if let Some((stroke, inset)) = outline(input.selected, hovered, input.alarm) {
        let radius = egui::CornerRadius::same(radius::TILE - inset as u8);
        painter.rect_stroke(rect.shrink(inset), radius, stroke, egui::StrokeKind::Inside);
    }
    if input.focused {
        for (stroke, inset) in focus_rings(input.selected) {
            painter.rect_stroke(
                rect.shrink(inset),
                egui::CornerRadius::same(radius::TILE - inset as u8),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
    (msgs, stack_bottom)
}

/// The state icon of a tile card: white on a translucent circle, or on a danger-red circle when
/// something failed (the mockup's `.stic`). 40 px, 26 px on a small tile.
fn state_badge(ui: &mut egui::Ui, icon: Icon, failed: bool, compact: bool) {
    let (d, glyph) = state_badge_size(compact);
    let (r, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
    let fill = if failed {
        color::DANGER_FILL
    } else {
        color::BADGE_GLASS
    };
    ui.painter().circle_filled(r.center(), d / 2.0, fill);
    let g = Rect::from_center_size(r.center(), egui::vec2(glyph, glyph));
    icons::paint(ui.painter(), g, icon, color::TEXT);
}

/// The circle and glyph sizes of [`state_badge`].
fn state_badge_size(compact: bool) -> (f32, f32) {
    if compact { (26.0, 15.0) } else { (40.0, 22.0) }
}

/// The waking progress: a 4 px track, 60 % of the card and at most 200 px, with a short white
/// bar sliding along it. The camera says nothing about its progress, so the bar only shows that
/// work goes on, like the spinner it replaces (ADR-0041).
fn waking_bar(ui: &mut egui::Ui, card_w: f32) {
    let (w, h) = ((card_w * 0.6).min(200.0), 4.0);
    let (track, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let r = egui::CornerRadius::same(2);
    ui.painter().rect_filled(track, r, color::BAR_TRACK);
    // With reduced motion the bar stands still in the middle of the track (UX-71).
    let still = super::motion::reduced(ui.ctx());
    let span = if still {
        (0.32, 0.68)
    } else {
        waking_bar_span(ui.input(|i| i.time))
    };
    let bar = Rect::from_min_max(
        egui::pos2(track.left() + span.0 * w, track.top()),
        egui::pos2(track.left() + span.1 * w, track.bottom()),
    );
    ui.painter().rect_filled(bar, r, color::TEXT);
    // Ten steps a second are enough for the bar; a repaint every frame would keep the whole
    // app at full frame rate while a camera sleeps, which Eco is there to avoid.
    if !still {
        ui.ctx().request_repaint_after(WAKING_REPAINT);
    }
}

/// How often the waking bar moves on.
const WAKING_REPAINT: std::time::Duration = std::time::Duration::from_millis(100);

/// The part of the waking track the bar covers at time `t` (seconds), as fractions 0..=1. The bar
/// is 36 % long and crosses the track every 1.6 s.
fn waking_bar_span(t: f64) -> (f32, f32) {
    const LEN: f32 = 0.36;
    let phase = (t / 1.6).fract() as f32;
    let start = phase * (1.0 + LEN) - LEN;
    (start.max(0.0), (start + LEN).min(1.0))
}

fn card(
    ui: &mut egui::Ui,
    rect: Rect,
    input: &TileInput<'_>,
    o: &TileOverlay,
    password: &mut String,
    picture: bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let painter = ui.painter_at(rect);
    if picture {
        // Keep the last frame visible but dimmed, so the card reads on any picture.
        painter.rect_filled(rect, egui::CornerRadius::same(radius::TILE), color::SCRIM);
    }
    let compact = rect.height() < 170.0 || rect.width() < 260.0;
    let width = (rect.width() - 2.0 * space::LG).clamp(120.0, 340.0);
    let area = Rect::from_center_size(
        rect.center() + egui::vec2(0.0, size::TILE_BAR_H / 2.0),
        egui::vec2(width, rect.height() - size::TILE_BAR_H - space::SM),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            let est = if compact { 70.0 } else { 120.0 } + if o.password { 36.0 } else { 0.0 };
            ui.add_space(((area.height() - est) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.y = space::SM;
            if o.waking {
                state_badge(ui, o.icon, false, compact);
            } else if o.busy {
                let d = if compact { 18.0 } else { 26.0 };
                tile_wait::spinner(ui, d, theme::dark().text);
            } else {
                state_badge(ui, o.icon, o.tone == Tone::Danger, compact);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(input.sign_in.unwrap_or(o.title))
                        .size(if compact { text::BODY } else { text::TITLE })
                        .color(color::TEXT)
                        .strong(),
                )
                .wrap(),
            );
            if o.waking {
                waking_bar(ui, width);
            }
            if let Some(d) = o.detail.filter(|_| !compact) {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(d)
                            .size(text::CAPTION + 1.0)
                            .color(color::TEXT_MUTED),
                    )
                    .wrap(),
                );
            }
            if let Some(n) = o.attempts.filter(|_| !compact) {
                ui.label(
                    egui::RichText::new(i18n::state_attempt(n))
                        .size(text::CAPTION)
                        .color(color::TEXT_MUTED),
                );
            }
            if let Some(c) = input
                .view
                .filter(|_| o.actions.contains(&TileAction::RetryNow))
                .and_then(|v| retry_countdown(v, std::time::Instant::now()))
            {
                tile_wait::retry_line(ui, c);
            }
            if o.password {
                ui.horizontal(|ui| {
                    let field_w = (width - 96.0).clamp(80.0, 190.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .hint_text(i18n::tile_password_hint())
                            .desired_width(field_w),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui
                        .add(theme::button_with_palette(
                            theme::dark(),
                            theme::ButtonKind::Secondary,
                            i18n::tile_submit(),
                        ))
                        .clicked()
                        || enter
                    {
                        msgs.extend(submit_password(input.id, password));
                    }
                });
            }
            if !o.actions.is_empty() {
                // `ui.horizontal` hugs the left edge of a centred column, so the row is measured
                // and placed by hand.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let pad = ui.spacing().button_padding.x;
                let min_w = ui.spacing().interact_size.x;
                let widths: Vec<f32> = o
                    .actions
                    .iter()
                    .map(|a| {
                        let galley = ui.painter().layout_no_wrap(
                            a.label().to_owned(),
                            font.clone(),
                            color::TEXT,
                        );
                        (galley.size().x + 2.0 * pad).max(min_w)
                    })
                    .collect();
                let row = centered_row_rect(
                    ui.available_rect_before_wrap(),
                    &widths,
                    ui.spacing().item_spacing.x,
                    size::DIALOG_BUTTON_H,
                );
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(layout), |ui| {
                    for (i, a) in o.actions.iter().enumerate() {
                        let kind = if i == 0 {
                            theme::ButtonKind::Primary
                        } else {
                            theme::ButtonKind::Secondary
                        };
                        let b = theme::button_with_palette(theme::dark(), kind, a.label());
                        if theme::add_kind(ui, kind, b, true).clicked() {
                            msgs.push(a.msg(input.id));
                        }
                    }
                });
            }
            if let Some(link) = o.help {
                // The button opens the page itself, so there is no message to send.
                tile_help::button(ui, link, o.actions.is_empty());
            }
        });
    });
    msgs
}

/// Where a row of buttons of the given `widths` goes so it is centred in `avail`, flush with the
/// top of it. A row wider than `avail` starts at the left edge instead of sticking out of it.
fn centered_row_rect(avail: Rect, widths: &[f32], gap: f32, height: f32) -> Rect {
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let left = (avail.center().x - total / 2.0).max(avail.left());
    Rect::from_min_size(egui::pos2(left, avail.top()), egui::vec2(total, height))
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Codec, LiveCaps, StreamId, StreamInfo};
    use camdeck_media::path::Profile;
    use secrecy::ExposeSecret;
    use std::time::Duration;

    use super::*;
    use crate::i18n::Lang;

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: Some(DecodePath::Hw),
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        }
    }

    #[test]
    fn retry_only_in_failed_states() {
        for s in [
            StateKind::AuthFailed,
            StateKind::SecretStoreUnavailable,
            StateKind::ProviderUnavailable,
        ] {
            assert!(needs_retry(s), "{s:?}");
        }
        for s in [
            StateKind::Opening,
            StateKind::Live,
            StateKind::Reconnecting,
            StateKind::DeviceLost,
            StateKind::Closed,
        ] {
            assert!(!needs_retry(s), "{s:?}");
        }
    }

    #[test]
    fn password_field_only_when_secret_store_unavailable() {
        assert!(needs_password(&view(StateKind::SecretStoreUnavailable)));
        assert!(!needs_password(&view(StateKind::AuthFailed)));
    }

    #[test]
    fn submit_password_clears_buffer_at_once() {
        let id = DeviceId::lan("cam-1");
        let mut buf = String::from("FAKE-CODE-123");
        let msg = submit_password(&id, &mut buf);
        assert!(buf.is_empty());
        match msg {
            Some(Msg::EphemeralSecret(d, s)) => {
                assert_eq!(d, id);
                assert_eq!(s.expose_secret(), "FAKE-CODE-123");
            }
            _ => panic!("expected EphemeralSecret"),
        }
        assert!(
            submit_password(&id, &mut buf).is_none(),
            "empty is not sent"
        );
    }

    #[test]
    fn the_privacy_and_restarting_cards_are_plain_status_cards() {
        let id = DeviceId::lan("cam-1");
        let mut input = TileInput {
            id: &id,
            name: "Cam",
            view: None,
            texture: None,
            crop: camdeck_core::frame::CropRect::FULL,
            caps: None,
            debug: false,
            ptz_probe_failed: false,
            ptz_cloud: None,
            source: Source::Lan,
            selected: false,
            recording: None,
            talking: None,
            privacy_on: false,
            restarting: false,
            siren_on: false,
            speaker: Speaker::Off,
            zoom: crate::ui::zoom::TileZoom::default(),
            sharp: false,
            sharp_chip: None,
            detection_area: None,
            alarm: false,
            focused: false,
            reveal: 0.0,
            header: true,
            sign_in: None,
        };
        assert_eq!(overlay_of(&input), None);
        input.privacy_on = true;
        let o = overlay_of(&input).expect("privacy card");
        assert_eq!(o.tone, Tone::Info);
        assert!(o.actions.is_empty(), "privacy is not an error");
        assert_eq!(o.title, i18n::privacy_on());
        input.privacy_on = false;
        input.restarting = true;
        let o = overlay_of(&input).expect("restarting card");
        assert!(o.busy && o.actions.is_empty());
        assert_eq!(o.title, i18n::t(i18n::Key::TileRestarting));
        input.restarting = false;
        assert!(matches!(
            siren_stop(&id),
            Msg::Quick(crate::quick::QuickMsg::Set(
                _,
                camdeck_core::caps::QuickControl::Siren,
                false
            ))
        ));
    }

    fn idle_input(id: &DeviceId) -> TileInput<'_> {
        TileInput {
            id,
            name: "Cam",
            view: None,
            texture: None,
            crop: camdeck_core::frame::CropRect::FULL,
            caps: None,
            debug: false,
            ptz_probe_failed: false,
            ptz_cloud: None,
            source: Source::Lan,
            selected: false,
            recording: None,
            talking: None,
            privacy_on: false,
            restarting: false,
            siren_on: false,
            speaker: Speaker::Off,
            zoom: crate::ui::zoom::TileZoom::default(),
            sharp: false,
            sharp_chip: None,
            detection_area: None,
            alarm: false,
            focused: false,
            reveal: 0.0,
            header: true,
            sign_in: None,
        }
    }

    /// The texts `show` paints for `input` in one frame.
    fn painted_texts(input: &TileInput<'_>) -> Vec<String> {
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        crate::ui::theme::install(&ctx);
        let mut password = String::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 360.0));
            let _ = show(ui, rect, input, &mut password, false, |_| {});
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for c in &out.shapes {
            collect(&c.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn a_sharp_tile_draws_its_picture_through_the_paint_callback() {
        // The same rounded picture: a paint callback when sharp, a plain textured mesh when not.
        let kinds = |sharp: Option<(u32, u32)>| {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let tile = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 180.0));
                let tex = egui::TextureId::User(7);
                let uv = Rect::from_min_max(egui::pos2(0.25, 0.25), egui::pos2(0.75, 0.75));
                paint_picture(ui.painter(), tile, tile, 8.0, tex, uv, sharp);
            });
            out.textures_delta.clear();
            let mut callbacks = 0;
            let mut meshes = 0;
            for c in &out.shapes {
                match &c.shape {
                    egui::Shape::Callback(_) => callbacks += 1,
                    egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::User(7) => meshes += 1,
                    _ => {}
                }
            }
            (callbacks, meshes)
        };
        assert_eq!(kinds(Some((640, 360))), (1, 0));
        assert_eq!(kinds(None), (0, 1));
    }

    #[test]
    fn the_failed_card_has_a_slot_for_the_attempt_count() {
        fn card_texts(o: &TileOverlay) -> Vec<String> {
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            let id = DeviceId::lan("cam-1");
            let input = idle_input(&id);
            let ctx = egui::Context::default();
            crate::ui::theme::install(&ctx);
            let mut password = String::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 360.0));
                let _ = card(ui, rect, &input, o, &mut password, false);
            });
            out.textures_delta.clear();
            let mut texts = Vec::new();
            for c in &out.shapes {
                collect(&c.shape, &mut texts);
            }
            texts
        }
        let mut o = TileOverlay {
            tone: Tone::Danger,
            icon: Icon::Warning,
            title: i18n::t(i18n::Key::StateFailed),
            detail: Some(i18n::offline_detail()),
            attempts: None,
            busy: false,
            waking: false,
            password: false,
            actions: vec![TileAction::Retry],
            help: None,
        };
        let line = i18n::state_attempt(3);
        // The bridge does not report attempts yet, so today's cards leave the line out.
        assert!(!card_texts(&o).contains(&line));
        o.attempts = Some(3);
        assert!(
            card_texts(&o).contains(&line),
            "the reserved line shows once filled"
        );
    }

    #[test]
    fn the_name_bar_is_left_out_in_the_fullscreen_view() {
        let id = DeviceId::lan("cam-1");
        let mut input = idle_input(&id);
        input.name = "Fake Gate Name";
        assert!(
            painted_texts(&input)
                .iter()
                .any(|t| t.contains("Fake Gate Name")),
            "the grid tile names itself"
        );
        input.header = false;
        assert!(
            !painted_texts(&input)
                .iter()
                .any(|t| t.contains("Fake Gate Name")),
            "the fullscreen top bar names it instead"
        );
    }

    #[test]
    fn badges_start_under_the_name_bar_or_under_the_fullscreen_top_bar() {
        let r = Rect::from_min_size(egui::pos2(0.0, 10.0), egui::vec2(640.0, 360.0));
        assert_eq!(badges_top(r, true), 10.0 + size::TILE_BAR_H + space::SM);
        assert_eq!(
            badges_top(r, false),
            10.0 + super::super::fullscreen::TOP_H + space::SM
        );
    }

    #[test]
    fn badges_show_every_active_mode_in_a_fixed_order() {
        let id = DeviceId::lan("cam-1");
        let mut input = idle_input(&id);
        assert!(badges(&input).is_empty(), "an idle tile shows no badge");

        input.speaker = Speaker::On;
        let list = badges(&input);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, BadgeKind::Speaker);
        assert_eq!(list[0].label, None, "the speaker badge is icon only");
        assert!(!list[0].tip.is_empty());

        input.speaker = Speaker::Failed;
        assert_eq!(badges(&input)[0].kind, BadgeKind::SpeakerFailed);

        input.speaker = Speaker::On;
        input.recording = Some(std::time::Duration::from_secs(75));
        input.talking = Some(crate::talk::TalkPhase::Talking);
        input.siren_on = true;
        let kinds: Vec<_> = badges(&input).iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [BadgeKind::Talk, BadgeKind::Speaker, BadgeKind::Siren],
            "recording is a header chip, not a badge"
        );
    }

    #[test]
    fn keyboard_focus_is_a_white_ring_inside_an_accent_ring() {
        let p = theme::palette();
        let rings = focus_rings(false);
        assert_eq!(rings.len(), 2);
        assert_eq!(rings[0], (Stroke::new(2.0, p.accent), 0.0));
        assert_eq!(rings[1], (Stroke::new(2.0, color::TEXT), 2.0));
        // Selected: the 3 px selection ring is the accent one, so only the white ring is added.
        assert_eq!(
            focus_rings(true),
            vec![(Stroke::new(2.0, color::TEXT), 3.0)]
        );
    }

    #[test]
    fn a_row_of_buttons_is_centred_in_the_card() {
        let avail = Rect::from_min_size(egui::pos2(10.0, 50.0), egui::vec2(300.0, 100.0));
        let row = centered_row_rect(avail, &[100.0, 60.0], 8.0, 34.0);
        assert_eq!(row.width(), 168.0);
        assert_eq!(row.height(), 34.0);
        assert_eq!(row.top(), 50.0);
        assert_eq!(
            row.center().x,
            avail.center().x,
            "centred, not at the left edge"
        );
        // One button is centred too.
        let one = centered_row_rect(avail, &[120.0], 8.0, 34.0);
        assert_eq!(one.center().x, avail.center().x);
        // A row wider than the card never starts left of it.
        let wide = centered_row_rect(avail, &[200.0, 200.0], 8.0, 34.0);
        assert_eq!(wide.left(), avail.left());
        // No buttons: an empty row at the centre.
        assert_eq!(centered_row_rect(avail, &[], 8.0, 34.0).width(), 0.0);
    }

    #[test]
    fn the_state_is_shown_once_a_dot_when_live_a_chip_otherwise() {
        for st in TileState::ALL {
            assert_eq!(shows_state_chip(st), st != TileState::Live, "{st:?}");
        }
        let id = DeviceId::lan("cam-1");
        let mut input = idle_input(&id);
        let live = view(StateKind::Live);
        input.view = Some(&live);
        let kinds: Vec<_> = header_chips(&input).iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [ChipKind::Source(Source::Lan)],
            "a live tile has no state chip"
        );
        input.alarm = true;
        assert!(
            header_chips(&input)
                .iter()
                .any(|c| c.kind == ChipKind::State(TileState::Alarm)),
            "an alarm is a chip and the dot is gone"
        );
    }

    #[test]
    fn header_chips_list_rec_resolution_source_then_state() {
        let id = DeviceId::lan("cam-1");
        let mut input = idle_input(&id);
        let kinds = |i: &TileInput<'_>| header_chips(i).iter().map(|c| c.kind).collect::<Vec<_>>();
        assert_eq!(
            kinds(&input),
            [
                ChipKind::Source(Source::Lan),
                ChipKind::State(TileState::Offline)
            ],
            "an idle tile still says what it is and that it has no picture"
        );
        input.recording = Some(std::time::Duration::from_secs(75));
        let chips = header_chips(&input);
        assert_eq!(chips[0].kind, ChipKind::Rec);
        let rec = i18n::t(Key::RecBadge);
        assert!(chips[0].text.starts_with(rec), "{}", chips[0].text);
        assert!(chips[0].text.ends_with("01:15"), "{}", chips[0].text);
        input.alarm = true;
        assert_eq!(
            header_chips(&input).last().map(|c| c.kind),
            Some(ChipKind::State(TileState::Alarm))
        );
    }

    #[test]
    fn tile_states_have_distinct_labels_and_follow_the_stream_state() {
        let mut words = std::collections::HashSet::new();
        for st in TileState::ALL {
            assert!(!st.label().is_empty(), "{st:?} has no word");
            assert!(
                words.insert(st.label()),
                "{st:?} repeats a word: {}",
                st.label()
            );
            let _ = (st.icon(), st.tone());
        }
        assert_eq!(TileState::of(None, false), TileState::Offline);
        assert_eq!(TileState::of(None, true), TileState::Alarm, "an alarm wins");
        assert_eq!(
            TileState::of(Some(&view(StateKind::Live)), false),
            TileState::Live
        );
        assert_eq!(
            TileState::of(Some(&view(StateKind::Opening)), false),
            TileState::Connecting
        );
        assert_eq!(
            TileState::of(Some(&hinted(StateKind::Opening, Hint::Waking)), false),
            TileState::Waking
        );
        assert_eq!(
            TileState::of(Some(&view(StateKind::AuthFailed)), false),
            TileState::Failed
        );
    }

    /// Whether `p` is inside `rect` with all four corners rounded by `r`.
    fn inside_rounded(rect: Rect, r: f32, p: egui::Pos2) -> bool {
        if !rect.expand(0.01).contains(p) {
            return false;
        }
        let inner = rect.shrink(r);
        let nearest = inner.clamp(p);
        nearest.distance(p) <= r + 0.01
    }

    /// Every shape `show` paints for `input` in one frame, in the 220 x 130 tile at (10, 10).
    fn painted_shapes(input: &TileInput<'_>, hovered: bool) -> Vec<egui::Shape> {
        fn flat(shape: egui::Shape, out: &mut Vec<egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let ctx = egui::Context::default();
        crate::ui::theme::install(&ctx);
        let mut password = String::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = show(ui, caption_tile(), input, &mut password, hovered, |_| {});
        });
        out.textures_delta.clear();
        let mut shapes = Vec::new();
        for c in out.shapes {
            flat(c.shape, &mut shapes);
        }
        shapes
    }

    fn caption_tile() -> Rect {
        Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(220.0, 130.0))
    }

    /// No flat black strip over the top of the picture: at rest the name keeps itself legible
    /// with a dark halo, and only the hover fade darkens the picture.
    #[test]
    fn the_caption_has_no_black_strip_and_the_name_has_a_halo() {
        let id = DeviceId::lan("cam-1");
        let input = idle_input(&id);
        let tile = caption_tile();
        let shapes = painted_shapes(&input, false);
        for s in &shapes {
            if let egui::Shape::Rect(r) = s {
                let strip = r.rect.width() >= tile.width() - 0.5 && r.rect.max.y < tile.center().y;
                assert!(
                    !(strip && r.fill.a() > 0),
                    "a strip across the tile top: {r:?}"
                );
            }
            if let egui::Shape::Mesh(m) = s
                && m.texture_id == egui::TextureId::default()
            {
                // The rest scrim is a fade: weaker than on hover, and gone by the bottom of the
                // caption row, so it can never be a flat strip.
                let alphas: Vec<u8> = m.vertices.iter().map(|v| v.color.a()).collect();
                let top = alphas.iter().copied().max().unwrap_or(0);
                let bottom = alphas.iter().copied().min().unwrap_or(0);
                assert!(top <= scrim_color(false).a(), "weaker than the hover scrim");
                assert_eq!(bottom, 0, "fades to nothing: {alphas:?}");
            }
        }
        assert!(
            scrim_color(false).a() < scrim_color(true).a(),
            "hover darkens further"
        );
        let names: Vec<_> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if t.galley.job.text == "Cam" => Some(t),
                _ => None,
            })
            .collect();
        let halo: Vec<_> = names
            .iter()
            .filter(|t| t.override_text_color == Some(color::TEXT_HALO))
            .collect();
        assert_eq!(halo.len(), NAME_HALO.len(), "one halo copy per offset");
        assert_eq!(NAME_HALO.len(), 8, "four sides and four diagonals");
        for d in [
            egui::vec2(1.0, 1.0),
            egui::vec2(1.0, -1.0),
            egui::vec2(-1.0, 1.0),
            egui::vec2(-1.0, -1.0),
        ] {
            assert!(NAME_HALO.contains(&d), "diagonal {d:?}");
        }
        assert!(color::TEXT_HALO.a() >= 200, "halo dark enough");
        let name = names
            .iter()
            .find(|t| t.override_text_color.is_none())
            .expect("the name");
        for (h, off) in halo.iter().zip(NAME_HALO) {
            assert_eq!(h.pos, name.pos + off, "halo offset");
        }
    }

    /// The green live dot sits straight on the picture, so it has a dark ring behind it that
    /// keeps it visible on a white picture (WCAG 1.4.11).
    #[test]
    fn the_live_dot_has_a_dark_ring_behind_it() {
        let id = DeviceId::lan("cam-1");
        let v = view(StateKind::Live);
        let input = TileInput {
            view: Some(&v),
            ..idle_input(&id)
        };
        let shapes = painted_shapes(&input, false);
        let circles: Vec<_> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Circle(c) => Some(c),
                _ => None,
            })
            .collect();
        let dot_i = circles
            .iter()
            .position(|c| c.fill == Tone::Online.color())
            .expect("the live dot");
        let dot = circles[dot_i];
        let ring_i = circles
            .iter()
            .position(|c| c.fill == color::TEXT_HALO && c.center == dot.center)
            .expect("a dark ring behind the dot");
        assert!(ring_i < dot_i, "the ring is painted under the dot");
        let width = circles[ring_i].radius - dot.radius;
        assert!((1.0..=1.5).contains(&width), "ring width {width}");
    }

    /// On hover a soft fade, clipped to the rounded corners, darkens the top of the picture
    /// under the action bar and fades to nothing at `TILE_BAR_H`.
    #[test]
    fn hovering_fades_in_a_soft_scrim_inside_the_rounded_tile() {
        let id = DeviceId::lan("cam-1");
        let input = idle_input(&id);
        let tile = caption_tile();
        let shapes = painted_shapes(&input, true);
        let fade = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => Some(m),
                _ => None,
            })
            .expect("a hover fade");
        let r = radius::TILE as f32;
        for v in &fade.vertices {
            assert!(
                inside_rounded(tile, r, v.pos),
                "{:?} outside the rounded tile",
                v.pos
            );
            assert!(v.pos.y <= tile.min.y + size::TILE_BAR_H + 0.01);
            if v.pos.y >= tile.min.y + size::TILE_BAR_H - 0.01 {
                assert_eq!(v.color.a(), 0, "fades out at the bottom");
            }
        }
        let top = fade.vertices.iter().map(|v| v.color.a()).max().unwrap();
        assert_eq!(top, color::SCRIM_SOFT.a(), "the top is the soft scrim");
    }

    /// The picture never shows outside the tile's rounded corners: a full-bleed picture, one
    /// letterboxed by a few points (its square corner would poke past the arc), and one with
    /// wide bars, each against a normal grid tile.
    #[test]
    fn the_picture_is_clipped_to_the_rounded_tile() {
        let tile = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(320.0, 180.0));
        let r = radius::TILE as f32;
        for picture in [
            tile,
            Rect::from_min_max(
                tile.min + egui::vec2(4.0, 0.0),
                tile.max - egui::vec2(4.0, 0.0),
            ),
            Rect::from_min_max(
                tile.min + egui::vec2(0.0, 3.0),
                tile.max - egui::vec2(0.0, 3.0),
            ),
            Rect::from_min_max(
                tile.min + egui::vec2(60.0, 0.0),
                tile.max - egui::vec2(60.0, 0.0),
            ),
        ] {
            let outline = picture_outline(tile, picture, r);
            assert!(outline.len() >= 4, "{picture:?}");
            for p in &outline {
                assert!(
                    inside_rounded(tile, r, *p),
                    "{p:?} of {picture:?} is outside the rounded tile"
                );
                assert!(
                    picture.expand(0.01).contains(*p),
                    "{p:?} is outside the picture"
                );
            }
        }
        // A full-bleed picture follows the arc: no point sits on a square tile corner.
        let full = picture_outline(tile, tile, r);
        for c in [
            tile.left_top(),
            tile.right_top(),
            tile.left_bottom(),
            tile.right_bottom(),
        ] {
            assert!(
                full.iter().all(|p| p.distance(c) > r / 4.0),
                "corner {c:?} is square"
            );
        }
    }

    /// The painted picture mesh of a real tile: it stays inside the rounded tile and the fitted
    /// picture, leaves the tile corners bare, covers the rest, and maps the frame (or the zoomed
    /// part of it) onto the picture. Picture rects and UV rects are worked out by hand.
    #[test]
    fn the_painted_picture_follows_the_rounded_tile_and_maps_the_frame() {
        let tile = caption_tile(); // 220 x 130 at (10, 10)
        let r = radius::TILE as f32;
        let tex = egui::TextureId::User(7);
        let zoom = |scale: f32, x: f32, y: f32| crate::ui::zoom::TileZoom {
            scale,
            center: egui::vec2(x, y),
        };
        let unit = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        // 16:9 is 220 x 123.75, bars of 3.125 above and below (less than the radius).
        let wide = Rect::from_min_max(egui::pos2(10.0, 13.125), egui::pos2(230.0, 136.875));
        // 4:3 is 173.33 x 130, bars of 23.33 at the sides.
        let tall = Rect::from_min_max(egui::pos2(33.333, 10.0), egui::pos2(206.667, 140.0));
        let cases = [
            ("letterboxed", (1920, 1080), zoom(1.0, 0.5, 0.5), wide, unit),
            ("pillarboxed", (640, 480), zoom(1.0, 0.5, 0.5), tall, unit),
            (
                "zoomed",
                (1920, 1080),
                zoom(2.0, 0.5, 0.5),
                wide,
                Rect::from_min_max(egui::pos2(0.25, 0.25), egui::pos2(0.75, 0.75)),
            ),
            (
                "zoomed off centre",
                (640, 480),
                zoom(2.0, 0.3, 0.6),
                tall,
                Rect::from_min_max(egui::pos2(0.05, 0.35), egui::pos2(0.55, 0.85)),
            ),
        ];
        let in_tri = |p: egui::Pos2, [a, b, c]: [egui::Pos2; 3]| {
            let d = |u: egui::Pos2, v: egui::Pos2| (v - u).x * (p - u).y - (v - u).y * (p - u).x;
            let (d1, d2, d3) = (d(a, b), d(b, c), d(c, a));
            !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
        };
        let id = DeviceId::lan("cam-1");
        for (name, size, z, picture, uv) in cases {
            let mut input = idle_input(&id);
            input.texture = Some((tex, size));
            input.zoom = z;
            let shapes = painted_shapes(&input, false);
            let mesh = shapes
                .iter()
                .find_map(|s| match s {
                    egui::Shape::Mesh(m) if m.texture_id == tex => Some(m),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name}: no picture mesh"));
            let tris: Vec<[egui::Pos2; 3]> = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos))
                .collect();
            // Triangles whose corners are all opaque: the fill without its 1 px feather.
            let fill: Vec<[egui::Pos2; 3]> = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|t| t.iter().all(|&i| mesh.vertices[i as usize].color.a() > 0))
                .map(|t| [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos))
                .collect();
            let covered = |p: egui::Pos2| tris.iter().any(|&t| in_tri(p, t));
            // Inside the rounded tile and the picture (the feather reaches out half a point).
            for v in &mesh.vertices {
                assert!(
                    inside_rounded(tile.expand(0.5), r + 0.5, v.pos),
                    "{name}: {:?} is outside the rounded tile",
                    v.pos
                );
                assert!(
                    picture.expand(0.51).contains(v.pos),
                    "{name}: {:?} is outside the picture {picture:?}",
                    v.pos
                );
            }
            // The tile corners stay bare.
            for c in [
                tile.left_top() + egui::vec2(1.0, 1.0),
                tile.right_top() + egui::vec2(-1.0, 1.0),
                tile.left_bottom() + egui::vec2(1.0, -1.0),
                tile.right_bottom() + egui::vec2(-1.0, -1.0),
            ] {
                assert!(!covered(c), "{name}: the corner {c:?} is painted");
            }
            // Everything one point in from the edges is painted, and the area adds up.
            let (mut want, mut misses) = (0.0, Vec::new());
            let step = 0.5;
            let mut y = picture.top() + step / 2.0;
            while y < picture.bottom() {
                let mut x = picture.left() + step / 2.0;
                while x < picture.right() {
                    let p = egui::pos2(x, y);
                    if inside_rounded(tile, r, p) {
                        want += step * step;
                        if picture.shrink(1.0).contains(p)
                            && inside_rounded(tile.shrink(1.0), r - 1.0, p)
                            && !fill.iter().any(|&t| in_tri(p, t))
                        {
                            misses.push(p);
                        }
                    }
                    x += step;
                }
                y += step;
            }
            assert!(misses.is_empty(), "{name}: bare inside: {:?}", &misses[..1]);
            let area: f32 = fill
                .iter()
                .map(|&[a, b, c]| ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0)
                .sum();
            assert!(
                area > want * 0.97 && area <= want * 1.001,
                "{name}: painted {area:.0} of {want:.0}"
            );
            // Every vertex shows the frame point under it, so the picture corners carry the
            // corners of the shown part of the frame.
            for v in &mesh.vertices {
                let t = (v.pos - picture.min) / picture.size();
                let expect = uv.min + t * uv.size();
                assert!(
                    (v.uv - expect).length() < 2e-3,
                    "{name}: {:?} has uv {:?}, not {expect:?}",
                    v.pos,
                    v.uv
                );
            }
        }
    }

    #[test]
    fn the_hover_action_bar_is_inset_by_the_padding_and_clear_of_the_rounded_corner() {
        let tile = Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(420.0, 300.0));
        let bar = actions_rect(tile, egui::vec2(220.0, 32.0));
        let pad = ACTIONS_INSET;
        assert!(
            pad >= space::SM,
            "the bar keeps at least {} px from the edges",
            space::SM
        );
        assert!(
            tile.shrink(pad).contains_rect(bar),
            "{bar:?} sits inside {tile:?} by {pad} px"
        );
        assert_eq!(
            bar.right(),
            tile.right() - pad,
            "right-aligned at the padding"
        );
        assert_eq!(bar.top(), tile.top() + pad, "top at the padding");
        // Every point on the bar's rounded outline is inside the tile's rounded outline.
        let r = f32::from(ACTIONS_RADIUS);
        for i in 0..=16 {
            let a = std::f32::consts::FRAC_PI_2 * i as f32 / 16.0;
            let (dx, dy) = (a.cos() * r, a.sin() * r);
            for (c, sx, sy) in [
                (bar.left_top() + egui::vec2(r, r), -1.0, -1.0),
                (bar.right_top() + egui::vec2(-r, r), 1.0, -1.0),
                (bar.left_bottom() + egui::vec2(r, -r), -1.0, 1.0),
                (bar.right_bottom() + egui::vec2(-r, -r), 1.0, 1.0),
            ] {
                let p = c + egui::vec2(sx * dx, sy * dy);
                assert!(
                    inside_rounded(tile, f32::from(radius::TILE), p),
                    "{p:?} of the bar pokes out of the tile's rounded corner"
                );
            }
        }
    }

    #[test]
    fn the_hover_actions_pin_flag_is_per_camera() {
        let ctx = egui::Context::default();
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        assert!(!actions_pinned(&ctx, &a));
        set_actions_pinned(&ctx, &a, true);
        assert!(actions_pinned(&ctx, &a));
        assert!(!actions_pinned(&ctx, &b));
        set_actions_pinned(&ctx, &a, false);
        assert!(!actions_pinned(&ctx, &a));
    }

    #[test]
    fn only_the_speaker_blocks_the_scroll_zoom() {
        let ctx = egui::Context::default();
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let r = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(20.0, 20.0));
        let (on, off) = (egui::pos2(20.0, 20.0), egui::pos2(50.0, 20.0));
        assert!(!over_volume(&ctx, &a, Some(on)));
        set_volume_rect(&ctx, &a, Some(r));
        assert!(over_volume(&ctx, &a, Some(on)));
        assert!(!over_volume(&ctx, &a, Some(off)));
        assert!(!over_volume(&ctx, &a, None));
        assert!(!over_volume(&ctx, &b, Some(on)));
        set_volume_rect(&ctx, &a, None);
        assert!(!over_volume(&ctx, &a, Some(on)));
    }

    #[test]
    fn an_unknown_pin_state_is_read_again_after_a_while_or_once_forgotten() {
        let ctx = egui::Context::default();
        let at = |t: f64| {
            crate::ui::theme::run_headless(
                &ctx,
                egui::RawInput {
                    time: Some(t),
                    ..Default::default()
                },
                |_| {},
            );
        };
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        at(1.0);
        assert!(read_due(&ctx, &a, 0));
        assert!(!read_due(&ctx, &a, 0));
        assert!(read_due(&ctx, &b, 0));
        at(1.0 + PIN_READ_RETRY - 1.0);
        assert!(!read_due(&ctx, &a, 0));
        // The camera's quick state was forgotten: read now.
        assert!(read_due(&ctx, &a, 1));
        assert!(!read_due(&ctx, &a, 1));
        at(1.0 + 2.0 * PIN_READ_RETRY);
        assert!(read_due(&ctx, &a, 1));
    }

    #[test]
    fn a_muted_or_silent_speaker_has_no_badge() {
        use crate::ui::audio::SpeakerButton as B;
        assert_eq!(Speaker::of(B::Hidden), Speaker::Off);
        assert_eq!(Speaker::of(B::Unmute), Speaker::Off);
        assert_eq!(Speaker::of(B::Mute), Speaker::On);
        assert_eq!(Speaker::of(B::Failed), Speaker::Failed);
    }

    #[test]
    fn badge_layout_wraps_inside_a_narrow_tile() {
        let origin = egui::pos2(8.0, 40.0);
        let (rects, bottom) = layout_badges(&[60.0, 90.0, 60.0], origin, 200.0);
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].min, origin);
        assert!(
            rects[1].min.x > rects[0].max.x,
            "the second one sits beside the first"
        );
        assert_eq!(rects[2].min.x, origin.x, "the third wraps onto a new line");
        assert!(rects[2].min.y > rects[0].max.y);
        assert!(rects.iter().all(|r| r.max.x <= 200.0));
        assert_eq!(bottom, rects[2].max.y);
        let (none, edge) = layout_badges(&[], origin, 200.0);
        assert!(none.is_empty());
        assert_eq!(edge, origin.y);
    }

    #[test]
    fn a_wide_badge_alone_is_never_dropped_or_moved() {
        let origin = egui::pos2(8.0, 40.0);
        let (rects, _) = layout_badges(&[400.0], origin, 100.0);
        assert_eq!(rects[0].min, origin);
    }

    #[test]
    fn the_tile_draws_its_badges_without_the_pointer_on_it() {
        let id = DeviceId::lan("cam-1");
        let mut input = idle_input(&id);
        input.speaker = Speaker::Failed;
        input.recording = Some(std::time::Duration::from_secs(3));
        input.talking = Some(crate::talk::TalkPhase::Connecting);
        input.siren_on = true;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut pw = String::new();
        // The note says PTZ went missing, so the tile must have seen it first (UX-27).
        let with_ptz = Capabilities {
            ptz: Some(camdeck_core::caps::PtzCaps::default()),
            ..Capabilities::default()
        };
        input.caps = Some(&with_ptz);
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(220.0, 130.0));
            show(ui, rect, &input, &mut pw, false, |_| {});
        });
        input.caps = None;
        input.ptz_probe_failed = true;
        let mut bottoms = Vec::new();
        for hovered in [false, true] {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                let size = egui::vec2(220.0, 130.0);
                let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), size);
                let (msgs, bottom) = show(ui, rect, &input, &mut pw, hovered, |_| {});
                assert!(msgs.is_empty(), "drawing badges asks for nothing");
                assert!(bottom > rect.min.y + size::TILE_BAR_H, "below the name bar");
                bottoms.push(bottom);
            });
        }
        assert!(
            bottoms[1] > bottoms[0],
            "the PTZ hint shown on hover pushes the stack down: {bottoms:?}"
        );
    }

    /// The detection badge stacks under the record and siren badges instead of covering them.
    #[test]
    fn the_stack_bottom_clears_the_badge_rows_when_there_are_none() {
        let id = DeviceId::lan("cam-1");
        let input = idle_input(&id);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut pw = String::new();
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(220.0, 130.0));
            let (_, bottom) = show(ui, rect, &input, &mut pw, false, |_| {});
            assert_eq!(
                bottom,
                size::TILE_BAR_H,
                "no badges: stack starts under the bar"
            );
        });
    }

    #[test]
    fn debug_text_shows_path_codec_and_size() {
        let caps = Capabilities {
            live: Some(LiveCaps {
                streams: vec![StreamInfo {
                    id: StreamId::Main,
                    codec: Some(Codec::H265),
                    width: Some(2560),
                    height: Some(1440),
                }],
            }),
            ..Capabilities::default()
        };
        let v = view(StateKind::Live);
        assert_eq!(
            debug_text(Some(&v), Some(&caps), Some((2560, 1440))),
            "HW H265 Main 2560x1440"
        );
        assert_eq!(debug_text(None, None, None), "- - - -");
    }

    #[test]
    fn debug_text_names_the_gpu_or_says_why_the_cpu_decodes() {
        let on_gpu = TileView {
            decoder: Some(DecoderInfo::Gpu {
                adapter: "NVIDIA GeForce RTX 3060".into(),
                adapter_fallback: false,
            }),
            ..view(StateKind::Live)
        };
        assert_eq!(
            debug_text(Some(&on_gpu), None, Some((1920, 1080))),
            "HW NVIDIA GeForce RTX 3060 - Main 1920x1080"
        );
        let unnamed = TileView {
            decoder: Some(DecoderInfo::Gpu {
                adapter: String::new(),
                adapter_fallback: false,
            }),
            ..view(StateKind::Live)
        };
        assert_eq!(decoder_text(Some(&unnamed)), "HW");
        let on_cpu = |reason| TileView {
            decoder: Some(DecoderInfo::Cpu(reason)),
            path: Some(DecodePath::Cpu),
            ..view(StateKind::Live)
        };
        for (reason, short) in [
            (CpuReason::ModeCpu, "set to CPU"),
            (CpuReason::EnvOverride, "CAMDECK_DECODE"),
            (CpuReason::NoHardwareGpu, "no GPU"),
            (CpuReason::SoftwareAdapter, "software GPU"),
            (
                CpuReason::Unsupported {
                    codec: Codec::H265,
                    profile: Profile::HevcMain10,
                },
                "unsupported",
            ),
            (CpuReason::OpenFailed("0x80004005".into()), "open failed"),
            (CpuReason::NoFirstFrame, "no frame"),
            (CpuReason::DeviceLost, "device lost"),
        ] {
            assert_eq!(
                debug_text(Some(&on_cpu(reason)), None, None),
                format!("CPU ({short}) - Main -"),
            );
        }
    }

    fn hinted(state: StateKind, hint: Hint) -> TileView {
        TileView {
            hint: Some(hint),
            ..view(state)
        }
    }

    #[test]
    fn source_badge_follows_provider() {
        assert_eq!(Source::of(&ProviderId::lan()), Source::Lan);
        assert_eq!(Source::of(&ProviderId::bridge("ezviz")), Source::Cloud);
        for (lang, lan, cloud) in [(Lang::En, "LAN", "Cloud"), (Lang::Vi, "LAN", "Đám mây")] {
            i18n::set_lang(lang);
            assert_eq!(Source::Lan.label(), lan);
            assert_eq!(Source::Cloud.label(), cloud);
        }
    }

    #[test]
    fn the_source_chip_knows_its_source_whatever_the_language_says() {
        let id = DeviceId::lan("cam-1");
        for lang in [Lang::En, Lang::Vi] {
            i18n::set_lang(lang);
            let mut input = idle_input(&id);
            input.source = Source::Cloud;
            let kinds: Vec<_> = header_chips(&input).iter().map(|c| c.kind).collect();
            assert!(kinds.contains(&ChipKind::Source(Source::Cloud)), "{lang:?}");
        }
    }

    #[test]
    fn status_tone_per_state() {
        assert_eq!(status_tone(None), Tone::Offline);
        assert_eq!(status_tone(Some(&view(StateKind::Live))), Tone::Online);
        assert_eq!(
            status_tone(Some(&view(StateKind::Refreshing))),
            Tone::Online
        );
        assert_eq!(status_tone(Some(&view(StateKind::Opening))), Tone::Busy);
        assert_eq!(
            status_tone(Some(&view(StateKind::Reconnecting))),
            Tone::Busy
        );
        assert_eq!(
            status_tone(Some(&view(StateKind::AuthFailed))),
            Tone::Danger
        );
        assert_eq!(
            status_tone(Some(&view(StateKind::ProviderUnavailable))),
            Tone::Danger
        );
        assert_eq!(status_tone(Some(&view(StateKind::Paused))), Tone::Offline);
        assert_eq!(status_tone(Some(&view(StateKind::Closed))), Tone::Offline);
    }

    #[test]
    fn live_without_hint_has_no_card() {
        assert_eq!(overlay_for(&view(StateKind::Live)), None);
    }

    #[test]
    fn live_not_supported_offers_adding_a_lan_camera() {
        let o = overlay_for(&hinted(StateKind::Closed, Hint::LiveNotSupported)).expect("card");
        assert_eq!(o.tone, Tone::Info);
        assert_eq!(o.icon, Icon::CloudOff);
        assert_eq!(
            o.title,
            i18n::tile_text(&hinted(StateKind::Closed, Hint::LiveNotSupported))
        );
        assert_eq!(o.actions.first(), Some(&TileAction::AddCamera));
        let id = DeviceId::lan("cam-1");
        assert!(matches!(TileAction::AddCamera.msg(&id), Msg::OpenAddCamera));
    }

    #[test]
    fn provider_unavailable_opens_bridges_then_retries() {
        let o = overlay_for(&view(StateKind::ProviderUnavailable)).expect("card");
        assert_eq!(o.actions, vec![TileAction::OpenBridges, TileAction::Retry]);
        let o = overlay_for(&hinted(
            StateKind::ProviderUnavailable,
            Hint::ProviderUnavailable,
        ))
        .expect("card");
        assert_eq!(o.actions, vec![TileAction::OpenBridges, TileAction::Retry]);
        let id = DeviceId::lan("cam-1");
        assert!(matches!(TileAction::OpenBridges.msg(&id), Msg::OpenBridges));
        assert!(matches!(TileAction::Retry.msg(&id), Msg::Retry(d) if d == id));
    }

    fn retrying(hint: Hint, attempt: u32, at: std::time::Instant) -> TileView {
        TileView {
            retry: Some(camdeck_media::path::Retry { attempt, at }),
            ..hinted(StateKind::Reconnecting, hint)
        }
    }

    #[test]
    fn a_pending_retry_counts_down_and_offers_retry_now() {
        let now = std::time::Instant::now();
        for hint in [
            Hint::Retrying(Reason::Offline),
            Hint::Unreachable(Reason::Offline),
        ] {
            let v = retrying(hint, 4, now + Duration::from_millis(14_200));
            let o = overlay_for(&v).expect("card");
            assert_eq!(o.actions, vec![TileAction::RetryNow], "{hint:?}");
            assert_eq!(
                retry_countdown(&v, now),
                Some(RetryCountdown {
                    secs: 15,
                    attempt: 4
                }),
                "seconds round up"
            );
            let id = DeviceId::lan("cam-1");
            assert!(matches!(TileAction::RetryNow.msg(&id), Msg::Retry(d) if d == id));
        }
        let v = retrying(Hint::Retrying(Reason::Offline), 1, now);
        assert_eq!(
            retry_countdown(&v, now + Duration::from_secs(3)).map(|c| c.secs),
            Some(1)
        );
    }

    #[test]
    fn no_countdown_while_waking_or_when_the_user_must_act() {
        let now = std::time::Instant::now();
        let at = now + Duration::from_secs(5);
        let waking = retrying(Hint::Waking, 1, at);
        assert_eq!(retry_countdown(&waking, now), None);
        assert!(overlay_for(&waking).expect("card").actions.is_empty());
        for state in [
            StateKind::AuthFailed,
            StateKind::ProviderUnavailable,
            StateKind::Closed,
        ] {
            let v = TileView {
                retry: Some(camdeck_media::path::Retry { attempt: 1, at }),
                ..view(state)
            };
            assert_eq!(retry_countdown(&v, now), None, "{state:?}");
            assert!(
                !overlay_for(&v)
                    .expect("card")
                    .actions
                    .contains(&TileAction::RetryNow)
            );
        }
        assert_eq!(retry_countdown(&view(StateKind::Reconnecting), now), None);
    }

    #[test]
    fn secret_store_card_asks_for_password_and_retry() {
        let o = overlay_for(&view(StateKind::SecretStoreUnavailable)).expect("card");
        assert!(o.password);
        assert_eq!(o.actions, vec![TileAction::Retry]);
        let o = overlay_for(&view(StateKind::AuthFailed)).expect("card");
        assert!(!o.password, "a wrong password is fixed in the camera form");
        assert_eq!(o.icon, Icon::Lock);
        assert_eq!(o.actions, vec![TileAction::Retry]);
    }

    #[test]
    fn image_encryption_and_closed_offer_retry() {
        let o = overlay_for(&hinted(StateKind::AuthFailed, Hint::ImageEncryption)).expect("card");
        assert_eq!(o.icon, Icon::Lock);
        assert_eq!(o.actions, vec![TileAction::Retry]);
        let o = overlay_for(&view(StateKind::Closed)).expect("card");
        assert_eq!(o.actions, vec![TileAction::Retry]);
    }

    #[test]
    fn a_camera_the_cloud_lists_offline_shows_offline_with_retry_and_no_spinner() {
        for v in [
            view(StateKind::DeviceOffline),
            hinted(StateKind::DeviceOffline, Hint::DeviceOffline),
        ] {
            let o = overlay_for(&v).expect("card");
            assert_eq!(o.title, i18n::t(i18n::Key::TileReasonOffline));
            assert_eq!(o.tone, Tone::Offline);
            assert_eq!(o.icon, Icon::CloudOff);
            assert_eq!(o.detail, Some(i18n::t(i18n::Key::TileDeviceOfflineDetail)));
            assert!(!o.busy && !o.waking);
            assert_eq!(o.actions, vec![TileAction::Retry]);
            assert_eq!(TileState::of(Some(&v), false), TileState::Offline);
            assert_eq!(status_tone(Some(&v)), Tone::Offline);
        }
    }

    #[test]
    fn connecting_states_spin_without_actions() {
        for s in [
            StateKind::Opening,
            StateKind::Reconnecting,
            StateKind::DeviceLost,
        ] {
            let o = overlay_for(&view(s)).expect("card");
            assert!(o.busy, "{s:?}");
            assert!(o.actions.is_empty(), "{s:?}");
        }
    }

    #[test]
    fn a_failing_tile_says_why_while_it_retries() {
        let v = hinted(StateKind::Reconnecting, Hint::Retrying(Reason::Cloud));
        let o = overlay_for(&v).expect("card");
        assert_eq!(o.title, i18n::reason(Reason::Cloud));
        assert!(o.busy);
        assert!(o.actions.is_empty());
    }

    #[test]
    fn a_waking_camera_is_connecting_not_a_failure() {
        for s in [StateKind::Opening, StateKind::Reconnecting] {
            let o = overlay_for(&hinted(s, Hint::Waking)).expect("card");
            assert_eq!(o.title, i18n::t(i18n::Key::TileWaking), "{s:?}");
            assert_eq!(o.detail, Some(i18n::t(i18n::Key::TileWakingDetail)));
            assert!(o.busy, "{s:?}");
            assert!(o.actions.is_empty(), "{s:?}");
            assert_ne!(o.title, i18n::t(i18n::Key::TileCantConnect));
        }
    }

    #[test]
    fn a_tile_that_gave_up_offers_retry() {
        let v = hinted(StateKind::Reconnecting, Hint::Unreachable(Reason::Offline));
        let o = overlay_for(&v).expect("card");
        assert_eq!(o.title, i18n::t(i18n::Key::TileCantConnect));
        assert_eq!(o.detail, Some(i18n::reason(Reason::Offline)));
        assert!(!o.busy);
        assert_eq!(o.actions, vec![TileAction::Retry]);
        // The slow retry opening again spins with the old reason.
        let o = overlay_for(&hinted(
            StateKind::Opening,
            Hint::Unreachable(Reason::Offline),
        ))
        .expect("card");
        assert!(o.busy);
        assert!(o.actions.is_empty());
    }

    #[test]
    fn a_stale_reason_does_not_change_other_states() {
        let v = hinted(StateKind::Live, Hint::Retrying(Reason::Stream));
        assert_eq!(overlay_for(&v), None);
        let v = hinted(StateKind::Closed, Hint::Unreachable(Reason::Stream));
        assert_eq!(overlay_for(&v), overlay_for(&view(StateKind::Closed)));
    }

    #[test]
    fn ffmpeg_missing_has_no_button_that_cannot_help() {
        let o = overlay_for(&hinted(StateKind::Closed, Hint::FfmpegMissing)).expect("card");
        assert_eq!(o.tone, Tone::Danger);
        assert!(!o.actions.contains(&TileAction::AddCamera));
        assert_eq!(o.help, Some(ProjectLink::Documentation), "a way to fix it");
        let o = overlay_for(&hinted(StateKind::Closed, Hint::DeviceOffline)).expect("card");
        assert_eq!(o.help, None, "other cards link nowhere");
    }

    /// The resolution chip tells the height of the stream being played, not of the drawn picture.
    #[test]
    fn the_resolution_chip_follows_the_played_stream() {
        let id = DeviceId::lan("cam-1");
        let caps = Capabilities {
            live: Some(LiveCaps {
                streams: vec![StreamInfo {
                    id: StreamId::Sub,
                    codec: None,
                    width: Some(640),
                    height: Some(360),
                }],
            }),
            ..Capabilities::default()
        };
        let mut v = view(StateKind::Live);
        v.stream = StreamId::Sub;
        let mut input = idle_input(&id);
        input.view = Some(&v);
        input.caps = Some(&caps);
        let res = |i: &TileInput<'_>| {
            header_chips(i)
                .into_iter()
                .find(|c| c.kind == ChipKind::Resolution)
                .map(|c| c.text)
        };
        assert_eq!(res(&input).as_deref(), Some("360p"));
        input.caps = None;
        assert_eq!(res(&input), None, "an unknown size shows no chip");
    }

    #[test]
    fn outline_marks_selection_over_hover() {
        let p = theme::palette();
        let of =
            |sel, hov, alarm| outline(sel, hov, alarm).map(|(s, inset)| (s.color, s.width, inset));
        assert_eq!(of(false, false, false), None);
        assert_eq!(of(false, true, false), Some((p.border_strong, 1.0, 0.0)));
        assert_eq!(
            of(true, true, false),
            Some((p.accent, 3.0, 0.0)),
            "the selected tile gets the 3 px accent ring"
        );
    }

    #[test]
    fn the_alarm_border_keeps_the_edge_and_the_selection_moves_inside_it() {
        let p = theme::palette();
        let of = |sel, hov| outline(sel, hov, true).map(|(s, inset)| (s.color, s.width, inset));
        assert_eq!(
            of(false, true),
            None,
            "no hover hairline over the alarm border"
        );
        assert_eq!(
            of(true, false),
            Some((p.accent, 2.0, 3.0)),
            "2 px, 3 px in: both rings show"
        );
    }

    #[test]
    fn only_a_waking_camera_gets_the_moon_and_the_progress_bar() {
        let o = overlay_for(&hinted(StateKind::Opening, Hint::Waking)).expect("card");
        assert!(o.waking && o.busy);
        assert_eq!(o.icon, Icon::Moon);
        for s in [
            StateKind::Opening,
            StateKind::Reconnecting,
            StateKind::DeviceLost,
        ] {
            let o = overlay_for(&view(s)).expect("card");
            assert!(o.busy && !o.waking, "{s:?} spins");
        }
        assert!(!restarting_overlay().waking);
        assert!(!privacy_overlay().waking);
    }

    #[test]
    fn the_waking_bar_stays_on_its_track_and_moves() {
        let mut seen = Vec::new();
        for i in 0..32 {
            let (a, b) = waking_bar_span(f64::from(i) * 0.05);
            assert!(
                (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) && a <= b,
                "{a} {b}"
            );
            assert!(b - a <= 0.36 + f32::EPSILON);
            seen.push(a);
        }
        assert!(seen.iter().any(|&a| a > 0.5), "it crosses the track");
        assert_eq!(
            waking_bar_span(0.0),
            waking_bar_span(1.6),
            "one sweep every 1.6 s"
        );
    }

    #[test]
    fn the_waking_bar_repaints_ten_times_a_second_not_every_frame() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // A new context repaints at once for its first frames while it settles; later frames
        // show the bar's own pace.
        let mut delay = std::time::Duration::ZERO;
        for _ in 0..5 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| waking_bar(ui, 300.0));
            out.textures_delta.clear();
            delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert_eq!(delay, WAKING_REPAINT);
    }

    #[test]
    fn the_state_circle_is_40_px_and_26_px_on_a_small_tile() {
        assert_eq!(state_badge_size(false), (40.0, 22.0));
        assert_eq!(state_badge_size(true), (26.0, 15.0));
    }

    #[test]
    fn encryption_key_hint_offers_enter_verification_code_and_retry() {
        let v = hinted(StateKind::AuthFailed, Hint::EncryptionKey);
        let o = overlay_for(&v).expect("card");
        assert_eq!(o.tone, Tone::Danger);
        assert_eq!(o.icon, Icon::Lock);
        assert_eq!(o.title, i18n::tile_text(&v));
        assert_eq!(o.detail, Some(i18n::encryption_key_detail()));
        assert_eq!(
            o.actions,
            vec![TileAction::EnterVerificationCode, TileAction::Retry]
        );
        let id = DeviceId::bridge("ezviz", "C1");
        assert!(matches!(
            TileAction::EnterVerificationCode.msg(&id),
            Msg::OpenVerifyCode(d) if d == id
        ));
    }
}
