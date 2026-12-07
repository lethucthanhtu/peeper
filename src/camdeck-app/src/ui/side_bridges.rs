//! The bridges and providers block of the sidebar, laid out like Beeper's account list: one row
//! per provider (LAN / ONVIF, then each enabled bridge) with a mark, the name, its link status
//! and its camera count. A click opens the provider's card in Settings > Accounts & bridges; a
//! right click or Shift+F10 offers Reconnect and Open settings. With the sidebar folded, the rail
//! shows each provider as its mark with a status dot.
//!
//! Everything shown comes from the existing bridge status model (the supervisor's
//! [`BridgeState`], the saved [`BridgeConfig`](camdeck_config::model::BridgeConfig) accounts and
//! the camera tiles); there are no new protocol fields.

use camdeck_bridge::host::supervisor::BridgeState;
use eframe::egui::{self, Sense, Stroke};

use super::TileSource;
use super::icons::{self, Icon};
use super::shell::{hover_fade, row_state, with_full_name};
use super::theme::{self, StatusTone, radius, size, space, text};
use super::tile::TileState;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// Height of one sidebar bridge row.
pub const ROW_H: f32 = 40.0;

/// The link status of a provider, as Beeper words an account's state. Always drawn as a colour
/// and a word, never colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Connected,
    Connecting,
    Error,
    SignedOut,
}

impl LinkStatus {
    pub fn tone(self) -> StatusTone {
        match self {
            Self::Connected => StatusTone::Good,
            Self::Connecting => StatusTone::Warn,
            Self::Error => StatusTone::Bad,
            Self::SignedOut => StatusTone::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            Self::Connected => Key::SideLinkConnected,
            Self::Connecting => Key::SideLinkConnecting,
            Self::Error => Key::SideLinkError,
            Self::SignedOut => Key::SideLinkSignedOut,
        })
    }
}

/// The link status of a bridge from its supervisor state (`None`: not running) and whether it
/// signs in to an account and has one. A failed bridge reads Error even without an account, so a
/// broken install is never hidden behind "Signed out".
pub fn bridge_status(s: Option<BridgeState>, needs_account: bool, has_account: bool) -> LinkStatus {
    match s {
        Some(BridgeState::Crashed | BridgeState::Incompatible | BridgeState::Disabled) => {
            LinkStatus::Error
        }
        _ if needs_account && !has_account => LinkStatus::SignedOut,
        Some(BridgeState::Running) => LinkStatus::Connected,
        _ => LinkStatus::Connecting,
    }
}

/// What the sidebar needs from an installed bridge's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeInfo {
    pub id: String,
    pub name: String,
    /// The bridge signs in to a vendor account (its manifest has a login flow).
    pub needs_account: bool,
}

/// Which provider a row stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SideKey {
    Lan,
    Bridge(String),
}

/// One provider row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideBridge {
    pub key: SideKey,
    pub name: String,
    pub status: LinkStatus,
    pub cameras: usize,
}

impl SideBridge {
    /// The screen-reader name and hover text: "EZVIZ, Connected, 3 cameras".
    pub fn a11y(&self) -> String {
        i18n::side_bridge_a11y(&self.name, self.status.label(), self.cameras)
    }

    /// The message a click (or Open settings) sends: the bridge's own card, or the page itself
    /// for LAN, which has no card.
    pub fn open_msg(&self) -> Msg {
        match &self.key {
            SideKey::Lan => Msg::OpenBridges,
            SideKey::Bridge(id) => Msg::OpenBridge(id.clone()),
        }
    }
}

/// The rows to show: LAN / ONVIF first when there are LAN cameras, then every enabled bridge in
/// config order. `lookup` is the supervisor's state of a bridge; `info` names the installed
/// bridges (a bridge that is not installed keeps its id as its name).
pub fn collect(
    state: &AppState,
    tiles: &dyn TileSource,
    lookup: &dyn Fn(&str) -> Option<BridgeState>,
    info: &[BridgeInfo],
) -> Vec<SideBridge> {
    let mut out = Vec::new();
    let lan: Vec<TileState> = state
        .cameras
        .iter()
        .filter(|c| c.provider.is_lan())
        .map(|c| row_state(state, tiles, &c.id))
        .collect();
    if !lan.is_empty() {
        out.push(SideBridge {
            key: SideKey::Lan,
            name: i18n::t(Key::SideLanName).to_owned(),
            status: lan_status(&lan),
            cameras: lan.len(),
        });
    }
    for (id, cfg) in state.settings.bridges.iter().filter(|(_, c)| c.enabled) {
        let found = info.iter().find(|i| i.id == *id);
        let cameras = state
            .cameras
            .iter()
            .filter(|c| c.provider.bridge_id().is_some_and(|b| b.as_str() == id))
            .count();
        out.push(SideBridge {
            key: SideKey::Bridge(id.clone()),
            name: found.map_or_else(|| id.clone(), |i| i.name.clone()),
            status: bridge_status(
                lookup(id),
                found.is_some_and(|i| i.needs_account),
                !cfg.accounts.is_empty(),
            ),
            cameras,
        });
    }
    out
}

/// LAN has no process of its own: it is connected while any LAN camera plays, connecting while
/// one comes up, and an error when every one has failed or gone offline.
fn lan_status(states: &[TileState]) -> LinkStatus {
    if states
        .iter()
        .any(|s| matches!(s, TileState::Live | TileState::Alarm | TileState::Paused))
    {
        LinkStatus::Connected
    } else if states
        .iter()
        .any(|s| matches!(s, TileState::Connecting | TileState::Waking))
    {
        LinkStatus::Connecting
    } else {
        LinkStatus::Error
    }
}

/// What Reconnect sends: a bridge restart (which also clears its backoff), or for LAN a retry of
/// each LAN camera that failed or went offline.
pub fn reconnect_msgs(state: &AppState, tiles: &dyn TileSource, key: &SideKey) -> Vec<Msg> {
    match key {
        SideKey::Bridge(id) => vec![Msg::BridgeRetry(id.clone())],
        SideKey::Lan => state
            .cameras
            .iter()
            .filter(|c| c.provider.is_lan())
            .filter(|c| {
                matches!(
                    row_state(state, tiles, &c.id),
                    TileState::Failed | TileState::Offline
                )
            })
            .map(|c| Msg::Retry(c.id.clone()))
            .collect(),
    }
}

/// The sidebar rows, one Tab stop each. Returns the messages they sent.
pub fn rows(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    bridges: &[SideBridge],
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = space::XS;
    for b in bridges {
        let resp = row(ui, b);
        menu(ui, state, tiles, b, &resp, &mut msgs);
        if resp.clicked() {
            msgs.push(b.open_msg());
        }
    }
    ui.spacing_mut().item_spacing.y = spacing;
    msgs
}

/// The folded-sidebar version for the rail: a square button per provider with its mark and a
/// status dot; the name, status and count are in the tooltip and the screen-reader name.
pub fn rail_buttons(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    bridges: &[SideBridge],
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    for b in bridges {
        let resp = rail_button(ui, b);
        menu(ui, state, tiles, b, &resp, &mut msgs);
        if resp.clicked() {
            msgs.push(b.open_msg());
        }
    }
    msgs
}

/// The right-click (or Shift+F10) menu of a provider: Reconnect and Open settings.
fn menu(
    ui: &egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    b: &SideBridge,
    resp: &egui::Response,
    msgs: &mut Vec<Msg>,
) {
    let ctx = ui.ctx();
    let id = egui::Popup::default_response_id(resp);
    let keyboard =
        resp.has_focus() && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F10));
    if keyboard {
        egui::Popup::open_id(ctx, id);
    }
    let mut popup = egui::Popup::context_menu(resp);
    // Opened from the keyboard there is no click point; hang the menu off the row instead.
    if egui::Popup::position_of_id(ctx, id).is_none() {
        popup = popup.anchor(resp.rect);
    }
    super::menu::list(popup, ctx, ("camdeck.side.bridge", &b.key), |ui| {
        if super::menu::action(ui, Icon::Refresh, i18n::t(Key::SideBridgeReconnect)).clicked() {
            msgs.extend(reconnect_msgs(state, tiles, &b.key));
        }
        if super::menu::action(ui, Icon::Gear, i18n::t(Key::SideBridgeOpenSettings)).clicked() {
            msgs.push(b.open_msg());
        }
    });
}

/// The provider's mark: the first letter of its name on a soft square (no vendor logos ship
/// with Peeper), or the video icon for LAN.
fn paint_mark(p: &egui::Painter, center: egui::Pos2, side: f32, b: &SideBridge, fg: egui::Color32) {
    let pal = theme::palette();
    let rect = egui::Rect::from_center_size(center, egui::vec2(side, side));
    p.rect_filled(rect, egui::CornerRadius::same(radius::MD), pal.bg_hover);
    match b.key {
        SideKey::Lan => icons::paint(p, rect.shrink(side * 0.22), Icon::Video, fg),
        SideKey::Bridge(_) => {
            let letter: String = b
                .name
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            p.text(
                center,
                egui::Align2::CENTER_CENTER,
                letter,
                theme::font_semibold(side * 0.5),
                fg,
            );
        }
    }
    // The status dot sits on the mark's corner, ringed in the panel colour so it reads on both
    // themes.
    let dot = rect.right_bottom() - egui::vec2(2.0, 2.0);
    p.circle_filled(dot, 5.5, pal.bg_panel);
    p.circle_filled(dot, 4.0, b.status.tone().color());
}

fn row(ui: &mut egui::Ui, b: &SideBridge) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::click());
    let a11y = b.a11y();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let hover = hover_fade(ui, resp.id, resp.hovered());
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::CONTROL);
    if hover > 0.0 {
        p.rect_filled(rect, r, pal.bg_hover.gamma_multiply(hover));
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
    paint_mark(
        p,
        egui::pos2(rect.left() + 18.0, rect.center().y),
        24.0,
        b,
        pal.text,
    );
    let left = rect.left() + 38.0;
    let right = rect.right() - space::SM;
    let mut job = egui::text::LayoutJob::single_section(
        b.name.clone(),
        egui::TextFormat::simple(theme::font(text::BODY_SM), pal.text),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(0.0));
    let galley = p.layout_job(job);
    let elided = galley.elided;
    let name_y = rect.top() + 13.0;
    p.galley(
        egui::pos2(left, name_y - galley.size().y / 2.0),
        galley,
        pal.text,
    );
    // Status as a word next to its colour, then the camera count.
    let caption = format!(
        "{} · {}",
        b.status.label(),
        i18n::side_bridge_cameras(b.cameras)
    );
    let mut job = egui::text::LayoutJob::single_section(
        caption,
        egui::TextFormat::simple(theme::font(text::CAPTION), pal.text_muted),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(0.0));
    let galley = p.layout_job(job);
    let cap_elided = galley.elided;
    p.galley(
        egui::pos2(left, rect.top() + 29.0 - galley.size().y / 2.0),
        galley,
        pal.text_muted,
    );
    resp.on_hover_text(with_full_name(&b.name, elided || cap_elided, a11y))
}

fn rail_button(ui: &mut egui::Ui, b: &SideBridge) -> egui::Response {
    let side = size::RAIL_BUTTON;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let a11y = b.a11y();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    let resp = resp.on_hover_text(&a11y);
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::CONTROL);
        if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(2.0, pal.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        paint_mark(p, rect.center(), 26.0, b, fg);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_bridge_reads_error_before_signed_out() {
        for s in [
            BridgeState::Crashed,
            BridgeState::Incompatible,
            BridgeState::Disabled,
        ] {
            assert_eq!(bridge_status(Some(s), true, false), LinkStatus::Error);
        }
    }

    #[test]
    fn a_bridge_without_its_account_reads_signed_out() {
        assert_eq!(
            bridge_status(Some(BridgeState::Running), true, false),
            LinkStatus::SignedOut
        );
        assert_eq!(bridge_status(None, true, false), LinkStatus::SignedOut);
    }

    #[test]
    fn running_is_connected_and_anything_else_is_connecting() {
        assert_eq!(
            bridge_status(Some(BridgeState::Running), true, true),
            LinkStatus::Connected
        );
        assert_eq!(
            bridge_status(Some(BridgeState::Running), false, false),
            LinkStatus::Connected
        );
        assert_eq!(
            bridge_status(Some(BridgeState::Starting), true, true),
            LinkStatus::Connecting
        );
        assert_eq!(
            bridge_status(
                Some(BridgeState::Backoff(std::time::Duration::from_secs(4))),
                true,
                true
            ),
            LinkStatus::Connecting
        );
        assert_eq!(bridge_status(None, false, false), LinkStatus::Connecting);
    }

    #[test]
    fn every_status_has_its_own_tone_and_word() {
        let all = [
            LinkStatus::Connected,
            LinkStatus::Connecting,
            LinkStatus::Error,
            LinkStatus::SignedOut,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.tone(), b.tone());
                assert_ne!(a.label(), b.label());
            }
        }
    }

    #[test]
    fn lan_is_connected_while_any_camera_plays() {
        use TileState::*;
        assert_eq!(lan_status(&[Failed, Live]), LinkStatus::Connected);
        assert_eq!(lan_status(&[Offline, Connecting]), LinkStatus::Connecting);
        assert_eq!(lan_status(&[Failed, Offline]), LinkStatus::Error);
    }
}
