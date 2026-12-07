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
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;
use eframe::egui::{self, Sense, Stroke};

use super::TileSource;
use super::icons::{self, Icon};
use super::shell::{hover_fade, with_full_name};
use super::theme::{self, StatusTone, radius, size, space, text};
use super::tile;
use super::tile::TileState;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use camdeck_core::ids::DeviceId;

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
    /// The supervisor gave up after repeated crashes (the card's "Disabled after repeated
    /// errors").
    Disabled,
    /// The bridge is enabled in the settings but its program is not installed.
    NotInstalled,
    /// LAN only: no LAN camera is playing or trying to, because each is paused or closed.
    Idle,
}

impl LinkStatus {
    pub fn tone(self) -> StatusTone {
        match self {
            Self::Connected => StatusTone::Good,
            Self::Connecting => StatusTone::Warn,
            Self::Error | Self::NotInstalled => StatusTone::Bad,
            // Grey, as the Accounts & bridges card shows a disabled bridge.
            Self::SignedOut | Self::Disabled | Self::Idle => StatusTone::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            Self::Connected => Key::SideLinkConnected,
            Self::Connecting => Key::SideLinkConnecting,
            Self::Error => Key::SideLinkError,
            Self::SignedOut => Key::SideLinkSignedOut,
            Self::Disabled => Key::SideLinkDisabled,
            Self::NotInstalled => Key::SideLinkNotInstalled,
            Self::Idle => Key::SideLinkIdle,
        })
    }
}

/// The link status of a bridge from its supervisor state (`None`: not running) and whether it
/// signs in to an account and has one. `info` is the installed bridge's manifest, `None` when
/// the program is missing. A failed bridge reads Error (or Disabled) even without an account, so
/// a broken install is never hidden behind "Signed out".
pub fn bridge_status(
    s: Option<BridgeState>,
    info: Option<&BridgeInfo>,
    has_account: bool,
) -> LinkStatus {
    let Some(info) = info else {
        return LinkStatus::NotInstalled;
    };
    match s {
        Some(BridgeState::Crashed | BridgeState::Incompatible) => LinkStatus::Error,
        Some(BridgeState::Disabled) => LinkStatus::Disabled,
        _ if info.needs_account && !has_account => LinkStatus::SignedOut,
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
/// bridges (a bridge that is not installed reads "Not installed" under [`fallback_name`]).
pub fn collect(
    state: &AppState,
    tiles: &dyn TileSource,
    lookup: &dyn Fn(&str) -> Option<BridgeState>,
    info: &[BridgeInfo],
) -> Vec<SideBridge> {
    let mut out = Vec::new();
    let lan: Vec<LanLink> = state
        .cameras
        .iter()
        .filter(|c| c.provider.is_lan())
        .map(|c| lan_link(state, tiles, &c.id))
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
            name: found.map_or_else(|| fallback_name(id), |i| i.name.clone()),
            status: bridge_status(lookup(id), found, !cfg.accounts.is_empty()),
            cameras,
        });
    }
    out
}

/// The name of a bridge whose manifest is missing: the brand as people write it for the bridges
/// Peeper knows, else the id with a capital first letter. Never the raw lower-case id.
pub fn fallback_name(id: &str) -> String {
    match id {
        "ezviz" => "EZVIZ".to_owned(),
        "imou" => "Imou".to_owned(),
        _ => {
            let mut c = id.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        }
    }
}

/// Where one LAN camera stands, for the LAN row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LanLink {
    /// Playing (or alarming).
    Up,
    /// Opening, reconnecting or waking.
    Coming,
    /// Failed, or the device went offline: Reconnect retries it.
    Down,
    /// Paused, or closed by the user: nothing to fix, and Reconnect leaves it alone.
    Idle,
}

pub(crate) fn lan_link(state: &AppState, tiles: &dyn TileSource, id: &DeviceId) -> LanLink {
    lan_link_of(tile::view_now(state, tiles, id).as_ref())
}

/// [`lan_link`] from a camera's freshest view (`None`: never opened).
fn lan_link_of(view: Option<&TileView>) -> LanLink {
    match TileState::of(view, false) {
        TileState::Live | TileState::Alarm => LanLink::Up,
        TileState::Connecting | TileState::Waking => LanLink::Coming,
        TileState::Failed => LanLink::Down,
        // Offline covers both a device that dropped off and a tile the user closed.
        TileState::Offline if view.is_some_and(|v| matches!(v.state, StateKind::DeviceOffline)) => {
            LanLink::Down
        }
        TileState::Offline | TileState::Paused => LanLink::Idle,
    }
}

/// LAN has no process of its own: it is connected while any LAN camera plays, connecting while
/// one comes up, an error when one is down, and idle when every one is paused or closed.
fn lan_status(links: &[LanLink]) -> LinkStatus {
    let any = |l: LanLink| links.contains(&l);
    if any(LanLink::Up) {
        LinkStatus::Connected
    } else if any(LanLink::Coming) {
        LinkStatus::Connecting
    } else if any(LanLink::Down) {
        LinkStatus::Error
    } else {
        LinkStatus::Idle
    }
}

/// What Reconnect sends: a bridge restart (which also clears its backoff), or for LAN a retry of
/// each LAN camera that failed or whose device went offline. A tile the user closed or paused is
/// never reopened.
pub fn reconnect_msgs(state: &AppState, tiles: &dyn TileSource, key: &SideKey) -> Vec<Msg> {
    match key {
        SideKey::Bridge(id) => vec![Msg::BridgeRetry(id.clone())],
        SideKey::Lan => state
            .cameras
            .iter()
            .filter(|c| c.provider.is_lan())
            .filter(|c| lan_link(state, tiles, &c.id) == LanLink::Down)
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
    // The rows scroll with the cameras: Tab onto one below the fold brings it into view.
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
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

/// How many of `n` folded providers the rail shows when `slots` rail buttons fit, and how many
/// hide behind the "+N" button. When all fit, none hide; else the last slot is the "+N".
pub fn rail_fit(n: usize, slots: usize) -> (usize, usize) {
    if n <= slots {
        (n, 0)
    } else {
        let shown = slots.saturating_sub(1);
        (shown, n - shown)
    }
}

/// The rail's "+N" button for providers that do not fit: it opens the sidebar, where every
/// provider has its row.
pub fn more_button(ui: &mut egui::Ui, hidden: usize) -> egui::Response {
    let side = size::RAIL_BUTTON;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let (label, a11y) = i18n::side_bridges_more(hidden);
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
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            theme::font_semibold(text::BODY_SM),
            fg,
        );
    }
    resp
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
    use camdeck_core::caps::StreamId;
    use camdeck_media::session::Hint;

    fn info(needs_account: bool) -> BridgeInfo {
        BridgeInfo {
            id: "ezviz".into(),
            name: "EZVIZ".into(),
            needs_account,
        }
    }

    #[test]
    fn a_failed_bridge_reads_error_before_signed_out() {
        for s in [BridgeState::Crashed, BridgeState::Incompatible] {
            assert_eq!(
                bridge_status(Some(s), Some(&info(true)), false),
                LinkStatus::Error
            );
        }
    }

    #[test]
    fn a_bridge_the_supervisor_gave_up_on_reads_disabled_not_error() {
        let i = info(true);
        assert_eq!(
            bridge_status(Some(BridgeState::Disabled), Some(&i), false),
            LinkStatus::Disabled
        );
        assert_eq!(
            bridge_status(Some(BridgeState::Disabled), Some(&i), true),
            LinkStatus::Disabled
        );
        assert_eq!(LinkStatus::Disabled.label(), i18n::t(Key::SideLinkDisabled));
    }

    #[test]
    fn an_enabled_bridge_without_its_program_reads_not_installed() {
        for s in [
            None,
            Some(BridgeState::Starting),
            Some(BridgeState::Running),
        ] {
            assert_eq!(bridge_status(s, None, true), LinkStatus::NotInstalled);
        }
    }

    #[test]
    fn the_rail_folds_what_does_not_fit_into_a_more_button() {
        assert_eq!(rail_fit(3, 5), (3, 0));
        assert_eq!(rail_fit(5, 5), (5, 0));
        assert_eq!(rail_fit(6, 5), (4, 2));
        assert_eq!(rail_fit(6, 1), (0, 6));
        assert_eq!(rail_fit(6, 0), (0, 6));
    }

    #[test]
    fn a_missing_bridge_keeps_a_display_name_not_its_id() {
        assert_eq!(fallback_name("ezviz"), "EZVIZ");
        assert_eq!(fallback_name("imou"), "Imou");
        assert_eq!(fallback_name("tapo"), "Tapo");
        assert_eq!(fallback_name(""), "");
    }

    #[test]
    fn a_bridge_without_its_account_reads_signed_out() {
        let i = info(true);
        assert_eq!(
            bridge_status(Some(BridgeState::Running), Some(&i), false),
            LinkStatus::SignedOut
        );
        assert_eq!(bridge_status(None, Some(&i), false), LinkStatus::SignedOut);
    }

    #[test]
    fn running_is_connected_and_anything_else_is_connecting() {
        let (acct, free) = (info(true), info(false));
        assert_eq!(
            bridge_status(Some(BridgeState::Running), Some(&acct), true),
            LinkStatus::Connected
        );
        assert_eq!(
            bridge_status(Some(BridgeState::Running), Some(&free), false),
            LinkStatus::Connected
        );
        assert_eq!(
            bridge_status(Some(BridgeState::Starting), Some(&acct), true),
            LinkStatus::Connecting
        );
        assert_eq!(
            bridge_status(
                Some(BridgeState::Backoff(std::time::Duration::from_secs(4))),
                Some(&acct),
                true
            ),
            LinkStatus::Connecting
        );
        assert_eq!(
            bridge_status(None, Some(&free), false),
            LinkStatus::Connecting
        );
    }

    #[test]
    fn every_status_has_its_own_word() {
        let all = [
            LinkStatus::Connected,
            LinkStatus::Connecting,
            LinkStatus::Error,
            LinkStatus::SignedOut,
            LinkStatus::Disabled,
            LinkStatus::NotInstalled,
            LinkStatus::Idle,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.label(), b.label(), "{a:?} vs {b:?}");
            }
        }
        // The colour tells the three broad states apart; the word says which one exactly.
        assert_ne!(LinkStatus::Connected.tone(), LinkStatus::Connecting.tone());
        assert_ne!(LinkStatus::Connected.tone(), LinkStatus::Error.tone());
        assert_ne!(LinkStatus::Connecting.tone(), LinkStatus::Error.tone());
        assert_eq!(LinkStatus::Disabled.tone(), StatusTone::Idle);
        assert_eq!(LinkStatus::Idle.tone(), StatusTone::Idle);
    }

    fn view(state: StateKind, hint: Option<Hint>) -> TileView {
        TileView {
            state,
            path: None,
            hint,
            stream: StreamId::Main,
            retry: None,
        }
    }

    #[test]
    fn only_a_failed_or_offline_device_counts_as_down() {
        assert_eq!(
            lan_link_of(Some(&view(StateKind::DeviceOffline, None))),
            LanLink::Down
        );
        assert_eq!(
            lan_link_of(Some(&view(StateKind::AuthFailed, None))),
            LanLink::Down
        );
        // A tile the user closed or paused, or never opened, is left alone.
        assert_eq!(
            lan_link_of(Some(&view(StateKind::Closed, None))),
            LanLink::Idle
        );
        assert_eq!(
            lan_link_of(Some(&view(StateKind::Paused, None))),
            LanLink::Idle
        );
        assert_eq!(lan_link_of(None), LanLink::Idle);
        assert_eq!(lan_link_of(Some(&view(StateKind::Live, None))), LanLink::Up);
        assert_eq!(
            lan_link_of(Some(&view(StateKind::Opening, None))),
            LanLink::Coming
        );
    }

    #[test]
    fn lan_is_connected_while_any_camera_plays() {
        use LanLink::*;
        assert_eq!(lan_status(&[Down, Up]), LinkStatus::Connected);
        assert_eq!(lan_status(&[Down, Coming]), LinkStatus::Connecting);
        assert_eq!(lan_status(&[Down, Idle]), LinkStatus::Error);
        // Paused or closed is not an error, and it is not "Connected" either.
        assert_eq!(lan_status(&[Idle, Idle]), LinkStatus::Idle);
    }
}
