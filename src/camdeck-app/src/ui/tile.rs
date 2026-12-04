//! Owner: T21, V2 UI. UI: tile.
//!
//! One tile: the latest frame (or a quiet placeholder while there is none), the name bar
//! (status dot, name, LAN/Cloud badge), a state card with what went wrong and what to do,
//! the F3 debug overlay, the PTZ note, and the session-password field.

use eframe::egui::{self, Color32, Rect, Stroke};

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{DeviceId, ProviderId};
use camdeck_core::secret::SecretString;
use camdeck_media::path::{DecodePath, TileView};
use camdeck_media::session::{Hint, Reason, StateKind};

use super::icons::{self, Icon};
use super::theme::{self, Palette, color, radius, size, space, text};
use crate::i18n::{self, Key};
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
    /// The detection area to draw over the picture, while its overlay is on.
    pub detection_area: Option<&'a camdeck_core::area::DetectionArea>,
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
        match self {
            Source::Lan => "LAN",
            Source::Cloud => "Cloud",
        }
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
        StateKind::Paused | StateKind::Closed => Tone::Offline,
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
            StateKind::Closed => TileState::Offline,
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
    EnterVerificationCode,
    OpenBridges,
    AddCamera,
}

impl TileAction {
    pub fn label(self) -> &'static str {
        match self {
            TileAction::Retry => i18n::retry(),
            TileAction::EnterVerificationCode => i18n::enter_verification_code(),
            TileAction::OpenBridges => i18n::open_bridges(),
            TileAction::AddCamera => i18n::add_lan_camera(),
        }
    }

    pub fn msg(self, id: &DeviceId) -> Msg {
        match self {
            TileAction::Retry => Msg::Retry(id.clone()),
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
    /// The card spins instead of showing an icon.
    pub busy: bool,
    /// Ask for a session password.
    pub password: bool,
    /// Primary first.
    pub actions: Vec<TileAction>,
}

/// The card of a camera in privacy mode: nothing is wrong, nothing to do.
pub fn privacy_overlay() -> TileOverlay {
    TileOverlay {
        tone: Tone::Info,
        icon: Icon::EyeOff,
        title: i18n::privacy_on(),
        detail: None,
        busy: false,
        password: false,
        actions: Vec::new(),
    }
}

/// The card of a camera that is restarting: wait, it reconnects by itself.
pub fn restarting_overlay() -> TileOverlay {
    TileOverlay {
        tone: Tone::Info,
        icon: Icon::EyeOff,
        title: i18n::t(i18n::Key::TileRestarting),
        detail: None,
        busy: true,
        password: false,
        actions: Vec::new(),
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
        busy: false,
        password: needs_password(view),
        actions: Vec::new(),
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
            o.icon = Icon::CloudOff;
            o.detail = Some(i18n::t(i18n::Key::TileWakingDetail));
            o.busy = true;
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
    Some(o)
}

fn reason_icon(r: Reason) -> Icon {
    match r {
        Reason::Offline | Reason::Cloud => Icon::CloudOff,
        Reason::Stream | Reason::Kicked => Icon::Warning,
    }
}

pub fn ptz_hint(input: &TileInput<'_>) -> Option<String> {
    if let Some(brand) = &input.ptz_cloud {
        return Some(crate::i18n::ptz_via_cloud(brand));
    }
    input
        .ptz_probe_failed
        .then(|| crate::i18n::ptz_probe_failed().to_owned())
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

/// The F3 overlay text: decode path, codec of the playing stream, and frame size.
pub fn debug_text(
    view: Option<&TileView>,
    caps: Option<&Capabilities>,
    size: Option<(u32, u32)>,
) -> String {
    let path = match view.and_then(|v| v.path) {
        Some(DecodePath::Hw) => "HW",
        Some(DecodePath::Cpu) => "CPU",
        None => "-",
    };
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

/// `w`×`h` fitted inside `rect`, centred, keeping the aspect ratio.
pub fn fit(rect: Rect, w: u32, h: u32) -> Rect {
    if w == 0 || h == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / w as f32).min(rect.height() / h as f32);
    Rect::from_center_size(rect.center(), egui::vec2(w as f32, h as f32) * scale)
}

/// The tile outline: accent when selected, lighter when hovered.
pub fn outline(selected: bool, hovered: bool) -> Option<Stroke> {
    if selected {
        Some(Stroke::new(2.0, theme::dark().accent))
    } else if hovered {
        Some(Stroke::new(1.0, color::BORDER_STRONG))
    } else {
        None
    }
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
    let r = egui::CornerRadius::same(radius::SM);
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

/// A vertical black-to-clear gradient over `rect` (top dark when `down`).
fn scrim(painter: &egui::Painter, rect: Rect, dark: Color32, down: bool) {
    let mut mesh = egui::Mesh::default();
    let (top, bottom) = if down {
        (dark, color::TRANSPARENT)
    } else {
        (color::TRANSPARENT, dark)
    };
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i + 1, i + 3, i + 2);
    painter.add(egui::Shape::mesh(mesh));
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
    Record,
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

/// The badges of a tile, in a fixed order: recording, talking, speaker, siren.
pub fn badges(input: &TileInput<'_>) -> Vec<Badge> {
    let mut out = Vec::new();
    if let Some(elapsed) = input.recording {
        out.push(Badge {
            kind: BadgeKind::Record,
            label: Some(i18n::record_elapsed(elapsed)),
            tip: i18n::record_elapsed(elapsed),
        });
    }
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
        BadgeKind::Record | BadgeKind::Siren => (color::DANGER, color::DANGER_BG),
        BadgeKind::Talk => (theme::dark().accent, color::SCRIM),
        BadgeKind::Speaker => (color::TEXT, color::SCRIM),
        BadgeKind::SpeakerFailed => (color::WARNING, color::SCRIM),
    }
}

fn badge_icon(kind: BadgeKind) -> Option<Icon> {
    match kind {
        BadgeKind::Record => None,
        BadgeKind::Talk => Some(Icon::Mic),
        BadgeKind::Speaker => Some(Icon::Speaker),
        BadgeKind::SpeakerFailed => Some(Icon::Warning),
        BadgeKind::Siren => Some(Icon::Siren),
    }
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
    let top = rect.min.y + size::TILE_BAR_H + space::SM;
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
        .map(|(b, g)| {
            let icon = if b.kind == BadgeKind::Record {
                8.0
            } else {
                ICON
            };
            2.0 * PAD + icon + g.as_ref().map_or(0.0, |g| 4.0 + g.size().x)
        })
        .collect();
    let reserve = if input.zoom.is_zoomed() {
        ZOOM_RESERVE
    } else {
        0.0
    };
    let max_x = rect.max.x - space::SM - reserve;
    let (rects, bottom) = layout_badges(&widths, egui::pos2(rect.min.x + space::SM, top), max_x);
    for ((b, g), r) in list.iter().zip(galleys).zip(rects) {
        let (fg, bg) = badge_colors(b.kind);
        painter.rect_filled(r, egui::CornerRadius::same(radius::SM), bg);
        let mut x = r.min.x + PAD;
        match badge_icon(b.kind) {
            Some(icon) => {
                let ir = Rect::from_min_size(
                    egui::pos2(x, r.center().y - ICON / 2.0),
                    egui::vec2(ICON, ICON),
                );
                icons::paint(painter, ir, icon, fg);
                x += ICON;
            }
            None => {
                painter.circle_filled(egui::pos2(x + 4.0, r.center().y), 4.0, fg);
                x += 8.0;
            }
        }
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
    painter.rect_filled(r, egui::CornerRadius::same(radius::SM), bg);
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
    let r = egui::CornerRadius::same(radius::SM);
    painter.rect_filled(rect, r, color::BG_TILE);
    let picture = matches!(input.texture, Some((_, (w, h))) if w > 1 && h > 1);
    if let Some((tex, (w, h))) = input.texture.filter(|_| picture) {
        painter.image(
            tex,
            fit(rect, w, h),
            input.zoom.uv_rect(),
            color::IMAGE_TINT,
        );
        if let Some(area) = input.detection_area {
            super::detection_area::paint_overlay(&painter, fit(rect, w, h), input.zoom, area);
        }
    }
    over_picture(&painter);

    // Name bar: status dot, name, source badge. Always shown; it is how you tell tiles apart.
    let bar = Rect::from_min_size(rect.min, egui::vec2(rect.width(), size::TILE_BAR_H + 10.0));
    scrim(&painter, bar, color::SCRIM_SOFT, true);
    let mid = rect.min.y + size::TILE_BAR_H / 2.0;
    let tone = status_tone(input.view);
    let dot = egui::pos2(rect.min.x + space::MD, mid);
    painter.circle_filled(dot, 4.0, tone.color());
    let badge = input.source.label();
    let badge_w = painter
        .layout_no_wrap(badge.to_owned(), theme_font(text::CAPTION), color::TEXT)
        .size()
        .x
        + 12.0;
    let name_x = dot.x + space::SM + 2.0;
    let name_max = (rect.max.x - name_x - badge_w - space::SM - 132.0).max(24.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        input.name.to_owned(),
        theme_font(text::BODY),
        color::TEXT,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_max);
    let name = painter.layout_job(job);
    let name_w = name.size().x;
    painter.galley(
        egui::pos2(name_x, mid - name.size().y / 2.0),
        name,
        color::TEXT,
    );
    let badge_bg = match input.source {
        Source::Lan => color::BADGE_LAN_BG,
        Source::Cloud => color::BADGE_CLOUD_BG,
    };
    pill(
        &painter,
        egui::pos2(name_x + name_w + space::SM, mid - 9.0),
        badge,
        color::TEXT,
        badge_bg,
    );

    if let Some(o) = overlay_of(input) {
        msgs.extend(card(ui, rect, input, &o, password, picture));
    } else if !picture {
        // Live but no frame yet.
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            i18n::waiting_for_picture(),
            theme_font(text::BODY),
            color::TEXT_FAINT,
        );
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
    if let Some(text) = ptz_hint(input).filter(|_| hovered || input.selected) {
        let hint = pill(
            &painter,
            egui::pos2(rect.min.x + space::SM, badges_bottom + space::XS),
            &text,
            color::WARNING,
            color::SCRIM,
        );
        stack_bottom = hint.max.y;
    }

    if let Some(stroke) = outline(input.selected, hovered) {
        painter.rect_stroke(rect, r, stroke, egui::StrokeKind::Inside);
    }
    (msgs, stack_bottom)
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
        painter.rect_filled(rect, egui::CornerRadius::same(radius::SM), color::SCRIM);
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
            if o.busy {
                ui.add(
                    egui::Spinner::new()
                        .size(if compact { 18.0 } else { 24.0 })
                        .color(o.tone.color()),
                );
            } else if !compact {
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, o.icon, o.tone.color());
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(o.title)
                        .size(if compact { text::BODY } else { text::TITLE })
                        .color(color::TEXT)
                        .strong(),
                )
                .wrap(),
            );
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
                ui.horizontal(|ui| {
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
        });
    });
    msgs
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Codec, LiveCaps, StreamId, StreamInfo};
    use secrecy::ExposeSecret;

    use super::*;

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: Some(DecodePath::Hw),
            hint: None,
            stream: StreamId::Main,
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
    fn ptz_hint_only_when_the_probe_failed() {
        let id = DeviceId::lan("cam-1");
        let mut input = TileInput {
            id: &id,
            name: "Cam",
            view: None,
            texture: None,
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
            detection_area: None,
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
        assert_eq!(ptz_hint(&input), None);
        input.ptz_probe_failed = true;
        assert_eq!(ptz_hint(&input).as_deref(), Some("Không dò được PTZ"));
        input.ptz_cloud = Some("Fake".into());
        assert_eq!(ptz_hint(&input).as_deref(), Some("PTZ qua đám mây Fake"));
    }

    fn idle_input(id: &DeviceId) -> TileInput<'_> {
        TileInput {
            id,
            name: "Cam",
            view: None,
            texture: None,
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
            detection_area: None,
        }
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
            [
                BadgeKind::Record,
                BadgeKind::Talk,
                BadgeKind::Speaker,
                BadgeKind::Siren
            ]
        );
        let rec = &badges(&input)[0];
        assert_eq!(
            rec.label.as_deref(),
            Some(i18n::record_elapsed(std::time::Duration::from_secs(75)).as_str())
        );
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
        input.ptz_probe_failed = true;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut pw = String::new();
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
    fn fit_keeps_aspect() {
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let f = fit(r, 1600, 900);
        assert_eq!(f.size(), egui::vec2(400.0, 225.0));
        assert_eq!(f.center(), r.center());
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
        assert_eq!(Source::Lan.label(), "LAN");
        assert_eq!(Source::Cloud.label(), "Cloud");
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
    }

    #[test]
    fn outline_marks_selection_over_hover() {
        assert_eq!(outline(false, false), None);
        assert_eq!(
            outline(false, true).map(|s| s.color),
            Some(color::BORDER_STRONG)
        );
        assert_eq!(
            outline(true, true).map(|s| s.color),
            Some(theme::dark().accent)
        );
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
