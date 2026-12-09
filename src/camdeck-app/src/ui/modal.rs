//! Shared floating popup / OS-window modal helper and embedded fallback.
//!
//! Every dialog and floating panel in Peeper goes through this module so native OS multi-viewport
//! windows (`eframe 0.37` `show_viewport_immediate`), Beeper-styled chrome (header, scrollable
//! body, sticky footer), modality scrim, per-dialog position/size memory, and automatic embedded
//! fallback live in one place. See `docs/design/popups.md` and ADR-0026.

use std::collections::{BTreeMap, HashMap};

use camdeck_config::model::PopupRect;
use eframe::egui::{self, Align, Align2, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::icons::{self, Icon};
use super::theme::{self, radius, size, space, text};
use super::titlebar;
use crate::i18n;
use crate::popup_a11y;
use crate::popup_os::{Handoff, PopupOs, SystemPopupOs, focus_handoff};
use crate::state::Msg;

/// Maximum fraction of the viewport height an embedded modal or floating panel may occupy.
pub const VIEWPORT_HEIGHT_FRACTION: f32 = 0.85;
/// Maximum fraction of the viewport height a dropdown / popup list may occupy.
pub const POPUP_HEIGHT_FRACTION: f32 = 0.65;
/// First-frame footer estimate: the 1 px divider plus [`size::POPUP_FOOTER_H`]. Later frames use the
/// measured height.
const DEFAULT_FOOTER_H: f32 = size::POPUP_FOOTER_H + 1.0;
/// Minimum scrollable body height so content stays usable even in cramped viewports.
const MIN_BODY_H: f32 = 64.0;
/// Maximum accepted persisted coordinate magnitude (guards against corrupt/off-desktop values).
const MAX_COORD_ABS: i32 = 30_000;
/// Maximum accepted persisted popup dimensions.
const MAX_POPUP_W: f32 = 3840.0;
const MAX_POPUP_H: f32 = 2160.0;
/// Minimum accepted persisted popup dimensions.
const MIN_VALID_W: u32 = 160;
const MIN_VALID_H: u32 = 120;

/// Maximum outer height for an embedded modal window or floating panel in `viewport_height`.
pub fn max_window_height(viewport_height: f32) -> f32 {
    if viewport_height <= 0.0 {
        return 0.0;
    }
    let margin = 2.0 * space::LG;
    let capped =
        (viewport_height * VIEWPORT_HEIGHT_FRACTION).min((viewport_height - margin).max(0.0));
    capped.max(120.0_f32.min(viewport_height))
}

/// Maximum outer width for an embedded modal window or floating panel, clamped to fit the viewport.
pub fn max_window_width(viewport_width: f32, preferred: f32) -> f32 {
    if viewport_width <= 0.0 {
        return preferred;
    }
    let usable = (viewport_width - 2.0 * space::LG).max(200.0_f32.min(viewport_width));
    preferred.min(usable)
}

/// Maximum height for a dropdown/combo popup list in a viewport of `viewport_height`.
pub fn max_popup_height(viewport_height: f32) -> f32 {
    if viewport_height <= 0.0 {
        return 200.0;
    }
    let target = viewport_height * POPUP_HEIGHT_FRACTION;
    target.min(360.0).max(96.0_f32.min(viewport_height))
}

/// Computes the vertical `ScrollArea` cap so `header + body + footer` fits inside `max_inner_h`.
pub fn body_max_height(max_inner_h: f32, header_h: f32, footer_h: f32) -> f32 {
    let available = max_inner_h - header_h - footer_h;
    available.max(MIN_BODY_H.min(max_inner_h.max(0.0)))
}

/// Where a floating popup opens the very first time (when no saved rect exists).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InitialAnchor {
    /// Centred over the main window's outer rect.
    CenterParent,
    /// Aligned near the top-right corner of the main window's outer rect (e.g. Notifications).
    TopRightParent { offset: Vec2 },
}

/// Validates `saved` or computes the first-open `(outer_position, inner_size)` relative to
/// `parent_outer`.
pub fn resolve_initial_rect(
    saved: Option<PopupRect>,
    parent_outer: Option<Rect>,
    default_size: Vec2,
    min_size: Vec2,
    anchor: InitialAnchor,
) -> (Option<Pos2>, Vec2) {
    let min_w = min_size.x.max(MIN_VALID_W as f32);
    let min_h = min_size.y.max(MIN_VALID_H as f32);
    if let Some(r) = saved
        && r.width >= MIN_VALID_W
        && r.height >= MIN_VALID_H
        && r.x.abs() <= MAX_COORD_ABS
        && r.y.abs() <= MAX_COORD_ABS
    {
        let size = Vec2::new(
            (r.width as f32).clamp(min_w, MAX_POPUP_W),
            (r.height as f32).clamp(min_h, MAX_POPUP_H),
        );
        return (Some(Pos2::new(r.x as f32, r.y as f32)), size);
    }

    let size = Vec2::new(
        default_size.x.max(min_w).min(MAX_POPUP_W),
        default_size.y.max(min_h).min(MAX_POPUP_H),
    );
    let pos = parent_outer.and_then(|parent| {
        if !parent.is_finite() || parent.width() <= 0.0 || parent.height() <= 0.0 {
            return None;
        }
        let p = match anchor {
            InitialAnchor::CenterParent => Pos2::new(
                parent.center().x - size.x * 0.5,
                parent.center().y - size.y * 0.5,
            ),
            InitialAnchor::TopRightParent { offset } => {
                Pos2::new(parent.right() - size.x + offset.x, parent.top() + offset.y)
            }
        };
        Some(Pos2::new(p.x.round(), p.y.round()))
    });
    (pos, size)
}

/// Extracts a persistable [`PopupRect`] from a live child viewport's [`egui::ViewportInfo`].
///
/// Returns `None` while minimized or before the OS has reported finite non-zero bounds.
pub fn capture_popup_rect(info: &egui::ViewportInfo) -> Option<PopupRect> {
    if info.minimized == Some(true) {
        return None;
    }
    let outer = info.outer_rect?;
    let inner = info.inner_rect?;
    if !outer.is_finite() || !inner.is_finite() {
        return None;
    }
    let w = inner.width().round();
    let h = inner.height().round();
    let x = outer.min.x.round();
    let y = outer.min.y.round();
    if w < MIN_VALID_W as f32
        || h < MIN_VALID_H as f32
        || x.abs() > MAX_COORD_ABS as f32
        || y.abs() > MAX_COORD_ABS as f32
    {
        return None;
    }
    Some(PopupRect {
        x: x as i32,
        y: y as i32,
        width: w as u32,
        height: h as u32,
    })
}

/// The window level of a floating popup.
///
/// A popup is an ordinary window owned by the main window (see [`crate::popup_owner`]): it stays
/// above Peeper, moves with it in the z-order and goes behind other applications on Alt+Tab
/// (ADR-0048). `keep_on_top` is the explicit opt-in that pins it above every window
/// (`[ui] popups_on_top`, off by default). Winit applies the level with `SWP_NOACTIVATE`, so
/// neither level takes focus on its own.
pub fn popup_window_level(keep_on_top: bool) -> egui::WindowLevel {
    if keep_on_top {
        egui::WindowLevel::AlwaysOnTop
    } else {
        egui::WindowLevel::Normal
    }
}

/// Builds the `egui::ViewportBuilder` for a floating OS popup window at `level`.
pub fn build_viewport_builder(
    spec: &ModalSpec<'_>,
    initial_pos: Option<Pos2>,
    initial_size: Vec2,
    system_title_bar: bool,
    level: egui::WindowLevel,
) -> egui::ViewportBuilder {
    let mut b = egui::ViewportBuilder::default()
        .with_title(spec.title)
        .with_decorations(system_title_bar)
        .with_resizable(spec.resizable)
        .with_inner_size(initial_size)
        .with_min_inner_size(spec.min_size)
        .with_minimize_button(false)
        .with_maximize_button(spec.resizable)
        .with_close_button(true)
        .with_taskbar(false)
        .with_window_level(level);
    if let Some(pos) = initial_pos {
        b = b.with_position(pos);
    }
    if let Some(icon) = crate::brand::window_icon() {
        b = b.with_icon(icon);
    }
    b
}

/// Per-open-popup tracking so initial bounds are frozen once at open (never fighting user drags)
/// while live bounds are captured and persisted when the popup closes.
#[derive(Clone, Debug)]
struct ActivePopup {
    initial_pos: Option<Pos2>,
    initial_size: Vec2,
    live: Option<PopupRect>,
    last_committed: Option<PopupRect>,
    seen_this_frame: bool,
    /// The OS window title, used to find the popup's window for [`PopupManager::end_frame`].
    title: String,
    /// The popup's OS window is owned by the main window (`popup_owner::adopt` succeeded).
    adopted: bool,
    /// The adopted OS window (raw `HWND`), so a second popup never matches it again.
    hwnd: Option<isize>,
    /// Frames spent looking for the OS window; repaints stop being requested after a few.
    adopt_tries: u8,
}

/// Frames during which [`PopupManager::end_frame`] asks for a repaint to find a new popup window.
const ADOPT_REPAINT_FRAMES: u8 = 10;

/// The egui viewport id of the popup `kind`; every popup window is opened under it, and its
/// screen-reader layer (`popup_a11y`) is keyed by it.
fn popup_viewport_id(kind: &str) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("camdeck.popup.vp", kind))
}

/// Owns floating popup window state, per-dialog-kind position/size memory, modality scrim state,
/// and runtime fallback to embedded windows. Lives inside [`super::UiState`].
#[derive(Debug, Default)]
pub struct PopupManager {
    active: HashMap<String, ActivePopup>,
    session_rects: HashMap<String, PopupRect>,
    pending_saves: Vec<(String, PopupRect)>,
    system_title_bar: bool,
    /// Strict mode: popups stay above every window (`[ui] popups_on_top`).
    keep_on_top: bool,
    embed_fallback: bool,
    modal_open_this_frame: Option<egui::ViewportId>,
    /// Whether the open native modal closes when the main-window scrim is clicked.
    modal_dismiss_on_scrim: bool,
    /// The scrim was clicked last frame while the open modal asked to be dismissed that way.
    scrim_dismissed: bool,
    /// The main window (raw `HWND`) that owns every native popup; `None` off Windows or in tests.
    main_hwnd: Option<isize>,
    /// A popup closed since the last [`Self::end_frame`] (closed from inside its own frame).
    closed_this_frame: bool,
    /// The next handoff is not wanted (the app is hiding to the tray).
    skip_handoff: bool,
}

impl PopupManager {
    /// The popups are being closed because the window hides to the tray: no focus handoff.
    pub fn suppress_handoff(&mut self) {
        self.skip_handoff = true;
    }

    /// Starts a UI frame: seeds persisted popup rects from `layout.toml`, syncs the current
    /// `system_title_bar` and `popups_on_top` preferences, and resets per-frame liveness tracking.
    pub fn begin_frame(
        &mut self,
        persisted: &BTreeMap<String, PopupRect>,
        system_title_bar: bool,
        keep_on_top: bool,
    ) {
        for (kind, rect) in persisted {
            self.session_rects.entry(kind.clone()).or_insert(*rect);
        }
        if self.system_title_bar != system_title_bar {
            // egui 0.37 applies the decorations to the existing window, but winit rewrites its
            // styles and a backend may recreate it: check every popup again. The stored window is
            // kept, so `adopt_new_popups` re-verifies it before it searches by title.
            for entry in self.active.values_mut() {
                entry.adopted = false;
                entry.adopt_tries = 0;
            }
        }
        self.system_title_bar = system_title_bar;
        self.keep_on_top = keep_on_top;
        self.modal_open_this_frame = None;
        for entry in self.active.values_mut() {
            entry.seen_this_frame = false;
        }
    }

    /// Sets the main window (raw `HWND`) that owns the native popups. Popups are adopted in
    /// [`Self::end_frame`] only while this is set.
    pub fn set_main_hwnd(&mut self, hwnd: Option<isize>) {
        self.main_hwnd = hwnd;
    }

    /// Whether the popup `kind` is open and its OS window is owned by the main window.
    pub fn is_adopted(&self, kind: &str) -> bool {
        self.active.get(kind).is_some_and(|a| a.adopted)
    }

    /// Forces embedded rendering (used when native viewports fail or in tests).
    pub fn set_embed_fallback(&mut self, fallback: bool) {
        self.embed_fallback = fallback;
    }

    /// Whether embedded fallback is currently active.
    pub fn embed_fallback(&self) -> bool {
        self.embed_fallback
    }

    /// Returns `true` when popups will open as real OS viewports on `ctx`.
    pub fn uses_native_viewport(&self, ctx: &egui::Context) -> bool {
        !ctx.embed_viewports() && !self.embed_fallback
    }

    /// Returns the remembered rect for `kind`, if any.
    pub fn remembered(&self, kind: &str) -> Option<PopupRect> {
        self.session_rects.get(kind).copied()
    }

    /// Finishes the UI frame: flushes closed popups' final geometry into `Msg::RememberPopupRect`
    /// and renders the main-window modal scrim when a native OS modal popup is open.
    pub fn end_frame(&mut self, ctx: &egui::Context) -> Vec<Msg> {
        self.end_frame_with(ctx, &SystemPopupOs)
    }

    /// [`Self::end_frame`] with the window calls behind `os` (a fake in tests).
    fn end_frame_with(&mut self, ctx: &egui::Context, os: &dyn PopupOs) -> Vec<Msg> {
        let closed_kinds: Vec<String> = self
            .active
            .iter()
            .filter(|(_, a)| !a.seen_this_frame)
            .map(|(k, _)| k.clone())
            .collect();
        for kind in closed_kinds {
            if let Some(entry) = self.active.remove(&kind) {
                popup_a11y::detach(ctx, popup_viewport_id(&kind));
                self.queue_save_if_changed(kind, entry.live, entry.last_committed);
                // The caller stopped drawing it (a message closed the dialog): same handoff.
                self.closed_this_frame = true;
            }
        }
        let closed = std::mem::take(&mut self.closed_this_frame);
        let hiding = std::mem::take(&mut self.skip_handoff);
        // `active` now holds only the popups drawn this frame, including one that opened as the
        // replacement of the one that closed.
        if focus_handoff(closed, hiding, self.active.len()) == Handoff::ToMain {
            // The last popup window is gone. Hand the focus straight back to the main window, so
            // Windows does not pick another window to activate (which looked like the app
            // minimising) and the main window is never left behind. Not while another popup is
            // open: raising the main window then puts it over that popup (ADR-0048).
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            if let Some(main) = self.main_hwnd {
                os.reactivate_owner(main);
            }
        }

        if self.adopt_new_popups(os) {
            ctx.request_repaint();
        }
        self.sync_a11y(ctx);
        return_focus_from_closed_overlays(ctx);

        self.scrim_dismissed = false;
        if let Some(modal_vp_id) = self.modal_open_this_frame {
            let clicked = paint_modal_scrim(ctx, modal_vp_id);
            self.scrim_dismissed = clicked && self.modal_dismiss_on_scrim;
        }

        self.pending_saves
            .drain(..)
            .map(|(k, r)| Msg::RememberPopupRect(k, r))
            .collect()
    }

    /// Gives every adopted popup window its screen-reader layer (one code path for all popups,
    /// ADR-0065); cheap when nothing changed, so it runs every frame.
    fn sync_a11y(&self, ctx: &egui::Context) {
        for (kind, entry) in &self.active {
            if let (true, Some(hwnd)) = (entry.adopted, entry.hwnd) {
                popup_a11y::sync(ctx, popup_viewport_id(kind), hwnd, &entry.title);
            }
        }
    }

    /// Makes every open popup whose OS window has appeared an owned window of the main window
    /// (ADR-0048). A popup whose window was adopted before is re-verified first (still alive and
    /// owned by the main window). Otherwise the window is found by its title among this thread's
    /// windows; when no single window matches, the next frames try again, up to
    /// `ADOPT_REPAINT_FRAMES`, then the popup is left as it is until its title changes. Returns
    /// whether a popup is still waiting for its window and a repaint should be requested.
    ///
    /// The first time a window is found it is also put directly above the main window: the owner
    /// set does not reorder windows, and the window may have been created under the main window
    /// (ADR-0048). A window that is only re-verified keeps its place.
    fn adopt_new_popups(&mut self, os: &dyn PopupOs) -> bool {
        let Some(main) = self.main_hwnd else {
            return false;
        };
        let mut waiting = false;
        let taken: Vec<isize> = self.active.values().filter_map(|a| a.hwnd).collect();
        for (kind, entry) in self.active.iter_mut() {
            if entry.adopted || entry.title.is_empty() || entry.adopt_tries > ADOPT_REPAINT_FRAMES {
                continue;
            }
            if let Some(known) = entry.hwnd {
                if os.set_owner(known, main) {
                    entry.adopted = true;
                    continue;
                }
                entry.hwnd = None;
            }
            let found = os
                .find_popup(main, &entry.title, &taken)
                .filter(|&hwnd| os.set_owner(hwnd, main));
            match found {
                Some(hwnd) => {
                    os.place_above_owner(hwnd, main);
                    entry.adopted = true;
                    entry.hwnd = Some(hwnd);
                }
                None => {
                    entry.adopt_tries = entry.adopt_tries.saturating_add(1);
                    if entry.adopt_tries > ADOPT_REPAINT_FRAMES {
                        tracing::debug!(
                            popup = %kind,
                            "no single popup window with its title; it is not owned by the main window"
                        );
                    } else {
                        waiting = true;
                    }
                }
            }
        }
        waiting
    }

    fn queue_save_if_changed(
        &mut self,
        kind: String,
        live: Option<PopupRect>,
        last_committed: Option<PopupRect>,
    ) {
        if let Some(rect) = live {
            self.session_rects.insert(kind.clone(), rect);
            if Some(rect) != last_committed {
                self.pending_saves.push((kind, rect));
            }
        }
    }

    fn ensure_active(
        &mut self,
        kind: &str,
        parent_outer: Option<Rect>,
        default_size: Vec2,
        min_size: Vec2,
        anchor: InitialAnchor,
    ) -> (Option<Pos2>, Vec2) {
        let saved = self.session_rects.get(kind).copied();
        let entry = self.active.entry(kind.to_owned()).or_insert_with(|| {
            let (initial_pos, initial_size) =
                resolve_initial_rect(saved, parent_outer, default_size, min_size, anchor);
            ActivePopup {
                initial_pos,
                initial_size,
                live: None,
                last_committed: saved,
                seen_this_frame: true,
                title: String::new(),
                adopted: false,
                hwnd: None,
                adopt_tries: 0,
            }
        });
        entry.seen_this_frame = true;
        (entry.initial_pos, entry.initial_size)
    }

    /// The window level for the popup `kind` this frame, and remembers its OS window `title` so
    /// [`Self::end_frame`] can find and adopt the window.
    fn window_level(&mut self, kind: &str, title: &str) -> egui::WindowLevel {
        if let Some(entry) = self.active.get_mut(kind)
            && entry.title != title
        {
            // An adopted window keeps its owner when only its title changes (language switch);
            // a popup that gave up searching tries again under the new title.
            entry.title = title.to_owned();
            if !entry.adopted {
                entry.adopt_tries = 0;
            }
        }
        popup_window_level(self.keep_on_top)
    }

    fn record_live(&mut self, kind: &str, rect: Option<PopupRect>, closing: bool) {
        if let Some(rect) = rect {
            self.session_rects.insert(kind.to_owned(), rect);
            if let Some(entry) = self.active.get_mut(kind) {
                entry.live = Some(rect);
            }
        }
        if closing && let Some(entry) = self.active.remove(kind) {
            self.closed_this_frame = true;
            self.queue_save_if_changed(kind.to_owned(), entry.live, entry.last_committed);
        }
    }
}

/// Paints a translucent scrim over the main window while a modal OS popup is open, blocking input
/// to the grid without pausing live video and focusing the modal when clicked. Returns whether
/// the scrim was clicked this frame.
fn paint_modal_scrim(ctx: &egui::Context, modal_vp_id: egui::ViewportId) -> bool {
    let rect = ctx.content_rect();
    if !rect.is_positive() {
        return false;
    }
    let pal = theme::palette();
    let mut clicked = false;
    egui::Area::new(egui::Id::unique("camdeck.modal.scrim"))
        .fixed_pos(rect.min)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let (scrim_rect, resp) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
            ui.painter().rect_filled(scrim_rect, 0.0, pal.scrim_modal);
            if resp.clicked() || resp.drag_started() {
                ctx.send_viewport_cmd_to(modal_vp_id, egui::ViewportCommand::Focus);
            }
            clicked = resp.clicked();
        });
    clicked
}

/// Configuration for a popup window rendered by [`show_window`].
#[derive(Clone, Copy, Debug)]
pub struct ModalSpec<'a> {
    pub id: egui::Id,
    /// Stable dialog kind key used for viewport ID and `layout.toml` geometry persistence.
    pub kind: &'a str,
    pub title: &'a str,
    pub min_width: f32,
    pub max_width: f32,
    pub default_size: Vec2,
    pub min_size: Vec2,
    pub resizable: bool,
    pub modal: bool,
    /// Always draw inside the main window as an overlay, even where native popup windows exist.
    /// Used by the small confirmations, which are modal overlays (ADR-0048).
    pub embedded: bool,
    /// Close the popup when the user clicks outside it (the main-window scrim, or anywhere
    /// outside the embedded window). Meant for read-only viewers such as the picture lightbox.
    pub dismiss_on_outside_click: bool,
    /// When `false`, the body fills the popup edge-to-edge without outer padding or outer scroll
    /// (used by the two-column Settings dialog).
    pub body_padding: bool,
    /// Optional leading vector icon painted to the left of the header title (Hearth popups).
    pub icon: Option<Icon>,
    /// When `false`, the bottom divider and footer bar are omitted (used by Settings and About).
    pub show_footer: bool,
    pub anchor: InitialAnchor,
}

impl<'a> ModalSpec<'a> {
    pub fn new(id: egui::Id, kind: &'a str, title: &'a str) -> Self {
        Self {
            id,
            kind,
            title,
            min_width: 340.0,
            max_width: 560.0,
            default_size: egui::vec2(520.0, 440.0),
            min_size: egui::vec2(340.0, 220.0),
            resizable: true,
            modal: false,
            embedded: false,
            dismiss_on_outside_click: false,
            body_padding: true,
            icon: None,
            show_footer: true,
            anchor: InitialAnchor::CenterParent,
        }
    }

    pub fn widths(mut self, min_width: f32, max_width: f32) -> Self {
        self.min_width = min_width;
        self.max_width = max_width;
        self.min_size.x = min_width;
        self.default_size.x = max_width;
        self
    }

    pub fn default_size(mut self, w: f32, h: f32) -> Self {
        self.default_size = egui::vec2(w, h);
        self.max_width = self.max_width.max(w);
        self
    }

    pub fn min_size(mut self, w: f32, h: f32) -> Self {
        self.min_size = egui::vec2(w, h);
        self.min_width = w;
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    pub fn embedded(mut self, embedded: bool) -> Self {
        self.embedded = embedded;
        self
    }

    pub fn dismiss_on_outside_click(mut self, dismiss: bool) -> Self {
        self.dismiss_on_outside_click = dismiss;
        self
    }

    pub fn body_padding(mut self, body_padding: bool) -> Self {
        self.body_padding = body_padding;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn show_footer(mut self, show_footer: bool) -> Self {
        self.show_footer = show_footer;
        self
    }

    pub fn anchor(mut self, anchor: InitialAnchor) -> Self {
        self.anchor = anchor;
        self
    }
}

/// Result returned by [`show_window`].
pub struct ModalOutcome<F> {
    /// Return value of the footer closure (when the window rendered this frame).
    pub value: Option<F>,
    /// `true` when the user clicked the close button, closed the OS window, or pressed Escape
    /// (with no inner popup open).
    pub closed: bool,
}

/// Renders a scrollable body capped to fit `max_inner_h` with a sticky footer below a hairline.
///
/// The footer height is measured each frame and cached in egui temporary memory keyed by `id`,
/// so the scroll area shrinks precisely to keep the action buttons visible at any viewport size.
pub fn show_scrollable<S, B, F>(
    ui: &mut egui::Ui,
    id: egui::Id,
    max_inner_h: f32,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> F {
    show_scrollable_styled(ui, id, max_inner_h, false, true, true, state, body, footer)
}

#[allow(clippy::too_many_arguments)]
fn show_scrollable_styled<S, B, F>(
    ui: &mut egui::Ui,
    id: egui::Id,
    max_inner_h: f32,
    fill_height: bool,
    body_padding: bool,
    show_footer: bool,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> F {
    let pal = theme::palette();
    let footer_key = id.with("footer_h");
    let prev_footer_h = if show_footer {
        ui.ctx()
            .data(|d| d.get_temp::<f32>(footer_key))
            .unwrap_or(DEFAULT_FOOTER_H)
    } else {
        0.0
    };
    let body_cap = body_max_height(max_inner_h, 0.0, prev_footer_h);

    let body_out = if body_padding {
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(id.with("body"))
            .max_height(body_cap)
            .auto_shrink([false, !fill_height]);
        if fill_height {
            scroll = scroll.min_scrolled_height(body_cap);
        }
        scroll
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(space::S20 as i8, space::LG as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        body(ui, state)
                    })
                    .inner
            })
            .inner
    } else {
        let size = egui::vec2(ui.available_width(), body_cap);
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            body(ui, state)
        })
        .inner
    };

    if !show_footer {
        return footer(ui, state, body_out);
    }

    let footer_start = ui.cursor().top();
    let sep_w = ui.available_width();
    let (sep_rect, _) = ui.allocate_exact_size(egui::vec2(sep_w, 1.0), Sense::hover());
    ui.painter().hline(
        sep_rect.x_range(),
        sep_rect.center().y,
        Stroke::new(1.0, pal.border),
    );
    let footer_out = egui::Frame::new()
        .fill(pal.transparent)
        .inner_margin(egui::Margin::symmetric(space::S20 as i8, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            footer(ui, state, body_out)
        })
        .inner;
    let measured_footer_h = (ui.cursor().top() - footer_start).max(0.0);
    if (measured_footer_h - prev_footer_h).abs() > 1.0 {
        ui.ctx()
            .data_mut(|d| d.insert_temp(footer_key, measured_footer_h));
        ui.ctx().request_repaint();
    }
    footer_out
}

/// Renders a scrollable body + sticky footer inside an existing `Ui`, capped to ~85% of the
/// current viewport height. Used by dialog modules so standalone headless tests share layout.
pub fn show_inline<S, B, F>(
    ui: &mut egui::Ui,
    id_salt: &str,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> F {
    let viewport_h = ui.ctx().content_rect().height();
    let cap = max_window_height(viewport_h);
    let inner_cap = (cap - 2.0 * space::LG - size::POPUP_HEADER_H).max(MIN_BODY_H);
    show_scrollable(
        ui,
        egui::Id::unique(id_salt),
        inner_cap,
        state,
        body,
        footer,
    )
}

/// Renders the Hearth popup header bar (optional leading icon, bold title left, optional right
/// action + ghost close button right, hairline divider below). When `draggable` is `true`,
/// dragging the header moves the OS window.
fn popup_header(
    ui: &mut egui::Ui,
    id: egui::Id,
    icon: Option<Icon>,
    title: &str,
    draggable: bool,
    resizable: bool,
) -> bool {
    popup_header_with_extra(ui, id, icon, title, draggable, resizable, |_| {})
}

fn popup_header_with_extra(
    ui: &mut egui::Ui,
    id: egui::Id,
    icon: Option<Icon>,
    title: &str,
    draggable: bool,
    resizable: bool,
    extra: impl FnOnce(&mut egui::Ui),
) -> bool {
    let pal = theme::palette();
    let mut closed = false;
    let bar_w = ui.available_width();
    let (bar_rect, _) =
        ui.allocate_exact_size(egui::vec2(bar_w, size::POPUP_HEADER_H), Sense::hover());
    ui.painter().hline(
        bar_rect.x_range(),
        bar_rect.bottom(),
        Stroke::new(1.0, pal.border),
    );

    let inner = egui::Rect::from_min_max(
        Pos2::new(bar_rect.left() + space::S20, bar_rect.top()),
        Pos2::new(bar_rect.right() - space::SM, bar_rect.bottom()),
    );
    let mut right_edge_left = bar_rect.right();
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(ic) = icon {
                icons::glyph(ui, ic, 16.0, pal.text_muted);
            }
            ui.label(
                RichText::new(title)
                    .font(theme::font(text::TITLE))
                    .color(pal.text)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                let resp = theme::close_icon_button(ui, i18n::close_dialog());
                right_edge_left = resp.rect.left();
                if resp.clicked() {
                    closed = true;
                }
                let before = ui.cursor().right();
                extra(ui);
                let after = ui.cursor().right();
                if after < before {
                    right_edge_left = after;
                }
            });
        });
    });

    if draggable {
        let drag_right = right_edge_left - space::SM;
        if drag_right > bar_rect.left() {
            let drag_rect =
                Rect::from_min_max(bar_rect.min, Pos2::new(drag_right, bar_rect.bottom()));
            let resp = ui.interact(drag_rect, id.with("drag"), Sense::click_and_drag());
            if resizable && resp.double_clicked() {
                let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if resp.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
    }
    closed
}

/// Paints a 1 px outer border and (when `resizable`) handles frameless edge/corner resizing on a
/// child OS popup window.
fn handle_popup_frameless_chrome(ctx: &egui::Context, id: egui::Id, resizable: bool) {
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if maximized {
        return;
    }
    let rect = ctx.content_rect();
    let p = theme::palette();
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        id.with("frameless.border"),
    ))
    .rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, p.border_strong),
        egui::StrokeKind::Inside,
    );
    if !resizable || egui::Popup::is_any_open(ctx) {
        return;
    }
    let hover = ctx.input(|i| i.pointer.hover_pos());
    if let Some(dir) = hover.and_then(|pos| {
        titlebar::resize_direction(rect, pos, titlebar::RESIZE_BORDER, titlebar::RESIZE_CORNER)
    }) {
        ctx.set_cursor_icon(titlebar::resize_cursor(dir));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

/// Whether [`show_window`] draws `spec` as a floating OS window: native viewports are available
/// and the dialog is not an in-app overlay ([`ModalSpec::embedded`]).
pub fn uses_native_window(
    ctx: &egui::Context,
    popups: &PopupManager,
    spec: &ModalSpec<'_>,
) -> bool {
    popups.uses_native_viewport(ctx) && !spec.embedded
}

/// Renders a dialog as a floating OS window (via `show_viewport_immediate`), falling back
/// automatically to a Beeper-styled embedded `egui::Window` when native viewports are unavailable.
/// A spec marked [`ModalSpec::embedded`] is always drawn inside the main window.
pub fn show_window<S, B, F>(
    ctx: &egui::Context,
    popups: &mut PopupManager,
    spec: ModalSpec<'_>,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> ModalOutcome<F> {
    let use_native = uses_native_window(ctx, popups, &spec);
    if use_native {
        let viewport_id = popup_viewport_id(spec.kind);
        let parent_outer = ctx.input(|i| i.viewport().outer_rect);
        let (initial_pos, initial_size) = popups.ensure_active(
            spec.kind,
            parent_outer,
            spec.default_size,
            spec.min_size,
            spec.anchor,
        );
        let system_title_bar = popups.system_title_bar;
        let level = popups.window_level(spec.kind, spec.title);
        let builder =
            build_viewport_builder(&spec, initial_pos, initial_size, system_title_bar, level);

        let mut entered = false;
        let mut live_rect = None;
        let mut body_opt = Some(body);
        let mut footer_opt = Some(footer);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
                entered = true;
                let vp_ctx = ui.ctx().clone();
                let popup_was_open = egui::Popup::is_any_open(&vp_ctx);
                live_rect = vp_ctx.input(|i| capture_popup_rect(i.viewport()));
                let mut closed = vp_ctx.input(|i| i.viewport().close_requested());
                let pal = theme::palette();

                let mut value = None;
                egui::CentralPanel::no_frame()
                    .frame(egui::Frame::new().fill(pal.bg_panel))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let content_top = ui.cursor().top();
                        if !system_title_bar
                            && popup_header(
                                ui,
                                spec.id,
                                spec.icon,
                                spec.title,
                                true,
                                spec.resizable,
                            )
                        {
                            closed = true;
                        }
                        let header_h = (ui.cursor().top() - content_top).max(0.0);
                        let inner_h = (vp_ctx.content_rect().height() - header_h).max(MIN_BODY_H);
                        if let (Some(b), Some(f)) = (body_opt.take(), footer_opt.take()) {
                            value = Some(show_scrollable_styled(
                                ui,
                                spec.id,
                                inner_h,
                                true,
                                spec.body_padding,
                                spec.show_footer,
                                state,
                                b,
                                f,
                            ));
                        }
                    });

                if !system_title_bar {
                    handle_popup_frameless_chrome(&vp_ctx, spec.id, spec.resizable);
                }

                if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    && !popup_was_open
                    && !egui::Popup::is_any_open(&vp_ctx)
                {
                    closed = true;
                }

                ModalOutcome { value, closed }
            })
        }));

        match result {
            Ok(mut outcome) => {
                if spec.dismiss_on_outside_click && popups.scrim_dismissed {
                    outcome.closed = true;
                }
                popups.record_live(spec.kind, live_rect, outcome.closed);
                if !outcome.closed && spec.modal {
                    popups.modal_open_this_frame = Some(viewport_id);
                    popups.modal_dismiss_on_scrim = spec.dismiss_on_outside_click;
                }
                return outcome;
            }
            Err(payload) => {
                if entered {
                    std::panic::resume_unwind(payload);
                }
                tracing::warn!(
                    kind = spec.kind,
                    "native popup viewport could not be created; falling back to embedded window"
                );
                popups.embed_fallback = true;
                if let (Some(b), Some(f)) = (body_opt.take(), footer_opt.take()) {
                    return show_embedded_window(ctx, spec, state, b, f);
                }
                return ModalOutcome {
                    value: None,
                    closed: false,
                };
            }
        }
    }

    show_embedded_window(ctx, spec, state, body, footer)
}

/// Embedded fallback modal renderer: draws a Beeper-styled centred [`egui::Window`] inside the
/// main viewport when native viewports are unavailable (e.g. headless tests or OS failure).
fn show_embedded_window<S, B, F>(
    ctx: &egui::Context,
    spec: ModalSpec<'_>,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> ModalOutcome<F> {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let viewport = ctx.content_rect();
    let max_h = max_window_height(viewport.height());
    let max_w = max_window_width(viewport.width(), spec.max_width);
    let min_w = spec.min_width.min(max_w);

    let mut open = true;
    let mut scrim_clicked = false;
    if spec.modal && viewport.is_positive() {
        egui::Area::new(spec.id.with("embedded.scrim"))
            .fixed_pos(viewport.min)
            .order(egui::Order::Middle)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(viewport.size(), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0.0, pal.scrim_modal);
                scrim_clicked = resp.clicked();
            });
    }

    if spec.modal {
        // Before the body runs: a body that requests focus on its first pass must not be taken
        // for the opener.
        note_overlay_shown(ctx, spec.id);
    }
    let mut value = None;
    let shown = egui::Window::new(spec.title)
        .id(spec.id)
        .order(egui::Order::Middle)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(viewport.center())
        .min_width(min_w)
        .max_width(max_w)
        .max_height(max_h)
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(radius::POPUP)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            if spec.modal {
                // The overlay is a dialog named by its title, so a screen reader announces it.
                let title = spec.title.to_owned();
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::Dialog);
                    node.set_label(title);
                    node.set_modal();
                });
            }
            ui.set_min_width(min_w);
            ui.set_max_width(max_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            let content_top = ui.cursor().top();
            if popup_header(ui, spec.id, spec.icon, spec.title, false, false) {
                open = false;
            }
            let header_h = (ui.cursor().top() - content_top).max(0.0);
            let target_h = if !spec.show_footer {
                spec.default_size.y.min(max_h)
            } else {
                max_h
            };
            let inner_max_h = (target_h - header_h).max(MIN_BODY_H);
            value = Some(show_scrollable_styled(
                ui,
                spec.id,
                inner_max_h,
                !spec.body_padding || !spec.show_footer,
                spec.body_padding,
                spec.show_footer,
                state,
                body,
                footer,
            ));
        });
    if let Some(shown) = &shown {
        ctx.move_to_top(shown.response.layer_id);
        if spec.modal {
            // Keyboard focus stays inside a modal overlay: widgets below it take no focus, so
            // Tab and Shift+Tab cycle through the overlay only.
            ctx.memory_mut(|m| m.set_modal_layer(shown.response.layer_id));
        }
    }

    if spec.dismiss_on_outside_click
        && !popup_was_open
        && (scrim_clicked
            || shown.as_ref().is_some_and(|shown| {
                ctx.input(|i| {
                    i.pointer.primary_clicked()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| !shown.response.rect.contains(p))
                })
            }))
    {
        open = false;
    }

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && !popup_was_open
        && !egui::Popup::is_any_open(ctx)
    {
        open = false;
    }

    ModalOutcome {
        value,
        closed: !open,
    }
}

/// A modal overlay that was shown, and the widget that had keyboard focus when it opened.
#[derive(Clone, Copy, Debug)]
struct FocusReturn {
    overlay: egui::Id,
    opener: Option<egui::Id>,
    pass: u64,
}

/// The modal overlays open now, so focus can go back to their openers when they close.
#[derive(Clone, Debug, Default)]
struct FocusReturns(Vec<FocusReturn>);

fn focus_returns_id() -> egui::Id {
    egui::Id::unique("camdeck.modal.focus_returns")
}

/// Records that the modal overlay `overlay` is drawn this pass. Called before the overlay's
/// body, so on its first pass the widget with keyboard focus is still the opener.
fn note_overlay_shown(ctx: &egui::Context, overlay: egui::Id) {
    let pass = ctx.cumulative_pass_nr();
    let focused = ctx.memory(|m| m.focused());
    ctx.data_mut(|d| {
        let returns = d.get_temp_mut_or_default::<FocusReturns>(focus_returns_id());
        match returns.0.iter_mut().find(|r| r.overlay == overlay) {
            Some(r) => r.pass = pass,
            None => returns.0.push(FocusReturn {
                overlay,
                opener: focused,
                pass,
            }),
        }
    });
}

/// Gives keyboard focus back to the opener of every modal overlay that was not drawn this pass
/// (it closed). Called once per pass after all dialogs, from [`PopupManager::end_frame`].
fn return_focus_from_closed_overlays(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    let closed: Vec<FocusReturn> = ctx.data_mut(|d| {
        let returns = d.get_temp_mut_or_default::<FocusReturns>(focus_returns_id());
        let (open, closed) = returns.0.iter().partition(|r| r.pass == pass);
        returns.0 = open;
        closed
    });
    for opener in closed.into_iter().filter_map(|r| r.opener) {
        ctx.memory_mut(|m| m.request_focus(opener));
    }
}

/// Configuration for a floating panel (such as the Notification Centre) rendered by
/// [`show_anchored_panel`].
#[derive(Clone, Copy, Debug)]
pub struct PanelSpec<'a> {
    pub id: egui::Id,
    pub kind: &'a str,
    pub title: &'a str,
    pub anchor: Align2,
    pub offset: Vec2,
    pub preferred_width: f32,
    pub default_height: f32,
}

/// Renders a non-modal floating panel (such as the Notification Centre) as a real OS window that
/// can be dragged outside the main window, falling back to an anchored [`egui::Area`] when native
/// viewports are unavailable.
///
/// Returns `true` when the user closed the panel via its OS close button, header close button, or
/// Escape (with no inner popup open).
pub fn show_anchored_panel<S, H>(
    ctx: &egui::Context,
    popups: &mut PopupManager,
    spec: PanelSpec<'_>,
    state: &mut S,
    header: impl FnOnce(&mut egui::Ui, &mut S) -> H,
    body: impl FnOnce(&mut egui::Ui, &mut S, H),
) -> bool {
    let use_native = !ctx.embed_viewports() && !popups.embed_fallback;
    if use_native {
        let viewport_id = popup_viewport_id(spec.kind);
        let parent_outer = ctx.input(|i| i.viewport().outer_rect);
        let default_size = egui::vec2(spec.preferred_width, spec.default_height);
        let min_size = egui::vec2(320.0, 280.0);
        let modal_spec = ModalSpec::new(spec.id, spec.kind, spec.title)
            .default_size(default_size.x, default_size.y)
            .min_size(min_size.x, min_size.y)
            .resizable(true)
            .modal(false)
            .anchor(InitialAnchor::TopRightParent {
                offset: spec.offset,
            });
        let (initial_pos, initial_size) = popups.ensure_active(
            spec.kind,
            parent_outer,
            default_size,
            min_size,
            modal_spec.anchor,
        );
        let system_title_bar = popups.system_title_bar;
        let level = popups.window_level(spec.kind, spec.title);
        let builder = build_viewport_builder(
            &modal_spec,
            initial_pos,
            initial_size,
            system_title_bar,
            level,
        );

        let mut entered = false;
        let mut live_rect = None;
        let mut header_opt = Some(header);
        let mut body_opt = Some(body);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
                entered = true;
                let vp_ctx = ui.ctx().clone();
                let popup_was_open = egui::Popup::is_any_open(&vp_ctx);
                live_rect = vp_ctx.input(|i| capture_popup_rect(i.viewport()));
                let mut closed = vp_ctx.input(|i| i.viewport().close_requested());
                let pal = theme::palette();

                egui::CentralPanel::no_frame()
                    .frame(egui::Frame::new().fill(pal.bg_panel))
                    .show(ui, |ui| {
                        let content_top = ui.cursor().top();
                        if !system_title_bar
                            && popup_header(ui, spec.id, None, spec.title, true, true)
                        {
                            closed = true;
                        }
                        let top_chrome_h = (ui.cursor().top() - content_top).max(0.0);
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let hdr_top = ui.cursor().top();
                                if let (Some(h), Some(b)) = (header_opt.take(), body_opt.take()) {
                                    let header_out = h(ui, state);
                                    let hdr_h = (ui.cursor().top() - hdr_top).max(0.0);
                                    let avail_h = (vp_ctx.content_rect().height()
                                        - top_chrome_h
                                        - 2.0 * space::SM
                                        - hdr_h)
                                        .max(MIN_BODY_H);
                                    egui::ScrollArea::vertical()
                                        .id_salt(spec.id.with("body"))
                                        .max_height(avail_h)
                                        .min_scrolled_height(avail_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| b(ui, state, header_out));
                                }
                            });
                    });

                if !system_title_bar {
                    handle_popup_frameless_chrome(&vp_ctx, spec.id, true);
                }

                if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    && !popup_was_open
                    && !egui::Popup::is_any_open(&vp_ctx)
                {
                    closed = true;
                }
                closed
            })
        }));

        match result {
            Ok(closed) => {
                popups.record_live(spec.kind, live_rect, closed);
                return closed;
            }
            Err(payload) => {
                if entered {
                    std::panic::resume_unwind(payload);
                }
                tracing::warn!(
                    kind = spec.kind,
                    "native panel viewport could not be created; falling back to embedded panel"
                );
                popups.embed_fallback = true;
                if let (Some(h), Some(b)) = (header_opt.take(), body_opt.take()) {
                    show_embedded_anchored_panel(ctx, spec, state, h, b);
                }
                return false;
            }
        }
    }

    show_embedded_anchored_panel(ctx, spec, state, header, body);
    false
}

fn show_embedded_anchored_panel<S, H>(
    ctx: &egui::Context,
    spec: PanelSpec<'_>,
    state: &mut S,
    header: impl FnOnce(&mut egui::Ui, &mut S) -> H,
    body: impl FnOnce(&mut egui::Ui, &mut S, H),
) {
    let pal = theme::palette();
    let viewport = ctx.content_rect();
    let margin = space::MD;
    let width = max_window_width(viewport.width(), spec.preferred_width);
    let max_h = max_window_height(viewport.height()).min(
        (viewport.height() - spec.offset.y.abs() - space::SM).max(120.0_f32.min(viewport.height())),
    );

    egui::Area::new(spec.id)
        .anchor(spec.anchor, spec.offset)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(radius::POPUP)
                .inner_margin(egui::Margin::same(margin as i8))
                .show(ui, |ui| {
                    ui.set_width((width - 2.0 * margin).max(160.0));
                    let content_top = ui.cursor().top();
                    let header_out = header(ui, state);
                    let header_h = (ui.cursor().top() - content_top).max(0.0);
                    let body_cap = body_max_height((max_h - 2.0 * margin).max(0.0), header_h, 0.0);
                    // An `Area` hands its content the size it had in the previous pass as the
                    // maximum rectangle. Asking for the cap as the minimum scrolled height makes
                    // the viewport start at the cap and then shrink to the real content of this
                    // pass so growing back from an empty filtered list happens on the same frame.
                    egui::ScrollArea::vertical()
                        .id_salt(spec.id.with("body"))
                        .max_height(body_cap)
                        .min_scrolled_height(body_cap)
                        .auto_shrink([false, true])
                        .show(ui, |ui| body(ui, state, header_out));
                });
        });
}

/// Outcome of [`show_hearth_panel`] for one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    /// Keep both the panel and any overlay open.
    Open,
    /// Close the panel itself (header close button, OS window close, or Esc with no overlay).
    ClosePanel,
    /// Esc was pressed in the panel while an overlay (e.g. Picture Lightbox) was open; close
    /// only the overlay and leave the panel open.
    CloseOverlay,
}

/// Hearth-styled floating side panel (used by the Notification Center): full-bleed header bar
/// with leading icon, title, optional right-side extra control and close button, followed by a
/// flush top bar (filters) and scrollable content area.
///
/// When `overlay_open` is `true`, pressing `Escape` inside the panel closes the overlay rather
/// than the panel itself.
#[allow(clippy::too_many_arguments)]
pub fn show_hearth_panel<S, H>(
    ctx: &egui::Context,
    popups: &mut PopupManager,
    spec: PanelSpec<'_>,
    icon: Option<Icon>,
    overlay_open: bool,
    state: &mut S,
    header_extra: impl FnOnce(&mut egui::Ui, &mut S),
    subheader: impl FnOnce(&mut egui::Ui, &mut S) -> H,
    body: impl FnOnce(&mut egui::Ui, &mut S, H),
) -> PanelEvent {
    let use_native = popups.uses_native_viewport(ctx);
    if use_native {
        let viewport_id = popup_viewport_id(spec.kind);
        let parent_outer = ctx.input(|i| i.viewport().outer_rect);
        let default_size = egui::vec2(spec.preferred_width, spec.default_height);
        let min_size = egui::vec2(340.0, 280.0);
        let modal_spec = ModalSpec::new(spec.id, spec.kind, spec.title)
            .default_size(default_size.x, default_size.y)
            .min_size(min_size.x, min_size.y)
            .resizable(true)
            .modal(false)
            .anchor(InitialAnchor::TopRightParent {
                offset: spec.offset,
            });
        let (initial_pos, initial_size) = popups.ensure_active(
            spec.kind,
            parent_outer,
            default_size,
            min_size,
            modal_spec.anchor,
        );
        let system_title_bar = popups.system_title_bar;
        let level = popups.window_level(spec.kind, spec.title);
        let builder = build_viewport_builder(
            &modal_spec,
            initial_pos,
            initial_size,
            system_title_bar,
            level,
        );

        let mut entered = false;
        let mut live_rect = None;
        let mut extra_opt = Some(header_extra);
        let mut sub_opt = Some(subheader);
        let mut body_opt = Some(body);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
                entered = true;
                let vp_ctx = ui.ctx().clone();
                let popup_was_open = egui::Popup::is_any_open(&vp_ctx);
                live_rect = vp_ctx.input(|i| capture_popup_rect(i.viewport()));
                let mut event = if vp_ctx.input(|i| i.viewport().close_requested()) {
                    PanelEvent::ClosePanel
                } else {
                    PanelEvent::Open
                };
                let pal = theme::palette();

                egui::CentralPanel::no_frame()
                    .frame(egui::Frame::new().fill(pal.bg_panel))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let content_top = ui.cursor().top();
                        if !system_title_bar {
                            if let Some(ex) = extra_opt.take()
                                && popup_header_with_extra(
                                    ui,
                                    spec.id,
                                    icon,
                                    spec.title,
                                    true,
                                    true,
                                    |ui| ex(ui, state),
                                )
                            {
                                event = PanelEvent::ClosePanel;
                            }
                        } else if let Some(ex) = extra_opt.take() {
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(space::MD as i8, 6))
                                .show(ui, |ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ex(ui, state);
                                    });
                                });
                        }
                        if let (Some(sub), Some(b)) = (sub_opt.take(), body_opt.take()) {
                            let sub_out = sub(ui, state);
                            let used_h = (ui.cursor().top() - content_top).max(0.0);
                            let avail_h = (vp_ctx.content_rect().height() - used_h).max(MIN_BODY_H);
                            egui::ScrollArea::vertical()
                                .id_salt(spec.id.with("body"))
                                .max_height(avail_h)
                                .min_scrolled_height(avail_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin::symmetric(14, 8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            b(ui, state, sub_out);
                                        });
                                });
                        }
                    });

                if !system_title_bar {
                    handle_popup_frameless_chrome(&vp_ctx, spec.id, true);
                }

                if event == PanelEvent::Open
                    && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    && !popup_was_open
                    && !egui::Popup::is_any_open(&vp_ctx)
                {
                    event = if overlay_open {
                        PanelEvent::CloseOverlay
                    } else {
                        PanelEvent::ClosePanel
                    };
                }
                event
            })
        }));

        match result {
            Ok(event) => {
                popups.record_live(spec.kind, live_rect, event == PanelEvent::ClosePanel);
                return event;
            }
            Err(payload) => {
                if entered {
                    std::panic::resume_unwind(payload);
                }
                tracing::warn!(
                    kind = spec.kind,
                    "native panel viewport could not be created; falling back to embedded panel"
                );
                popups.embed_fallback = true;
                if let (Some(ex), Some(sub), Some(b)) =
                    (extra_opt.take(), sub_opt.take(), body_opt.take())
                {
                    return show_embedded_hearth_panel(
                        ctx,
                        spec,
                        icon,
                        overlay_open,
                        state,
                        ex,
                        sub,
                        b,
                    );
                }
                return PanelEvent::Open;
            }
        }
    }

    show_embedded_hearth_panel(
        ctx,
        spec,
        icon,
        overlay_open,
        state,
        header_extra,
        subheader,
        body,
    )
}

#[allow(clippy::too_many_arguments)]
fn show_embedded_hearth_panel<S, H>(
    ctx: &egui::Context,
    spec: PanelSpec<'_>,
    icon: Option<Icon>,
    overlay_open: bool,
    state: &mut S,
    header_extra: impl FnOnce(&mut egui::Ui, &mut S),
    subheader: impl FnOnce(&mut egui::Ui, &mut S) -> H,
    body: impl FnOnce(&mut egui::Ui, &mut S, H),
) -> PanelEvent {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let viewport = ctx.content_rect();
    let width = max_window_width(viewport.width(), spec.preferred_width);
    let max_h = (viewport.height() - spec.offset.y.abs() - space::LG)
        .min(spec.default_height)
        .max(180.0_f32.min(viewport.height()));
    let mut closed = false;

    egui::Area::new(spec.id)
        .anchor(spec.anchor, spec.offset)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(radius::POPUP)
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let content_top = ui.cursor().top();
                    if popup_header_with_extra(ui, spec.id, icon, spec.title, false, false, |ui| {
                        header_extra(ui, state)
                    }) {
                        closed = true;
                    }
                    let sub_out = subheader(ui, state);
                    let used_h = (ui.cursor().top() - content_top).max(0.0);
                    let body_cap = body_max_height(max_h, used_h, 0.0);
                    egui::ScrollArea::vertical()
                        .id_salt(spec.id.with("body"))
                        .max_height(body_cap)
                        .min_scrolled_height(body_cap)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(14, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    body(ui, state, sub_out);
                                });
                        });
                });
        });

    if closed {
        return PanelEvent::ClosePanel;
    }
    // When an overlay (e.g. Picture Lightbox) is open on the same root context, leave Escape
    // untouched so the overlay consumes it and closes only itself.
    if !overlay_open
        && !popup_was_open
        && !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        return PanelEvent::ClosePanel;
    }
    PanelEvent::Open
}

/// Builds the OS `ViewportBuilder` for a full-bleed frameless lightbox viewport.
fn build_lightbox_viewport_builder(
    spec: &ModalSpec<'_>,
    initial_pos: Option<Pos2>,
    initial_size: Vec2,
    level: egui::WindowLevel,
) -> egui::ViewportBuilder {
    build_viewport_builder(spec, initial_pos, initial_size, false, level)
}

/// Renders a full-bleed dark overlay (the Picture Lightbox).
///
/// When native OS viewports are active (`popups.uses_native_viewport(ctx)`), opens a dedicated
/// frameless native OS viewport centred over the parent window, raises and focuses it on arrival,
/// and routes its keyboard input (`Esc`, `Left`, `Right`) to `body`. When embedded fallback is
/// active, draws a full-viewport `Order::Foreground` area moved to the top of the root context.
///
/// `body` receives `(ui, state, is_native)` and returns `true` when the lightbox requests close.
/// Returns `true` when the lightbox should close (from `body`, OS close button, or outside scrim
/// click).
pub fn show_lightbox_viewport<S>(
    ctx: &egui::Context,
    popups: &mut PopupManager,
    spec: ModalSpec<'_>,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S, bool) -> bool,
) -> bool {
    if popups.uses_native_viewport(ctx) {
        let viewport_id = popup_viewport_id(spec.kind);
        let arriving = !popups.active.contains_key(spec.kind);
        let parent_outer = ctx.input(|i| i.viewport().outer_rect);
        let (initial_pos, initial_size) = popups.ensure_active(
            spec.kind,
            parent_outer,
            spec.default_size,
            spec.min_size,
            spec.anchor,
        );
        let level = popups.window_level(spec.kind, spec.title);
        let builder = build_lightbox_viewport_builder(&spec, initial_pos, initial_size, level);

        let mut entered = false;
        let mut live_rect = None;
        let mut body_opt = Some(body);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
                entered = true;
                let vp_ctx = ui.ctx().clone();
                live_rect = vp_ctx.input(|i| capture_popup_rect(i.viewport()));
                let mut closed = vp_ctx.input(|i| i.viewport().close_requested());
                let pal = theme::palette();

                egui::CentralPanel::no_frame()
                    .frame(egui::Frame::new().fill(pal.scrim_lightbox))
                    .show(ui, |ui| {
                        if let Some(b) = body_opt.take() {
                            closed |= b(ui, state, true);
                        }
                    });

                handle_popup_frameless_chrome(&vp_ctx, spec.id, spec.resizable);
                closed
            })
        }));

        match result {
            Ok(mut closed) => {
                if spec.dismiss_on_outside_click && popups.scrim_dismissed {
                    closed = true;
                }
                popups.record_live(spec.kind, live_rect, closed);
                if !closed {
                    if arriving {
                        ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Focus);
                    }
                    if spec.modal {
                        popups.modal_open_this_frame = Some(viewport_id);
                        popups.modal_dismiss_on_scrim = spec.dismiss_on_outside_click;
                    }
                }
                return closed;
            }
            Err(payload) => {
                if entered {
                    std::panic::resume_unwind(payload);
                }
                tracing::warn!(
                    kind = spec.kind,
                    "native lightbox viewport could not be created; falling back to embedded overlay"
                );
                popups.embed_fallback = true;
                if let Some(b) = body_opt.take() {
                    return show_embedded_lightbox(ctx, spec.id, state, b);
                }
                return false;
            }
        }
    }

    show_embedded_lightbox(ctx, spec.id, state, body)
}

fn show_embedded_lightbox<S>(
    ctx: &egui::Context,
    id: egui::Id,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S, bool) -> bool,
) -> bool {
    let viewport = ctx.content_rect();
    if !viewport.is_positive() {
        return false;
    }
    let mut closed = false;
    let area = egui::Area::new(id)
        .fixed_pos(viewport.min)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_size(viewport.size());
            ui.set_max_size(viewport.size());
            closed = body(ui, state, false);
        });
    ctx.move_to_top(area.response.layer_id);
    closed
}

#[cfg(test)]
#[path = "modal_owner_tests.rs"]
mod owner_tests;

#[cfg(test)]
#[path = "modal_a11y_tests.rs"]
mod a11y_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_window_height_tracks_viewport_fraction() {
        assert!((max_window_height(800.0) - 680.0).abs() < 0.01);
        assert!((max_window_height(400.0) - 340.0).abs() < 0.01);
        assert!(max_window_height(200.0) <= 200.0);
        assert!(max_window_height(200.0) >= 120.0);
    }

    #[test]
    fn resolve_initial_rect_centres_on_parent_when_unsaved() {
        let parent = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(1280.0, 800.0));
        let (pos, sz) = resolve_initial_rect(
            None,
            Some(parent),
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        assert_eq!(sz, Vec2::new(720.0, 540.0));
        // parent center = (740, 450) -> top-left = (380, 180)
        assert_eq!(pos, Some(Pos2::new(380.0, 180.0)));
    }

    #[test]
    fn resolve_initial_rect_anchors_top_right_for_floating_panel() {
        let parent = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(1280.0, 800.0));
        let (pos, sz) = resolve_initial_rect(
            None,
            Some(parent),
            Vec2::new(420.0, 560.0),
            Vec2::new(320.0, 280.0),
            InitialAnchor::TopRightParent {
                offset: Vec2::new(-16.0, 48.0),
            },
        );
        assert_eq!(sz, Vec2::new(420.0, 560.0));
        // parent right = 1380 -> 1380 - 420 - 16 = 944, top = 50 + 48 = 98
        assert_eq!(pos, Some(Pos2::new(944.0, 98.0)));
    }

    #[test]
    fn resolve_initial_rect_uses_saved_multi_monitor_rect_and_rejects_corrupt_values() {
        let parent = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(1280.0, 800.0));
        // Negative X on a left secondary monitor is preserved, and undersized height is clamped to min_size.
        let saved = PopupRect {
            x: -800,
            y: 120,
            width: 600,
            height: 200,
        };
        let (pos, sz) = resolve_initial_rect(
            Some(saved),
            Some(parent),
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        assert_eq!(pos, Some(Pos2::new(-800.0, 120.0)));
        assert_eq!(sz, Vec2::new(600.0, 400.0));

        // Corrupt huge coordinate falls back to centering on parent.
        let corrupt = PopupRect {
            x: 999_999,
            y: 0,
            width: 600,
            height: 500,
        };
        let (pos2, sz2) = resolve_initial_rect(
            Some(corrupt),
            Some(parent),
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        assert_eq!(pos2, Some(Pos2::new(380.0, 180.0)));
        assert_eq!(sz2, Vec2::new(720.0, 540.0));
    }

    #[test]
    fn capture_popup_rect_ignores_minimized_and_extracts_valid_bounds() {
        let mut info = egui::ViewportInfo {
            outer_rect: Some(Rect::from_min_size(
                Pos2::new(250.4, 140.6),
                Vec2::new(736.0, 579.0),
            )),
            inner_rect: Some(Rect::from_min_size(
                Pos2::new(258.0, 171.0),
                Vec2::new(720.0, 540.0),
            )),
            minimized: Some(false),
            ..Default::default()
        };
        assert_eq!(
            capture_popup_rect(&info),
            Some(PopupRect {
                x: 250,
                y: 141,
                width: 720,
                height: 540,
            })
        );
        info.minimized = Some(true);
        assert_eq!(capture_popup_rect(&info), None);
    }

    #[test]
    fn popup_manager_remembers_and_emits_save_on_close_only_when_changed() {
        let ctx = egui::Context::default();
        let mut mgr = PopupManager::default();
        let mut persisted = BTreeMap::new();
        let initial = PopupRect {
            x: 100,
            y: 100,
            width: 720,
            height: 540,
        };
        persisted.insert("settings".to_owned(), initial);

        // Frame 1: popup opens, user drags it to a new position.
        mgr.begin_frame(&persisted, false, false);
        let (pos, sz) = mgr.ensure_active(
            "settings",
            None,
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        assert_eq!(pos, Some(Pos2::new(100.0, 100.0)));
        assert_eq!(sz, Vec2::new(720.0, 540.0));
        let moved = PopupRect {
            x: 1400,
            y: 220,
            width: 800,
            height: 600,
        };
        mgr.record_live("settings", Some(moved), false);
        // Still open: no save emitted yet, and initial_pos stays frozen so patch won't fight drag.
        let msgs1 = mgr.end_frame(&ctx);
        assert!(msgs1.is_empty());
        assert_eq!(mgr.remembered("settings"), Some(moved));

        // Frame 2: popup no longer rendered -> sweep flushes final geometry as RememberPopupRect.
        mgr.begin_frame(&persisted, false, false);
        let msgs2 = mgr.end_frame(&ctx);
        assert!(
            matches!(
                msgs2.as_slice(),
                [Msg::RememberPopupRect(k, r)] if k == "settings" && *r == moved
            ),
            "unexpected messages: {msgs2:?}"
        );

        // Reopening now uses the moved rect immediately.
        mgr.begin_frame(&persisted, false, false);
        let (reopen_pos, reopen_sz) = mgr.ensure_active(
            "settings",
            None,
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        assert_eq!(reopen_pos, Some(Pos2::new(1400.0, 220.0)));
        assert_eq!(reopen_sz, Vec2::new(800.0, 600.0));
        // Closing without moving again emits no redundant save, but returns focus to the main
        // window so closing a popup never leaves the app minimised or behind.
        mgr.record_live("settings", Some(moved), true);
        let out = ctx.run_logic(&egui::RawInput::default(), |ctx| {
            assert!(mgr.end_frame(ctx).is_empty());
        });
        let cmds = out
            .viewport_commands
            .get(&egui::ViewportId::ROOT)
            .cloned()
            .unwrap_or_default();
        assert!(cmds.contains(&egui::ViewportCommand::Focus), "{cmds:?}");
        assert!(!cmds.contains(&egui::ViewportCommand::Minimized(true)));
    }

    #[test]
    fn a_popup_that_is_no_longer_drawn_also_hands_focus_back_unless_hiding() {
        let run = |hide: bool| {
            let ctx = egui::Context::default();
            let mut mgr = PopupManager::default();
            let persisted = BTreeMap::new();
            mgr.begin_frame(&persisted, false, false);
            mgr.ensure_active(
                "bridges",
                None,
                Vec2::new(720.0, 540.0),
                Vec2::new(540.0, 400.0),
                InitialAnchor::CenterParent,
            );
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                mgr.end_frame(ctx);
            });
            // Next frame nobody draws it.
            mgr.begin_frame(&persisted, false, false);
            if hide {
                mgr.suppress_handoff();
            }
            let out = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                mgr.end_frame(ctx);
            });
            out.viewport_commands
                .get(&egui::ViewportId::ROOT)
                .cloned()
                .unwrap_or_default()
        };
        assert!(run(false).contains(&egui::ViewportCommand::Focus));
        assert!(!run(true).contains(&egui::ViewportCommand::Focus));
    }

    #[test]
    fn build_viewport_builder_matches_decorations_and_window_level() {
        let spec = ModalSpec::new(egui::Id::unique("test.vp"), "settings", "Settings")
            .default_size(720.0, 540.0)
            .min_size(540.0, 400.0)
            .resizable(true);
        let frameless = build_viewport_builder(
            &spec,
            Some(Pos2::new(300.0, 150.0)),
            Vec2::new(720.0, 540.0),
            false,
            egui::WindowLevel::AlwaysOnTop,
        );
        assert_eq!(frameless.decorations, Some(false));
        assert_eq!(frameless.window_level, Some(egui::WindowLevel::AlwaysOnTop));
        assert_eq!(frameless.position, Some(Pos2::new(300.0, 150.0)));
        assert_eq!(frameless.inner_size, Some(Vec2::new(720.0, 540.0)));
        assert_eq!(frameless.resizable, Some(true));
        assert_eq!(frameless.taskbar, Some(false));

        let decorated_bg = build_viewport_builder(
            &spec,
            None,
            Vec2::new(720.0, 540.0),
            true,
            egui::WindowLevel::Normal,
        );
        assert_eq!(decorated_bg.decorations, Some(true));
        assert_eq!(decorated_bg.window_level, Some(egui::WindowLevel::Normal));
    }

    #[test]
    fn a_popup_is_never_raised_on_arrival_and_keeps_the_normal_level() {
        use egui::WindowLevel::{AlwaysOnTop, Normal};
        // The pure rule: only the explicit "keep popups on top" pins a popup (ADR-0048).
        assert_eq!(popup_window_level(false), Normal);
        assert_eq!(popup_window_level(true), AlwaysOnTop);

        // The manager: the first frame, every later frame and a reopened popup are all normal.
        let mut mgr = PopupManager::default();
        let persisted = BTreeMap::new();
        let open = |mgr: &mut PopupManager| {
            mgr.ensure_active(
                "notifications_panel",
                None,
                Vec2::new(400.0, 500.0),
                Vec2::new(320.0, 280.0),
                InitialAnchor::CenterParent,
            );
            mgr.window_level("notifications_panel", "Notifications")
        };
        for _ in 0..3 {
            mgr.begin_frame(&persisted, false, false);
            assert_eq!(
                open(&mut mgr),
                Normal,
                "a popup must never pin above other apps"
            );
        }
        mgr.record_live("notifications_panel", None, true);
        mgr.begin_frame(&persisted, false, false);
        assert_eq!(
            open(&mut mgr),
            Normal,
            "a reopened popup is not raised either"
        );
    }

    #[test]
    fn keep_on_top_pins_every_frame_and_turning_it_off_releases_the_popup() {
        use egui::WindowLevel::{AlwaysOnTop, Normal};
        let mut mgr = PopupManager::default();
        let persisted = BTreeMap::new();
        let level = |mgr: &mut PopupManager, keep: bool| {
            mgr.begin_frame(&persisted, false, keep);
            mgr.ensure_active(
                "settings",
                None,
                Vec2::new(720.0, 540.0),
                Vec2::new(540.0, 400.0),
                InitialAnchor::CenterParent,
            );
            mgr.window_level("settings", "Settings")
        };
        assert_eq!(level(&mut mgr, true), AlwaysOnTop);
        assert_eq!(level(&mut mgr, true), AlwaysOnTop);
        assert_eq!(level(&mut mgr, false), Normal);
        assert_eq!(level(&mut mgr, true), AlwaysOnTop);
    }

    #[test]
    fn popups_are_not_adopted_without_a_main_window() {
        let ctx = egui::Context::default();
        let mut mgr = PopupManager::default();
        let persisted = BTreeMap::new();
        mgr.begin_frame(&persisted, false, false);
        mgr.ensure_active(
            "settings",
            None,
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        let _ = mgr.window_level("settings", "Settings");
        let _ = mgr.end_frame(&ctx);
        assert!(
            !mgr.is_adopted("settings"),
            "no main window, nothing to own the popup"
        );
        assert_eq!(mgr.active["settings"].title, "Settings");
        assert_eq!(
            mgr.active["settings"].adopt_tries, 0,
            "no search without a main window"
        );
    }

    #[test]
    fn changing_the_title_bar_mode_adopts_recreated_popups_again() {
        let mut mgr = PopupManager::default();
        let persisted = BTreeMap::new();
        mgr.begin_frame(&persisted, false, false);
        mgr.ensure_active(
            "settings",
            None,
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        let entry = mgr.active.get_mut("settings").expect("open");
        entry.adopted = true;
        entry.hwnd = Some(42);
        mgr.begin_frame(&persisted, false, false);
        assert!(
            mgr.is_adopted("settings"),
            "same mode keeps the adopted window"
        );
        // egui 0.37 keeps the window across a decorations change but winit rewrites its
        // styles: the popup is checked again, and the known window is kept for that check.
        mgr.begin_frame(&persisted, true, false);
        assert!(!mgr.is_adopted("settings"));
        assert_eq!(mgr.active["settings"].hwnd, Some(42));
        assert_eq!(mgr.active["settings"].adopt_tries, 0);
    }

    #[test]
    fn adoption_gives_up_after_the_retry_budget_until_the_title_changes() {
        let ctx = egui::Context::default();
        let mut mgr = PopupManager::default();
        let persisted = BTreeMap::new();
        // A main window handle with no popup window on this thread: the search never succeeds.
        mgr.set_main_hwnd(Some(0x7FFF_0001));
        mgr.begin_frame(&persisted, false, false);
        mgr.ensure_active(
            "settings",
            None,
            Vec2::new(720.0, 540.0),
            Vec2::new(540.0, 400.0),
            InitialAnchor::CenterParent,
        );
        let _ = mgr.window_level("settings", "Settings");
        for _ in 0..ADOPT_REPAINT_FRAMES {
            assert!(
                mgr.adopt_new_popups(&SystemPopupOs),
                "still waiting for the window"
            );
        }
        assert!(
            !mgr.adopt_new_popups(&SystemPopupOs),
            "budget spent: no more repaints"
        );
        let spent = mgr.active["settings"].adopt_tries;
        let _ = mgr.end_frame(&ctx);
        assert!(!mgr.adopt_new_popups(&SystemPopupOs));
        assert_eq!(
            mgr.active["settings"].adopt_tries, spent,
            "retired: no more scans"
        );
        // A new title (language switch) gets a fresh budget.
        let _ = mgr.window_level("settings", "Einstellungen");
        assert_eq!(mgr.active["settings"].adopt_tries, 0);
        assert!(mgr.adopt_new_popups(&SystemPopupOs));
    }

    #[test]
    fn a_new_spec_is_non_modal_and_not_embedded_by_default() {
        let spec = ModalSpec::new(egui::Id::unique("t"), "t", "T");
        assert!(
            !spec.modal,
            "popups leave the main window usable by default (ADR-0048)"
        );
        assert!(!spec.embedded);
        let overlay = spec.embedded(true).modal(true);
        assert!(overlay.embedded && overlay.modal);
    }

    #[test]
    fn an_embedded_spec_stays_in_the_main_window_even_with_native_viewports() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.set_embed_viewports(false);
        let mut popups = PopupManager::default();
        let native = ModalSpec::new(egui::Id::unique("n"), "native_kind", "Native");
        let overlay = ModalSpec::new(egui::Id::unique("o"), "overlay_kind", "Overlay")
            .embedded(true)
            .modal(true);
        assert!(uses_native_window(&ctx, &popups, &native));
        assert!(!uses_native_window(&ctx, &popups, &overlay));

        let mut drawn = false;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            ..egui::RawInput::default()
        };
        theme::run_headless(&ctx, input, |ui| {
            let _ = show_window(
                ui.ctx(),
                &mut popups,
                overlay,
                &mut drawn,
                |ui, drawn| {
                    *drawn = true;
                    ui.label("body");
                },
                |_ui, _drawn, ()| (),
            );
        });
        assert!(drawn, "the overlay body is drawn in the main window");
        assert!(
            !popups.active.contains_key("overlay_kind"),
            "an embedded overlay never opens an OS popup window"
        );
    }

    #[test]
    fn tall_modal_caps_height_and_keeps_sticky_footer_visible_at_small_window_size() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut popups = PopupManager::default();
        let small_viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0));
        let mut footer_rect = Rect::NOTHING;
        let mut window_rect = Rect::NOTHING;

        // Run two frames so measured footer height settles.
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(small_viewport),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let _ = show_window(
                    ui.ctx(),
                    &mut popups,
                    ModalSpec::new(
                        egui::Id::unique("test.tall_modal"),
                        "test_tall",
                        "Tall Modal",
                    )
                    .widths(360.0, 480.0),
                    &mut (),
                    |ui, ()| {
                        for i in 0..50 {
                            ui.label(format!("Row {i}"));
                        }
                    },
                    |ui, (), ()| {
                        let resp = theme::add_button(ui, theme::ButtonKind::Primary, "Save", true);
                        footer_rect = resp.rect;
                        window_rect = ui.clip_rect();
                    },
                );
            });
        }

        assert!(
            footer_rect.bottom() <= small_viewport.bottom(),
            "sticky footer ({footer_rect:?}) must stay inside small viewport ({small_viewport:?})"
        );
        assert!(
            footer_rect.top() >= small_viewport.top(),
            "sticky footer must stay inside viewport top"
        );
        assert!(
            window_rect.height() <= max_window_height(small_viewport.height()) + 8.0,
            "window clip height ({}) should respect viewport cap ({})",
            window_rect.height(),
            max_window_height(small_viewport.height())
        );
    }

    #[test]
    fn anchored_panel_height_follows_body_in_the_same_frame() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut popups = PopupManager::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let id = egui::Id::unique("test.anchored_resize");
        let mut frame = |rows: usize| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                show_anchored_panel(
                    ui.ctx(),
                    &mut popups,
                    PanelSpec {
                        id,
                        kind: "test_panel",
                        title: "Panel",
                        anchor: Align2::RIGHT_TOP,
                        offset: Vec2::new(-space::LG, 44.0),
                        preferred_width: 380.0,
                        default_height: 520.0,
                    },
                    &mut (),
                    |ui, ()| {
                        ui.label("Header");
                    },
                    |ui, (), ()| {
                        for i in 0..rows {
                            ui.label(format!("Alarm {i}"));
                        }
                    },
                );
            });
            ctx.memory(|m| m.area_rect(id)).expect("panel shown")
        };

        for _ in 0..3 {
            frame(60);
        }
        let steady = frame(60);
        for _ in 0..3 {
            frame(0);
        }
        let empty = frame(0);
        assert!(
            empty.height() < steady.height() / 2.0,
            "an empty body must still shrink the panel: {steady:?} -> {empty:?}"
        );
        let first = frame(60);
        assert!(
            (first.height() - steady.height()).abs() < 0.5,
            "stale panel height after the body grew: {steady:?} -> {first:?}"
        );
    }

    #[test]
    fn anchored_panel_caps_height_at_small_viewport() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut popups = PopupManager::default();
        let small_viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0));
        let mut body_clip = Rect::NOTHING;

        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(small_viewport),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                show_anchored_panel(
                    ui.ctx(),
                    &mut popups,
                    PanelSpec {
                        id: egui::Id::unique("test.anchored"),
                        kind: "test_panel_cap",
                        title: "Panel",
                        anchor: Align2::RIGHT_TOP,
                        offset: Vec2::new(-space::LG, 44.0),
                        preferred_width: 380.0,
                        default_height: 520.0,
                    },
                    &mut (),
                    |ui, ()| {
                        ui.label("Header");
                        ui.separator();
                    },
                    |ui, (), ()| {
                        body_clip = ui.clip_rect();
                        for i in 0..40 {
                            ui.label(format!("Alarm {i}"));
                        }
                    },
                );
            });
        }

        assert!(
            body_clip.bottom() <= small_viewport.bottom(),
            "anchored panel scroll body ({body_clip:?}) must stay inside small viewport ({small_viewport:?})"
        );
    }

    /// Runs one headless frame of an embedded test modal and returns whether it asked to close.
    fn embedded_modal_frame(
        ctx: &egui::Context,
        popups: &mut PopupManager,
        dismiss: bool,
        events: Vec<egui::Event>,
    ) -> bool {
        let mut closed = false;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            events,
            ..egui::RawInput::default()
        };
        theme::run_headless(ctx, input, |ui| {
            let spec = ModalSpec::new(
                egui::Id::unique("test.lightbox"),
                "test_lightbox",
                "Picture",
            )
            .modal(true)
            .dismiss_on_outside_click(dismiss);
            closed = show_window(
                ui.ctx(),
                popups,
                spec,
                &mut (),
                |ui, ()| {
                    ui.label("body");
                },
                |_, (), ()| {},
            )
            .closed;
        });
        closed
    }

    fn click_events(pos: Pos2) -> [Vec<egui::Event>; 2] {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        [vec![button(true)], vec![button(false)]]
    }

    #[test]
    fn an_embedded_viewer_closes_on_an_outside_click_only_when_it_asks_to() {
        for (dismiss, outside, expect_closed) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut popups = PopupManager::default();
            for _ in 0..4 {
                embedded_modal_frame(&ctx, &mut popups, dismiss, Vec::new());
            }
            let win = ctx
                .memory(|m| m.area_rect(egui::Id::unique("test.lightbox")))
                .expect("window shown");
            let pos = if outside {
                Pos2::new(win.left() - 20.0, win.top() - 20.0).max(Pos2::new(1.0, 1.0))
            } else {
                win.center()
            };
            assert_eq!(win.contains(pos), !outside);
            let [press, release] = click_events(pos);
            let closed = embedded_modal_frame(&ctx, &mut popups, dismiss, press)
                | embedded_modal_frame(&ctx, &mut popups, dismiss, release);
            assert_eq!(closed, expect_closed, "dismiss={dismiss} outside={outside}");
        }
    }

    #[test]
    fn a_scrim_click_dismisses_a_native_viewer_only_when_it_asked_to() {
        for (dismiss, expect) in [(true, true), (false, false)] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut popups = PopupManager::default();
            let pos = Pos2::new(500.0, 350.0);
            let [press, release] = click_events(pos);
            for events in [Vec::new(), Vec::new(), press, release] {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                    events,
                    ..egui::RawInput::default()
                };
                theme::run_headless(&ctx, input, |ui| {
                    popups.begin_frame(&BTreeMap::new(), false, false);
                    popups.modal_open_this_frame = Some(egui::ViewportId::from_hash_of("vp"));
                    popups.modal_dismiss_on_scrim = dismiss;
                    let _ = popups.end_frame(ui.ctx());
                });
                if popups.scrim_dismissed {
                    break;
                }
            }
            assert_eq!(popups.scrim_dismissed, expect, "dismiss={dismiss}");
        }
    }

    #[test]
    fn lightbox_viewport_routes_to_native_and_builds_frameless_viewport() {
        let ctx = egui::Context::default();
        let mut popups = PopupManager::default();
        // Headless egui Context starts with embed_viewports() == true; desktop eframe sets false.
        assert!(!popups.uses_native_viewport(&ctx));
        ctx.set_embed_viewports(false);
        assert!(popups.uses_native_viewport(&ctx));
        popups.set_embed_fallback(true);
        assert!(!popups.uses_native_viewport(&ctx));
        popups.set_embed_fallback(false);
        assert!(popups.uses_native_viewport(&ctx));

        let spec = ModalSpec::new(
            egui::Id::unique("camdeck.test.lightbox"),
            "alarm_picture_viewer",
            "View picture",
        )
        .default_size(1040.0, 680.0)
        .min_size(520.0, 360.0)
        .resizable(true)
        .modal(true)
        .dismiss_on_outside_click(true);
        let builder = build_lightbox_viewport_builder(
            &spec,
            Some(Pos2::new(120.0, 60.0)),
            Vec2::new(1040.0, 680.0),
            egui::WindowLevel::AlwaysOnTop,
        );
        assert_eq!(builder.decorations, Some(false));
        assert_eq!(builder.inner_size, Some(Vec2::new(1040.0, 680.0)));
        assert_eq!(builder.min_inner_size, Some(Vec2::new(520.0, 360.0)));
        assert_eq!(builder.window_level, Some(egui::WindowLevel::AlwaysOnTop));
        assert_eq!(builder.title.as_deref(), Some("View picture"));

        // Exercise show_lightbox_viewport on the native branch: when running headless without a
        // desktop viewport callback, it routes through show_viewport_immediate (entering the
        // native branch) and falls back cleanly without panicking.
        theme::install(&ctx);
        let mut entered_body = false;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
            ..egui::RawInput::default()
        };
        theme::run_headless(&ctx, input, |ui| {
            let mut flag = false;
            let _ = show_lightbox_viewport(ui.ctx(), &mut popups, spec, &mut flag, |_, f, _| {
                *f = true;
                false
            });
            entered_body = flag;
        });
        assert!(
            entered_body,
            "lightbox body must execute via native or fallback"
        );
    }

    #[test]
    fn embedded_hearth_panel_defers_escape_when_overlay_is_open() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut popups = PopupManager::default();
        popups.set_embed_fallback(true);
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut run = |overlay_open: bool| {
            let mut ev = PanelEvent::Open;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 760.0))),
                events: vec![esc.clone()],
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let mut dummy = ();
                ev = show_hearth_panel(
                    ui.ctx(),
                    &mut popups,
                    PanelSpec {
                        id: egui::Id::unique("camdeck.test.hearth_panel"),
                        kind: "test_panel",
                        title: "Notifications",
                        anchor: Align2::RIGHT_TOP,
                        offset: Vec2::new(-16.0, 48.0),
                        preferred_width: 460.0,
                        default_height: 690.0,
                    },
                    None,
                    overlay_open,
                    &mut dummy,
                    |_, _| {},
                    |_, _| {},
                    |_, _, ()| {},
                );
            });
            ev
        };

        assert_eq!(
            run(true),
            PanelEvent::Open,
            "panel must leave Escape untouched while lightbox overlay is open"
        );
        assert_eq!(
            run(false),
            PanelEvent::ClosePanel,
            "panel closes on Escape when no overlay is open"
        );
    }
}
