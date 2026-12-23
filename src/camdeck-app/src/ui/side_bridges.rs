//! The providers of the rail, laid out like Beeper's account list (ADR-0058): one square button
//! per provider (LAN / ONVIF, then each enabled bridge) with its mark, a status badge whose
//! shape and colour both carry the link status, and an unread-alert count. A click filters the
//! camera list to that provider and a second click (or "All cameras") clears the filter; a right
//! click or Shift+F10 offers Reconnect, Open settings and Sign out. Providers that do not fit
//! fold into a "+N" button whose popup lists them.
//!
//! Everything shown comes from the existing bridge status model (the supervisor's
//! [`BridgeState`], the saved [`BridgeConfig`](camdeck_config::model::BridgeConfig) accounts,
//! the camera tiles and the unread alarms); there are no new protocol fields.

use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_core::ids::ProviderId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;
use eframe::egui::{self, Sense};

use super::TileSource;
use super::icons::{self, Icon};
use super::shell::paint_badge;
use super::theme::{self, StatusTone, radius, size, text};
use super::tile;
use super::tile::TileState;
use crate::i18n::{self, Key};
use crate::state::{AccountOp, AppState, Msg};
use camdeck_core::ids::DeviceId;

/// The link status of a provider, as Beeper words an account's state. Always drawn as a colour,
/// a shape and a word, never colour alone.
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

/// The shape of a provider's status badge, so the status reads without its colour: a filled dot
/// (connected), a ring (connecting), an exclamation mark (needs attention) or a dash (off).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusShape {
    Dot,
    Ring,
    Alert,
    Dash,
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

    /// The badge shape, one per tone, so colour is never the only cue.
    pub fn shape(self) -> StatusShape {
        match self.tone() {
            StatusTone::Good => StatusShape::Dot,
            StatusTone::Warn => StatusShape::Ring,
            StatusTone::Bad => StatusShape::Alert,
            _ => StatusShape::Dash,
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

/// What the rail needs from an installed bridge's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeInfo {
    pub id: String,
    pub name: String,
    /// The bridge signs in to a vendor account (its manifest has a login flow).
    pub needs_account: bool,
}

/// Which provider a rail button stands for; also the camera list's provider filter.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SideKey {
    Lan,
    Bridge(String),
}

impl SideKey {
    /// Whether a camera of `provider` belongs to this provider.
    pub fn matches(&self, provider: &ProviderId) -> bool {
        match self {
            Self::Lan => provider.is_lan(),
            Self::Bridge(id) => provider.bridge_id().is_some_and(|b| b.as_str() == id),
        }
    }
}

/// The filter after a click on provider `clicked`: that provider, or none when it was already
/// the filter (a second click clears it, as Beeper's account list does).
pub fn filter_toggle(current: Option<&SideKey>, clicked: &SideKey) -> Option<SideKey> {
    if current == Some(clicked) {
        None
    } else {
        Some(clicked.clone())
    }
}

/// One provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideBridge {
    pub key: SideKey,
    pub name: String,
    pub status: LinkStatus,
    pub cameras: usize,
    /// Unread alarms from this provider's cameras.
    pub alerts: usize,
    /// The signed-in account ids (none for LAN), for Sign out.
    pub accounts: Vec<String>,
}

impl SideBridge {
    /// The screen-reader name and hover text: "EZVIZ, Connected, 3 cameras, 2 unread alerts".
    pub fn a11y(&self) -> String {
        i18n::side_bridge_a11y(&self.name, self.status.label(), self.cameras, self.alerts)
    }

    /// The message Open settings sends: the bridge's own card, or the page itself for LAN,
    /// which has no card.
    pub fn open_msg(&self) -> Msg {
        match &self.key {
            SideKey::Lan => Msg::OpenBridges,
            SideKey::Bridge(id) => Msg::OpenBridge(id.clone()),
        }
    }

    /// What a confirmed Sign out sends: a logout of each signed-in account. Empty for LAN.
    pub fn sign_out_msgs(&self) -> Vec<Msg> {
        match &self.key {
            SideKey::Lan => Vec::new(),
            SideKey::Bridge(id) => self
                .accounts
                .iter()
                .map(|a| Msg::BridgeAccount(id.clone(), a.clone(), AccountOp::Logout))
                .collect(),
        }
    }
}

/// The providers: LAN / ONVIF first when there are LAN cameras, then every enabled bridge in
/// config order. `lookup` is the supervisor's state of a bridge; `info` names the installed
/// bridges (a bridge that is not installed reads "Not installed" under [`fallback_name`]).
pub fn collect(
    state: &AppState,
    tiles: &dyn TileSource,
    lookup: &dyn Fn(&str) -> Option<BridgeState>,
    info: &[BridgeInfo],
) -> Vec<SideBridge> {
    let mut out = Vec::new();
    let alerts = |key: &SideKey| {
        state
            .notifications
            .alarms
            .iter()
            .filter(|a| !a.read)
            .filter(|a| {
                state
                    .camera(&a.device_id)
                    .is_some_and(|c| key.matches(&c.provider))
            })
            .count()
    };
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
            alerts: alerts(&SideKey::Lan),
            accounts: Vec::new(),
        });
    }
    for (id, cfg) in state.settings.bridges.iter().filter(|(_, c)| c.enabled) {
        let found = info.iter().find(|i| i.id == *id);
        let key = SideKey::Bridge(id.clone());
        let cameras = state
            .cameras
            .iter()
            .filter(|c| key.matches(&c.provider))
            .count();
        out.push(SideBridge {
            name: found.map_or_else(|| fallback_name(id), |i| i.name.clone()),
            status: bridge_status(lookup(id), found, !cfg.accounts.is_empty()),
            cameras,
            alerts: alerts(&key),
            accounts: cfg.accounts.iter().map(|a| a.account_id.clone()).collect(),
            key,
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

/// Where one LAN camera stands, for the LAN provider.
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

/// The rail's provider buttons, one Tab stop each. A click toggles `filter` to the provider and
/// opens a folded sidebar, so the filtered list shows. Returns the messages the menus sent.
pub fn rail_buttons(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    bridges: &[SideBridge],
    filter: &mut Option<SideKey>,
    sidebar_open: &mut bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    for b in bridges {
        let resp = rail_button(ui, b, filter.as_ref() == Some(&b.key));
        menu(ui, state, tiles, b, &resp, &mut msgs);
        if resp.clicked() {
            *filter = filter_toggle(filter.as_ref(), &b.key);
            if filter.is_some() {
                *sidebar_open = true;
            }
        }
    }
    msgs
}

/// The right-click (or Shift+F10) menu of a provider: Reconnect, Open settings and, for a bridge
/// with an account, Sign out. Sign out asks first: the menu turns into "Yes, sign out of X" and
/// Cancel, so one stray click never drops an account.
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
    let confirm_id = id.with("sign-out-confirm");
    let keyboard =
        resp.has_focus() && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F10));
    if keyboard {
        egui::Popup::open_id(ctx, id);
    }
    if !egui::Popup::is_id_open(ctx, id) {
        ctx.data_mut(|d| d.remove::<bool>(confirm_id));
    }
    let confirming = ctx
        .data(|d| d.get_temp::<bool>(confirm_id))
        .unwrap_or(false);
    // The menu closes itself after each action, except Sign out, which turns into its confirm.
    let mut popup = egui::Popup::context_menu(resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    // Opened from the keyboard there is no click point; hang the menu off the button instead.
    if egui::Popup::position_of_id(ctx, id).is_none() {
        popup = popup.anchor(resp.rect);
    }
    let can_sign_out = !b.accounts.is_empty();
    super::menu::list(popup, ctx, ("camdeck.side.bridge", &b.key), |ui| {
        if confirming && can_sign_out {
            let yes = i18n::side_bridge_sign_out_confirm(&b.name);
            let yes_resp = super::menu::action(ui, Icon::Lock, &yes);
            // Keyboard users land on the confirm, not back at the top of the page.
            if yes_resp.gained_focus() || ui.memory(|m| m.focused().is_none()) {
                yes_resp.request_focus();
            }
            if yes_resp.clicked() {
                msgs.extend(b.sign_out_msgs());
                ui.close();
            }
            if super::menu::action(ui, Icon::Close, i18n::t(Key::Cancel)).clicked() {
                ui.ctx().data_mut(|d| d.remove::<bool>(confirm_id));
            }
            return;
        }
        if super::menu::action(ui, Icon::Refresh, i18n::t(Key::SideBridgeReconnect)).clicked() {
            msgs.extend(reconnect_msgs(state, tiles, &b.key));
            ui.close();
        }
        if super::menu::action(ui, Icon::Gear, i18n::t(Key::SideBridgeOpenSettings)).clicked() {
            msgs.push(b.open_msg());
            ui.close();
        }
        if can_sign_out
            && super::menu::action(ui, Icon::Lock, i18n::t(Key::BridgeSignOut)).clicked()
        {
            ui.ctx().data_mut(|d| d.insert_temp(confirm_id, true));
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
    paint_status(
        p,
        rect.right_bottom() - egui::vec2(2.0, 2.0),
        b.status,
        pal.bg_panel,
    );
}

/// The status badge centred on `c`: its shape and its colour both say the status, ringed in
/// `ring` (the rail colour) so it stands off the mark on both themes.
pub fn paint_status(p: &egui::Painter, c: egui::Pos2, status: LinkStatus, ring: egui::Color32) {
    let col = status.tone().color();
    p.circle_filled(c, 6.0, ring);
    match status.shape() {
        StatusShape::Dot => {
            p.circle_filled(c, 4.0, col);
        }
        StatusShape::Ring => {
            p.circle_stroke(c, 3.2, egui::Stroke::new(1.6, col));
        }
        StatusShape::Alert => {
            p.circle_filled(c, 4.6, col);
            let on = theme::palette().on_danger;
            p.line_segment(
                [c - egui::vec2(0.0, 2.4), c + egui::vec2(0.0, 0.6)],
                egui::Stroke::new(1.4, on),
            );
            p.circle_filled(c + egui::vec2(0.0, 2.3), 0.8, on);
        }
        StatusShape::Dash => {
            p.circle_filled(c, 4.6, col);
            p.line_segment(
                [c - egui::vec2(2.3, 0.0), c + egui::vec2(2.3, 0.0)],
                egui::Stroke::new(1.6, ring),
            );
        }
    }
}

/// How many of `n` providers the rail shows when `slots` rail buttons fit, and how many hide
/// behind the "+N" button. When all fit, none hide; else the last slot is the "+N".
pub fn rail_fit(n: usize, slots: usize) -> (usize, usize) {
    if n <= slots {
        (n, 0)
    } else {
        let shown = slots.saturating_sub(1);
        (shown, n - shown)
    }
}

/// The rail's "+N" button for providers that do not fit: its popup lists them, each with its
/// status word, and picking one sets the filter (or clears it when it was the filter). It reads
/// as active while the filter is one of the hidden providers.
pub fn more_button(
    ui: &mut egui::Ui,
    hidden: &[SideBridge],
    filter: &mut Option<SideKey>,
    sidebar_open: &mut bool,
) {
    let side = size::RAIL_BUTTON;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let (label, a11y) = i18n::side_bridges_more(hidden.len());
    let active = filter
        .as_ref()
        .is_some_and(|f| hidden.iter().any(|b| &b.key == f));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &a11y));
    let resp = resp.on_hover_text(&a11y);
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        paint_rail_bg(p, rect, active, resp.hovered());
        let fg = if active {
            pal.accent
        } else if resp.hovered() {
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
        let alerts: usize = hidden.iter().map(|b| b.alerts).sum();
        if alerts > 0 {
            paint_badge(p, rect.right_top() + egui::vec2(-8.0, 8.0), 8.0, alerts);
        }
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    super::menu::anchored(&resp, resp.id.with("more"), |ui| {
        for b in hidden {
            let label = format!("{} · {}", b.name, b.status.label());
            let item = super::menu::item(ui, &label);
            if item.clicked() {
                *filter = filter_toggle(filter.as_ref(), &b.key);
                if filter.is_some() {
                    *sidebar_open = true;
                }
                ui.close();
            }
        }
    });
}

/// A rail button's ground: the accent tint and a bar while active (so it never relies on colour
/// alone), the hover tint otherwise.
fn paint_rail_bg(p: &egui::Painter, rect: egui::Rect, active: bool, hovered: bool) {
    let pal = theme::palette();
    let r = egui::CornerRadius::same(radius::CONTROL);
    if active {
        p.rect_filled(rect, r, pal.accent_soft);
        p.rect_filled(
            egui::Rect::from_min_size(
                rect.left_center() - egui::vec2(0.0, 11.0),
                egui::vec2(3.0, 22.0),
            ),
            1,
            pal.accent,
        );
    } else if hovered {
        p.rect_filled(rect, r, pal.bg_hover);
    }
}

fn rail_button(ui: &mut egui::Ui, b: &SideBridge, active: bool) -> egui::Response {
    let side = size::RAIL_BUTTON;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let a11y = b.a11y();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &a11y));
    let resp = resp.on_hover_text(&a11y);
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        paint_rail_bg(p, rect, active, resp.hovered());
        let fg = if active {
            pal.accent
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        paint_mark(p, rect.center(), 26.0, b, fg);
        if b.alerts > 0 {
            paint_badge(p, rect.right_top() + egui::vec2(-8.0, 8.0), 8.0, b.alerts);
        }
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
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
            decoder: None,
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

    #[test]
    fn every_tone_has_its_own_badge_shape() {
        use LinkStatus::*;
        assert_eq!(Connected.shape(), StatusShape::Dot);
        assert_eq!(Connecting.shape(), StatusShape::Ring);
        assert_eq!(Error.shape(), StatusShape::Alert);
        assert_eq!(NotInstalled.shape(), StatusShape::Alert);
        for s in [SignedOut, Disabled, Idle] {
            assert_eq!(s.shape(), StatusShape::Dash);
        }
        // Two statuses with different colours never share a shape.
        let all = [
            Connected,
            Connecting,
            Error,
            SignedOut,
            Disabled,
            NotInstalled,
            Idle,
        ];
        for a in all {
            for b in all {
                if a.tone() != b.tone() {
                    assert_ne!(a.shape(), b.shape(), "{a:?} vs {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_second_click_on_the_filtered_provider_clears_the_filter() {
        let ezviz = SideKey::Bridge("ezviz".into());
        assert_eq!(filter_toggle(None, &ezviz), Some(ezviz.clone()));
        assert_eq!(filter_toggle(Some(&ezviz), &ezviz), None);
        assert_eq!(
            filter_toggle(Some(&SideKey::Lan), &ezviz),
            Some(ezviz.clone())
        );
    }

    #[test]
    fn a_provider_key_matches_only_its_own_cameras() {
        let ezviz = SideKey::Bridge("ezviz".into());
        assert!(SideKey::Lan.matches(&ProviderId::lan()));
        assert!(!SideKey::Lan.matches(&ProviderId::bridge("ezviz")));
        assert!(ezviz.matches(&ProviderId::bridge("ezviz")));
        assert!(!ezviz.matches(&ProviderId::bridge("imou")));
        assert!(!ezviz.matches(&ProviderId::lan()));
    }

    #[test]
    fn sign_out_logs_out_every_account_and_never_lan() {
        let mut b = SideBridge {
            key: SideKey::Bridge("ezviz".into()),
            name: "EZVIZ".into(),
            status: LinkStatus::Connected,
            cameras: 2,
            alerts: 0,
            accounts: vec!["a".into(), "b".into()],
        };
        let msgs = b.sign_out_msgs();
        assert_eq!(msgs.len(), 2);
        assert!(
            matches!(&msgs[0], Msg::BridgeAccount(id, acct, AccountOp::Logout) if id == "ezviz" && acct == "a")
        );
        b.key = SideKey::Lan;
        assert!(b.sign_out_msgs().is_empty());
    }

    #[test]
    fn unread_alerts_join_the_screen_reader_name() {
        let b = SideBridge {
            key: SideKey::Bridge("ezviz".into()),
            name: "EZVIZ".into(),
            status: LinkStatus::Connected,
            cameras: 3,
            alerts: 2,
            accounts: Vec::new(),
        };
        let a = b.a11y();
        assert!(a.starts_with("EZVIZ, "), "{a}");
        assert!(a.contains('2'), "{a}");
    }
}
