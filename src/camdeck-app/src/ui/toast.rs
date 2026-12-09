//! In-app toasts (blueprint 6.6): a short message stack at the bottom centre of the root
//! window.
//!
//! The logic lives in [`ToastQueue`] and takes elapsed time as an argument, so tests drive it with
//! fake time. [`ToastHost`] adds the egui side: it draws the stack, pauses the countdown while a
//! toast is hovered or focused, and exposes each toast to screen readers as a live region
//! (`Status`, polite; errors are an `Alert`, assertive).
//!
//! Two kinds of source feed the queue:
//! - the banners in [`crate::state::AppState`] (snapshot saved, quick action failed, ...). They are
//!   mirrored in, and the host reports which of them were dismissed or ran out so the caller can
//!   remove them from the state;
//! - messages that belong to one screen only ("copied"), which any UI code can send with
//!   [`notify`] without touching application state.
//!
//! Native Windows toasts are separate (`notify_toast.rs`).

use std::time::Duration;

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Layout, Margin, Sense, Stroke};

use super::icons::{self, Icon};
use super::theme::{self, ButtonKind, radius, size, space, text};
use super::toast_action::ToastAction;
use super::toast_close;

/// How long a plain info or success toast stays.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// How long an info or success toast with a button ("Undo") stays, so there is time to reach it.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(10);
/// How many toasts are drawn at once; the rest wait their turn.
pub const MAX_VISIBLE: usize = 3;
/// The longest time one frame may count against the timers, so a window that was asleep does not
/// find its toasts already gone.
const MAX_FRAME_STEP: Duration = Duration::from_secs(1);

/// What a toast says, which sets its glyph and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    /// How long the toast stays on its own. Warnings and errors need the user's attention, so
    /// they stay until the user closes them (WCAG 2.2.1, timing adjustable).
    pub fn timeout(self) -> Option<Duration> {
        match self {
            ToastKind::Warning | ToastKind::Error => None,
            ToastKind::Info | ToastKind::Success => Some(TIMEOUT),
        }
    }

    /// Like [`ToastKind::timeout`], but longer when the toast has a button to press.
    fn timeout_with(self, has_action: bool) -> Option<Duration> {
        self.timeout()
            .map(|t| if has_action { ACTION_TIMEOUT } else { t })
    }
}

/// The one button a toast may carry, next to its close button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastButton {
    /// The visible caption, which is also the button's accessible name.
    pub label: String,
    pub action: ToastAction,
}

/// A toast to send with [`Notice::send`]: the message, its kind and an optional button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    kind: ToastKind,
    text: String,
    button: Option<ToastButton>,
}

impl Notice {
    pub fn new(kind: ToastKind, text: impl Into<String>) -> Self {
        Notice {
            kind,
            text: text.into(),
            button: None,
        }
    }

    /// Adds a button; pressing it closes the toast and hands `action` back from
    /// [`ToastHost::show`].
    pub fn with_action(mut self, label: impl Into<String>, action: ToastAction) -> Self {
        self.button = Some(ToastButton {
            label: label.into(),
            action,
        });
        self
    }

    /// Queues the toast from UI code that has only the egui context, see [`notify`].
    pub fn send(self, ctx: &egui::Context) {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Pending>(pending_id())
                .0
                .push(self);
        });
        ctx.request_repaint();
        if ctx.viewport_id() != egui::ViewportId::ROOT {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}

/// Identifies one toast while it is in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToastId(u64);

/// One message in the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub id: ToastId,
    pub kind: ToastKind,
    pub text: String,
    /// Mirrors a banner in the application state, which the caller removes when this goes away.
    pub banner: bool,
    /// The optional button next to the close button.
    pub button: Option<ToastButton>,
    /// Time left before it goes away; `None` stays until closed.
    remaining: Option<Duration>,
}

/// The ordered list of toasts and their countdowns. Pure logic, no egui.
#[derive(Debug)]
pub struct ToastQueue {
    /// Oldest first.
    items: Vec<Toast>,
    next_id: u64,
    max_visible: usize,
}

impl Default for ToastQueue {
    fn default() -> Self {
        ToastQueue::new(MAX_VISIBLE)
    }
}

impl ToastQueue {
    pub fn new(max_visible: usize) -> Self {
        ToastQueue {
            items: Vec::new(),
            next_id: 0,
            max_visible: max_visible.max(1),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Adds a message. The same message that is already queued is not stacked twice; its
    /// countdown starts over.
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) -> ToastId {
        self.push_notice(Notice::new(kind, text))
    }

    /// Adds a message that may carry a button. A repeat of a queued message takes the new
    /// button, so "Undo" always undoes the latest change.
    pub fn push_notice(&mut self, notice: Notice) -> ToastId {
        let Notice { kind, text, button } = notice;
        self.push_from(kind, text, false, false, button)
    }

    fn push_from(
        &mut self,
        kind: ToastKind,
        text: String,
        banner: bool,
        stays: bool,
        button: Option<ToastButton>,
    ) -> ToastId {
        let timeout = if stays {
            None
        } else {
            kind.timeout_with(button.is_some())
        };
        if let Some(t) = self
            .items
            .iter_mut()
            .find(|t| t.banner == banner && t.kind == kind && t.text == text)
        {
            t.remaining = timeout;
            t.button = button;
            return t.id;
        }
        let id = ToastId(self.next_id);
        self.next_id += 1;
        self.items.push(Toast {
            id,
            kind,
            text,
            banner,
            button,
            remaining: timeout,
        });
        id
    }

    /// Makes the banner-backed toasts match `banners` (in order): new banners are added, banners
    /// that no longer exist are dropped. Toasts from [`ToastQueue::push`] are left alone.
    ///
    /// Each entry is `(kind, text, stays)`. `stays` keeps a banner that needs the user (an update
    /// waiting to install, say) until it is closed, whatever its kind.
    pub fn sync_banners(&mut self, banners: &[(ToastKind, &str, bool)]) {
        self.sync_banners_with(banners, &|_| None);
    }

    /// [`Self::sync_banners`], where `button` gives a new banner its button, if any, from its
    /// text ("Open folder" on a "saved" banner, say).
    pub fn sync_banners_with(
        &mut self,
        banners: &[(ToastKind, &str, bool)],
        button: &dyn Fn(&str) -> Option<ToastButton>,
    ) {
        self.items.retain(|t| {
            !t.banner
                || banners
                    .iter()
                    .any(|(k, s, _)| *k == t.kind && *s == t.text.as_str())
        });
        for (kind, text, stays) in banners {
            let known = self
                .items
                .iter()
                .any(|t| t.banner && t.kind == *kind && t.text == *text);
            if !known {
                self.push_from(*kind, (*text).to_owned(), true, *stays, button(text));
            }
        }
    }

    /// The toasts to draw, newest first. Older ones wait until there is room.
    pub fn visible(&self) -> impl Iterator<Item = &Toast> {
        self.items.iter().rev().take(self.max_visible)
    }

    /// Removes a toast the user closed.
    pub fn dismiss(&mut self, id: ToastId) -> Option<Toast> {
        let at = self.items.iter().position(|t| t.id == id)?;
        Some(self.items.remove(at))
    }

    /// Counts `dt` against the visible toasts, except those in `held` (hovered or focused), and
    /// removes the ones that ran out. Toasts that wait for room do not count down.
    pub fn tick(&mut self, dt: Duration, held: &[ToastId]) -> Vec<Toast> {
        let first_visible = self.items.len().saturating_sub(self.max_visible);
        for t in &mut self.items[first_visible..] {
            if held.contains(&t.id) {
                continue;
            }
            if let Some(left) = &mut t.remaining {
                *left = left.saturating_sub(dt);
            }
        }
        let (gone, kept): (Vec<Toast>, Vec<Toast>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|t| t.remaining == Some(Duration::ZERO));
        self.items = kept;
        gone
    }

    /// The shortest time left among the visible toasts that count down, for scheduling a repaint.
    pub fn next_expiry(&self) -> Option<Duration> {
        self.visible().filter_map(|t| t.remaining).min()
    }
}

/// What the screens that have no application state send, see [`notify`].
#[derive(Clone, Default)]
struct Pending(Vec<Notice>);

fn pending_id() -> egui::Id {
    egui::Id::unique("camdeck.toast.pending")
}

/// Shows a toast from UI code that has only the egui context, for example "copied". It appears
/// on the next frame of the main window, which draws the stack; a call from a child viewport
/// (a pop-out window) wakes the main window as well, or the toast would wait for its next input.
pub fn notify(ctx: &egui::Context, kind: ToastKind, message: impl Into<String>) {
    Notice::new(kind, message).send(ctx);
}

/// What [`ToastHost::show`] reports back for one frame.
#[derive(Debug, Default)]
pub struct ToastEvents {
    /// Banner-backed toasts that were closed or ran out; the caller removes those banners.
    pub gone_banners: Vec<Toast>,
    /// Buttons pressed this frame; see [`super::toast_action::handle`].
    pub actions: Vec<ToastAction>,
    /// Buttons whose toast was closed or ran out without a press; see
    /// [`super::toast_action::lapse`].
    pub lapsed: Vec<ToastAction>,
}

/// The toast queue plus the clock it counts against. Lives in the UI state.
#[derive(Debug, Default)]
pub struct ToastHost {
    queue: ToastQueue,
    last_time: Option<f64>,
}

impl ToastHost {
    pub fn queue(&self) -> &ToastQueue {
        &self.queue
    }

    /// Draws the stack and advances the countdowns. Reports the banner-backed toasts that were
    /// closed or ran out and the buttons that were pressed this frame.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        banners: &[(ToastKind, &str, bool)],
    ) -> ToastEvents {
        self.show_with(ctx, banners, &|_| None)
    }

    /// [`Self::show`], where `button` gives a new banner its button (see
    /// [`ToastQueue::sync_banners_with`]).
    pub fn show_with(
        &mut self,
        ctx: &egui::Context,
        banners: &[(ToastKind, &str, bool)],
        button: &dyn Fn(&str) -> Option<ToastButton>,
    ) -> ToastEvents {
        let now = ctx.input(|i| i.time);
        let step = self
            .last_time
            .map(|last| Duration::from_secs_f64((now - last).max(0.0)).min(MAX_FRAME_STEP))
            .unwrap_or_default();
        self.last_time = Some(now);

        let pending = ctx.data_mut(|d| {
            std::mem::take(&mut d.get_temp_mut_or_default::<Pending>(pending_id()).0)
        });
        for notice in pending {
            self.queue.push_notice(notice);
        }
        self.queue.sync_banners_with(banners, button);
        if self.queue.is_empty() {
            self.last_time = None;
            return ToastEvents::default();
        }

        let mut held = Vec::new();
        let mut closed = Vec::new();
        let mut actions = Vec::new();
        let width = size::TOAST_W.min(ctx.content_rect().width() * 0.92);
        egui::Area::new(egui::Id::unique("camdeck.toasts"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -space::LG))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_max_width(width);
                ui.spacing_mut().item_spacing.y = size::TOAST_GAP;
                for toast in self.queue.visible() {
                    let state = draw_toast(ui, toast, width);
                    if state.held {
                        held.push(toast.id);
                    }
                    if state.pressed {
                        actions.extend(toast.button.as_ref().map(|b| b.action.clone()));
                    }
                    if state.closed || state.pressed {
                        closed.push(toast.id);
                    }
                }
            });

        let mut removed = Vec::new();
        for id in closed {
            removed.extend(self.queue.dismiss(id));
        }
        removed.extend(self.queue.tick(step, &held));
        if let Some(left) = self.queue.next_expiry() {
            ctx.request_repaint_after(left.min(MAX_FRAME_STEP).max(Duration::from_millis(16)));
        }
        let lapsed = unpressed(&removed, &actions);
        removed.retain(|t| t.banner);
        ToastEvents {
            gone_banners: removed,
            actions,
            lapsed,
        }
    }
}

/// The buttons of the `removed` toasts that were not pressed: their offer ran out.
fn unpressed(removed: &[Toast], pressed: &[ToastAction]) -> Vec<ToastAction> {
    removed
        .iter()
        .filter_map(|t| t.button.as_ref().map(|b| b.action.clone()))
        .filter(|a| !pressed.contains(a))
        .collect()
}

/// What one drawn toast reports back.
struct Drawn {
    /// The pointer is over it or its close button has the keyboard focus: do not count down.
    held: bool,
    closed: bool,
    /// Its button was pressed.
    pressed: bool,
}

fn glyph(kind: ToastKind) -> (Icon, Color32) {
    let p = theme::palette();
    match kind {
        ToastKind::Info => (Icon::Info, p.info),
        ToastKind::Success => (Icon::Check, p.online),
        ToastKind::Warning => (Icon::Warning, p.warning),
        // There is no separate error glyph; the danger colour and the left border tell it apart.
        ToastKind::Error => (Icon::Warning, p.danger),
    }
}

/// A message may wrap over this many lines before it is cut with an ellipsis (UX-60).
const MAX_ROWS: usize = 6;

fn draw_toast(ui: &mut egui::Ui, toast: &Toast, width: f32) -> Drawn {
    let p = theme::palette();
    let (icon, tone) = glyph(toast.kind);
    let margin = Margin::symmetric(space::MD as i8, space::S10 as i8);
    // The frame adds its margin and a 1 px border to the width and height we set here.
    let content_w = width - 2.0 * space::MD - 2.0;
    let glyph_side = size::TOAST_ICON;
    let gap = space::SM;
    let caption = toast.button.as_ref().map(|b| b.label.as_str());
    let button_w = caption.map_or(0.0, |label| action_width(ui, label) + gap);
    let text_w = content_w - glyph_side - size::TOAST_CLOSE - 2.0 * gap - button_w;
    let mut closed = false;
    let mut pressed = false;
    let mut close_focused = false;
    let mut button_focused = false;

    let framed = egui::Frame::new()
        .fill(theme::toast_surface())
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::TOAST)
        .shadow(theme::toast_shadow())
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(content_w);
            ui.set_min_height(size::TOAST_MIN_H - 2.0 * space::S10 - 2.0);
            ui.spacing_mut().item_spacing.x = gap;
            let mut job = egui::text::LayoutJob::simple(
                toast.text.clone(),
                theme::font(text::BODY_SM),
                p.text,
                text_w,
            );
            job.wrap.max_rows = MAX_ROWS;
            let galley = ui.painter().layout_job(job);
            // Size the row before laying it out: a growing horizontal row centres each item on
            // the height it had so far, which left the glyph above a two-line message.
            let button_h = if caption.is_some() {
                size::MIN_HIT
            } else {
                0.0
            };
            let row_h = galley
                .size()
                .y
                .max(glyph_side)
                .max(size::TOAST_CLOSE)
                .max(button_h);
            ui.allocate_ui_with_layout(
                egui::vec2(content_w, row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_height(row_h);
                    let (g, _) =
                        ui.allocate_exact_size(egui::vec2(glyph_side, glyph_side), Sense::hover());
                    icons::paint(ui.painter(), g, icon, tone);

                    ui.allocate_ui_with_layout(
                        egui::vec2(text_w, row_h),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_width(text_w);
                            let elided = galley.elided;
                            let (rect, text) =
                                ui.allocate_exact_size(galley.size(), Sense::hover());
                            ui.painter().galley(rect.min, galley, p.text);
                            // A message wraps over up to `MAX_ROWS` lines. Past that it is cut with
                            // an ellipsis and the whole of it shows on hover (screen readers get it
                            // from the region).
                            if elided {
                                text.on_hover_text(toast.text.clone());
                            }
                        },
                    );

                    if let Some(label) = caption {
                        let button = theme::add_kind(
                            ui,
                            ButtonKind::Ghost,
                            theme::button(ButtonKind::Ghost, label)
                                .min_size(egui::vec2(0.0, size::MIN_HIT)),
                            true,
                        );
                        button_focused = button.has_focus();
                        pressed = button.clicked();
                    }

                    let close = toast_close::button(ui, toast.id.0);
                    close_focused = close.has_focus();
                    // Escape on the focused close button closes the toast, like a dialog.
                    // egui drops the focus when Escape arrives, so ask whether the button had it
                    // a frame ago.
                    // The key is consumed so it does not also leave fullscreen or close a dialog
                    // drawn later in the frame.
                    let escaped = ui.memory(|m| m.had_focus_last_frame(close.id))
                        && ui
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                    if close.clicked() || escaped {
                        closed = true;
                    }
                },
            );
        });
    let rect = framed.response.rect;

    // Warning and error carry a 4 px left border, so the variant reads without colour.
    if matches!(toast.kind, ToastKind::Warning | ToastKind::Error) {
        let strip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 4.0, rect.max.y));
        ui.painter().with_clip_rect(strip).rect_filled(
            rect,
            CornerRadius::same(radius::TOAST),
            tone,
        );
    }

    let region = ui.interact(
        rect,
        egui::Id::unique(("camdeck.toast", toast.id.0)),
        Sense::hover(),
    );
    let alert = toast.kind == ToastKind::Error;
    ui.ctx().accesskit_node_builder(region.id, |node| {
        node.set_role(if alert {
            egui::accesskit::Role::Alert
        } else {
            egui::accesskit::Role::Status
        });
        node.set_label(toast.text.clone());
        node.set_live(if alert {
            egui::accesskit::Live::Assertive
        } else {
            egui::accesskit::Live::Polite
        });
    });

    Drawn {
        held: close_focused || button_focused || ui.rect_contains_pointer(rect),
        closed,
        pressed,
    }
}

/// The width of a toast button with `label`, padding included.
fn action_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font_semibold(text::BODY),
        theme::palette().text,
    );
    galley.size().x + 2.0 * ui.spacing().button_padding.x + 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;

    const SEC: Duration = Duration::from_secs(1);

    fn texts(q: &ToastQueue) -> Vec<&str> {
        q.visible().map(|t| t.text.as_str()).collect()
    }

    /// Runs `notify` in one pass of `viewport` and returns the viewports asked to repaint.
    fn repaints_after_notify_in(viewport: egui::ViewportId) -> Vec<egui::ViewportId> {
        let ctx = egui::Context::default();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = asked.clone();
        ctx.set_request_repaint_callback(move |info| sink.lock().unwrap().push(info.viewport_id));
        let mut input = egui::RawInput {
            viewport_id: viewport,
            ..Default::default()
        };
        input.viewports.insert(viewport, Default::default());
        let mut out = ctx.run_ui(input, |ui| {
            asked.lock().unwrap().clear();
            notify(ui.ctx(), ToastKind::Success, "Copied");
        });
        out.textures_delta.clear();
        asked.lock().unwrap().clone()
    }

    #[test]
    fn a_toast_from_a_child_window_wakes_the_main_window_that_draws_it() {
        let child = egui::ViewportId::from_hash_of("camdeck.test.popout");
        let asked = repaints_after_notify_in(child);
        assert!(asked.contains(&egui::ViewportId::ROOT), "{asked:?}");
        // From the main window itself no other viewport is woken.
        let asked = repaints_after_notify_in(egui::ViewportId::ROOT);
        assert!(
            asked.iter().all(|v| *v == egui::ViewportId::ROOT),
            "{asked:?}"
        );
    }

    #[test]
    fn the_newest_toast_is_listed_first() {
        let mut q = ToastQueue::default();
        q.push(ToastKind::Info, "one");
        q.push(ToastKind::Success, "two");
        assert_eq!(texts(&q), ["two", "one"]);
    }

    #[test]
    fn the_same_message_is_not_stacked_twice_and_restarts_its_countdown() {
        let mut q = ToastQueue::default();
        let a = q.push(ToastKind::Info, "saved");
        q.tick(4 * SEC, &[]);
        let b = q.push(ToastKind::Info, "saved");
        assert_eq!(a, b);
        assert_eq!(q.len(), 1);
        // The countdown restarted: 4 s after the second push it is still there.
        assert!(q.tick(4 * SEC, &[]).is_empty());
        assert_eq!(q.tick(SEC, &[]).len(), 1);
    }

    #[test]
    fn info_and_success_expire_after_five_seconds() {
        for kind in [ToastKind::Info, ToastKind::Success] {
            let mut q = ToastQueue::default();
            q.push(kind, "x");
            assert!(
                q.tick(Duration::from_millis(4_900), &[]).is_empty(),
                "{kind:?}"
            );
            let gone = q.tick(Duration::from_millis(100), &[]);
            assert_eq!(gone.len(), 1, "{kind:?}");
            assert!(q.is_empty());
        }
    }

    #[test]
    fn an_error_stays_until_it_is_closed() {
        let mut q = ToastQueue::default();
        let id = q.push(ToastKind::Error, "it broke");
        assert!(q.tick(Duration::from_secs(3600), &[]).is_empty());
        assert_eq!(q.next_expiry(), None);
        assert_eq!(q.dismiss(id).map(|t| t.text), Some("it broke".to_owned()));
        assert!(q.is_empty());
    }

    #[test]
    fn a_warning_needs_the_user_and_stays_until_it_is_closed() {
        let mut q = ToastQueue::default();
        let id = q.push(ToastKind::Warning, "Settings were not saved");
        assert!(q.tick(Duration::from_secs(3600), &[]).is_empty());
        assert_eq!(q.next_expiry(), None);
        assert!(q.dismiss(id).is_some());
    }

    #[test]
    fn a_banner_marked_to_stay_does_not_run_out_but_a_plain_one_does() {
        let mut q = ToastQueue::default();
        q.sync_banners(&[
            (ToastKind::Info, "Update ready", true),
            (ToastKind::Info, "Clip saved", false),
        ]);
        let gone = q.tick(Duration::from_secs(3600), &[]);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "Clip saved");
        assert_eq!(texts(&q), ["Update ready"]);
        assert_eq!(q.next_expiry(), None);
    }

    #[test]
    fn a_held_toast_does_not_count_down() {
        let mut q = ToastQueue::default();
        let held = q.push(ToastKind::Info, "held");
        q.push(ToastKind::Info, "free");
        let gone = q.tick(10 * SEC, &[held]);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "free");
        assert_eq!(texts(&q), ["held"]);
        // Released, it counts from where it was paused: the full five seconds.
        assert!(q.tick(4 * SEC, &[]).is_empty());
        assert_eq!(q.tick(SEC, &[]).len(), 1);
    }

    #[test]
    fn only_the_newest_three_are_visible_and_the_rest_wait_without_counting_down() {
        let mut q = ToastQueue::default();
        for n in 0..5 {
            q.push(ToastKind::Info, format!("m{n}"));
        }
        assert_eq!(texts(&q), ["m4", "m3", "m2"]);
        // Three seconds pass: the hidden m0 and m1 have not started.
        q.tick(3 * SEC, &[]);
        // m4..m2 run out at 5 s; the hidden pair then takes its turn with a full countdown.
        let gone = q.tick(2 * SEC, &[]);
        assert_eq!(gone.len(), 3);
        assert_eq!(texts(&q), ["m1", "m0"]);
        assert!(q.tick(4 * SEC, &[]).is_empty());
        assert_eq!(q.tick(SEC, &[]).len(), 2);
    }

    #[test]
    fn dismissing_a_visible_toast_lets_a_waiting_one_in() {
        let mut q = ToastQueue::new(2);
        let first = q.push(ToastKind::Error, "a");
        q.push(ToastKind::Error, "b");
        q.push(ToastKind::Error, "c");
        assert_eq!(texts(&q), ["c", "b"]);
        // `first` is not visible, so dismissing it by id still works and changes nothing shown.
        assert!(q.dismiss(first).is_some());
        assert_eq!(texts(&q), ["c", "b"]);
        assert!(q.dismiss(ToastId(999)).is_none());
    }

    #[test]
    fn banners_are_mirrored_and_removed_when_the_state_drops_them() {
        let mut q = ToastQueue::default();
        q.push(ToastKind::Success, "local");
        q.sync_banners(&[
            (ToastKind::Error, "e", false),
            (ToastKind::Info, "i", false),
        ]);
        assert_eq!(texts(&q), ["i", "e", "local"]);
        // Syncing again adds nothing.
        q.sync_banners(&[
            (ToastKind::Error, "e", false),
            (ToastKind::Info, "i", false),
        ]);
        assert_eq!(q.len(), 3);
        q.sync_banners(&[(ToastKind::Info, "i", false)]);
        assert_eq!(texts(&q), ["i", "local"]);
    }

    // ---- egui side ----

    fn frame(
        ctx: &egui::Context,
        host: &mut ToastHost,
        time: f64,
        banners: &[(ToastKind, &str, bool)],
        events: Vec<egui::Event>,
    ) -> (Vec<Toast>, egui::FullOutput) {
        let mut removed = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(time),
            events,
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            removed = host.show(ui.ctx(), banners).gone_banners;
        });
        out.textures_delta.clear();
        (removed, out)
    }

    /// Two frames at the same time: egui hides an `Area` on its first frame (the sizing pass).
    fn settle(
        ctx: &egui::Context,
        host: &mut ToastHost,
        time: f64,
        banners: &[(ToastKind, &str, bool)],
    ) -> egui::FullOutput {
        let (_, _) = frame(ctx, host, time, banners, vec![]);
        frame(ctx, host, time, banners, vec![]).1
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        ctx
    }

    fn node_named(
        out: &egui::FullOutput,
        label: &str,
    ) -> Option<(
        egui::accesskit::Role,
        Option<egui::accesskit::Live>,
        egui::accesskit::Rect,
    )> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .map(|(_, n)| (n.role(), n.live(), n.bounds().unwrap_or_default()))
    }

    fn flat(shapes: &[egui::Shape]) -> Vec<&egui::Shape> {
        let mut out = Vec::new();
        for s in shapes {
            match s {
                egui::Shape::Vec(v) => out.extend(flat(v)),
                s => out.push(s),
            }
        }
        out
    }

    /// The painted centre of an info toast's glyph (the centre of its ring, the only stroked
    /// circle in a toast) and the rect of the painted `message` text.
    fn glyph_and_text(out: &egui::FullOutput, message: &str) -> (egui::Pos2, egui::Rect) {
        let shapes: Vec<egui::Shape> = out.shapes.iter().map(|c| c.shape.clone()).collect();
        let mut glyph = None;
        let mut text = None;
        for s in flat(&shapes) {
            match s {
                // The toast is still fading in, so tell the ring by its stroke, not its colour.
                egui::Shape::Circle(c) if c.stroke.width > 0.0 => glyph = Some(c.center),
                egui::Shape::Text(t) if t.galley.text() == message => {
                    text = Some(t.galley.rect.translate(t.pos.to_vec2()));
                }
                _ => {}
            }
        }
        (
            glyph.expect("the info glyph is painted"),
            text.expect("the message is painted"),
        )
    }

    fn assert_glyph_centred_on_text(message: &str) {
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Info, message);
        let out = settle(&ctx, &mut host, 0.0, &[]);
        let (glyph, text) = glyph_and_text(&out, message);
        assert!(
            (glyph.y - text.center().y).abs() <= 1.0,
            "glyph centre {} vs text centre {} for {message:?}",
            glyph.y,
            text.center().y
        );
    }

    #[test]
    fn the_glyph_is_centred_on_a_one_line_message() {
        assert_glyph_centred_on_text("Saved");
    }

    #[test]
    fn the_glyph_is_centred_on_a_two_line_message() {
        let long = "The recording could not be saved because the folder is not writable.";
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Info, long);
        let out = settle(&ctx, &mut host, 0.0, &[]);
        let (_, text) = glyph_and_text(&out, long);
        assert!(
            text.height() > theme::font(text::BODY_SM).size * 1.5,
            "the message wraps to two lines"
        );
        assert_glyph_centred_on_text(long);
    }

    #[test]
    fn a_toast_is_a_polite_status_region_in_the_accessibility_tree() {
        use egui::accesskit::{Live, Role};
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Success, "Snapshot saved");
        // The message is queued during the frame that drains it and drawn in the same frame.
        let out = settle(&ctx, &mut host, 0.0, &[]);
        let (role, live, _) = node_named(&out, "Snapshot saved").expect("the toast has a node");
        assert_eq!(role, Role::Status);
        assert_eq!(live, Some(Live::Polite));
        // Its close button is a named, focusable button.
        let (role, _, _) = node_named(&out, i18n::dismiss()).expect("the close button has a node");
        assert_eq!(role, Role::Button);
    }

    #[test]
    fn an_error_toast_is_an_assertive_alert() {
        use egui::accesskit::{Live, Role};
        let ctx = setup();
        let mut host = ToastHost::default();
        let out = settle(
            &ctx,
            &mut host,
            0.0,
            &[(ToastKind::Error, "Sign-in failed", false)],
        );
        let (role, live, _) = node_named(&out, "Sign-in failed").expect("the toast has a node");
        assert_eq!(role, Role::Alert);
        assert_eq!(live, Some(Live::Assertive));
    }

    #[test]
    fn a_toast_sits_at_the_bottom_centre_16_above_the_edge() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let out = settle(&ctx, &mut host, 0.0, &[(ToastKind::Info, "Hello", false)]);
        // The close button is the right-most control: the toast is 360 wide and centred on the
        // 800 px window (x 220 to 580), with 12 px of padding and a 1 px border inside.
        let (_, _, b) = node_named(&out, i18n::dismiss()).expect("node");
        // The hit area reaches (MIN_HIT - TOAST_CLOSE) / 2 past the drawn square on each side.
        let reach = f64::from(size::MIN_HIT - size::TOAST_CLOSE) / 2.0;
        let right = 400.0 + f64::from(size::TOAST_W) / 2.0 - 13.0 + reach;
        assert!(
            (b.x1 - right).abs() < 2.0,
            "right edge {} want {right}",
            b.x1
        );
        // The toast ends 16 above the bottom edge; its close button ends inside it, less than
        // the 10 px padding plus a little slack above that.
        let toast_bottom = 600.0 - f64::from(space::LG);
        assert!(
            b.y1 <= toast_bottom && b.y1 > toast_bottom - 14.0,
            "bottom edge {}",
            b.y1
        );
    }

    #[test]
    fn a_local_toast_goes_away_on_its_own_after_five_seconds_of_frame_time() {
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Info, "Copied");
        let mut t = 0.0;
        let (_, _out) = frame(&ctx, &mut host, t, &[], vec![]);
        assert_eq!(host.queue().len(), 1);
        // Frames a second apart (the step per frame is capped at one second).
        for _ in 0..4 {
            t += 1.0;
            frame(&ctx, &mut host, t, &[], vec![]);
        }
        assert_eq!(host.queue().len(), 1, "4 s in");
        t += 1.0;
        frame(&ctx, &mut host, t, &[], vec![]);
        assert!(host.queue().is_empty(), "5 s in");
    }

    #[test]
    fn a_banner_toast_that_runs_out_is_reported_so_the_state_can_drop_it() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let banners = [(ToastKind::Success, "Clip saved", false)];
        let mut reported = Vec::new();
        let mut t = 0.0;
        for _ in 0..7 {
            let (removed, _) = frame(&ctx, &mut host, t, &banners, vec![]);
            reported.extend(removed);
            t += 1.0;
        }
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0].text, "Clip saved");
        assert!(reported[0].banner);
    }

    fn click(at: egui::Pos2) -> Vec<Vec<egui::Event>> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
    }

    #[test]
    fn the_close_button_dismisses_a_banner_toast() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let banners = [(ToastKind::Error, "Quick action failed", false)];
        let out = settle(&ctx, &mut host, 0.0, &banners);
        let (_, _, b) = node_named(&out, i18n::dismiss()).expect("close button");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let mut reported = Vec::new();
        for (n, events) in click(at).into_iter().enumerate() {
            let (removed, _) = frame(&ctx, &mut host, 0.1 * (n + 1) as f64, &banners, events);
            reported.extend(removed);
        }
        assert_eq!(
            reported.len(),
            1,
            "the click on the close button reaches it"
        );
        assert_eq!(reported[0].text, "Quick action failed");
    }

    #[test]
    fn hovering_a_toast_pauses_its_countdown() {
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Info, "Hover me");
        let out = settle(&ctx, &mut host, 0.0, &[]);
        // The node of the region has no bounds; the close button sits inside the toast.
        let (_, _, b) = node_named(&out, i18n::dismiss()).expect("node");
        let over = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        frame(
            &ctx,
            &mut host,
            0.1,
            &[],
            vec![egui::Event::PointerMoved(over)],
        );
        // A minute of frames with the pointer still on it: the toast stays.
        let mut t = 0.1;
        for _ in 0..60 {
            t += 1.0;
            frame(&ctx, &mut host, t, &[], vec![]);
        }
        assert_eq!(host.queue().len(), 1, "paused while hovered");
        // The pointer leaves; five more seconds and it is gone.
        frame(
            &ctx,
            &mut host,
            t + 0.1,
            &[],
            vec![egui::Event::PointerMoved(egui::pos2(5.0, 5.0))],
        );
        t += 0.1;
        for _ in 0..6 {
            t += 1.0;
            frame(&ctx, &mut host, t, &[], vec![]);
        }
        assert!(host.queue().is_empty());
    }

    /// Text shown in a tooltip: egui exposes a tooltip's label with the text as its value.
    fn tooltips_saying(out: &egui::FullOutput, message: &str) -> usize {
        out.platform_output
            .accesskit_update
            .as_ref()
            .map_or(0, |u| {
                u.nodes
                    .iter()
                    .filter(|(_, n)| {
                        n.role() == egui::accesskit::Role::Label && n.value() == Some(message)
                    })
                    .count()
            })
    }

    fn nodes_named(out: &egui::FullOutput, label: &str) -> usize {
        out.platform_output
            .accesskit_update
            .as_ref()
            .map_or(0, |u| {
                u.nodes
                    .iter()
                    .filter(|(_, n)| n.label() == Some(label))
                    .count()
            })
    }

    /// Hovers the toast text (just left of the close button) long enough for a tooltip.
    fn hover_text(ctx: &egui::Context, host: &mut ToastHost, message: &str) -> egui::FullOutput {
        notify(ctx, ToastKind::Error, message);
        let out = settle(ctx, host, 0.0, &[]);
        assert_eq!(
            nodes_named(&out, message),
            1,
            "the region carries the full text"
        );
        let (_, _, b) = node_named(&out, i18n::dismiss()).expect("close button");
        let over = egui::pos2(b.x0 as f32 - 30.0, ((b.y0 + b.y1) / 2.0) as f32);
        frame(ctx, host, 0.1, &[], vec![egui::Event::PointerMoved(over)]);
        let mut out = None;
        for n in 1..=10 {
            out = Some(frame(ctx, host, 0.1 + 0.2 * f64::from(n), &[], vec![]).1);
        }
        out.expect("frames ran")
    }

    /// The painted message text of the toast, as laid out.
    fn painted_text(out: &egui::FullOutput, message: &str) -> std::sync::Arc<egui::Galley> {
        let shapes: Vec<egui::Shape> = out.shapes.iter().map(|c| c.shape.clone()).collect();
        flat(&shapes)
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == message => Some(t.galley.clone()),
                _ => None,
            })
            .expect("the message is painted")
    }

    #[test]
    fn a_long_message_wraps_over_all_its_lines_and_is_not_cut() {
        let long = "The recording could not be saved because the folder is not writable, so \
                    pick another folder in Settings and try again.";
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Error, long);
        let out = settle(&ctx, &mut host, 0.0, &[]);
        let galley = painted_text(&out, long);
        assert!(!galley.elided, "nothing is cut with an ellipsis");
        assert!(
            galley.rows.len() > 2,
            "the message needs more than two lines, got {}",
            galley.rows.len()
        );
        assert!(galley.rows.len() <= MAX_ROWS);
        assert_eq!(
            nodes_named(&out, long),
            1,
            "the region carries the full text"
        );
        // The toast still sits 16 px above the bottom edge, grown to hold every line.
        let (_, _, b) = node_named(&out, i18n::dismiss()).expect("close button");
        assert!(b.y1 < 600.0 - f64::from(space::LG));
    }

    #[test]
    fn a_toast_with_a_long_message_is_taller_than_one_with_a_short_one() {
        let long = "The recording could not be saved because the folder is not writable, so \
                    pick another folder in Settings and try again.";
        let height_of = |message: &str| {
            let ctx = setup();
            let mut host = ToastHost::default();
            notify(&ctx, ToastKind::Info, message);
            let out = settle(&ctx, &mut host, 0.0, &[]);
            // Toasts end 16 px above the bottom edge, so a taller one reaches higher up and
            // its close button, which sits in the toast's first rows, is higher too.
            let (_, _, b) = node_named(&out, i18n::dismiss()).expect("close button");
            600.0 - (b.y0 + b.y1) / 2.0
        };
        let (long_h, short_h) = (height_of(long), height_of("Saved"));
        assert!(long_h > short_h + 4.0, "long {long_h}, short {short_h}");
    }

    #[test]
    fn the_close_button_has_a_32_px_hit_area_around_a_24_px_icon() {
        let ctx = setup();
        let mut host = ToastHost::default();
        notify(&ctx, ToastKind::Info, "Saved");
        let out = settle(&ctx, &mut host, 0.0, &[]);
        let (role, _, b) = node_named(&out, i18n::dismiss()).expect("close button");
        assert_eq!(role, egui::accesskit::Role::Button);
        assert!(
            (b.x1 - b.x0 - f64::from(size::MIN_HIT)).abs() < 0.5
                && (b.y1 - b.y0 - f64::from(size::MIN_HIT)).abs() < 0.5,
            "hit area is {}x{}",
            b.x1 - b.x0,
            b.y1 - b.y0
        );
    }

    #[test]
    fn a_message_longer_than_the_cap_is_cut_and_shows_in_full_on_hover() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let long =
            "The recording could not be saved because the folder is not writable. ".repeat(10);
        let out = hover_text(&ctx, &mut host, long.trim());
        // The region keeps the full text for screen readers, and the tooltip shows it too.
        assert_eq!(nodes_named(&out, long.trim()), 1);
        assert_eq!(
            tooltips_saying(&out, long.trim()),
            1,
            "the hover text has the whole message"
        );
    }

    #[test]
    fn a_short_message_has_no_tooltip() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let out = hover_text(&ctx, &mut host, "Saved");
        assert_eq!(nodes_named(&out, "Saved"), 1);
        assert_eq!(tooltips_saying(&out, "Saved"), 0);
    }

    #[test]
    fn tab_reaches_the_close_button_and_escape_closes_the_toast() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let banners = [(ToastKind::Error, "Stuck", false)];
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        settle(&ctx, &mut host, 0.0, &banners);
        frame(
            &ctx,
            &mut host,
            0.1,
            &banners,
            vec![key(egui::Key::Tab, true)],
        );
        frame(
            &ctx,
            &mut host,
            0.2,
            &banners,
            vec![key(egui::Key::Tab, false)],
        );
        let (removed, _) = frame(
            &ctx,
            &mut host,
            0.3,
            &banners,
            vec![key(egui::Key::Escape, true)],
        );
        assert_eq!(
            removed.len(),
            1,
            "Escape on the focused close button closes it"
        );
    }

    #[test]
    fn escape_that_closes_a_toast_is_consumed_and_not_seen_by_later_ui() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let banners = [(ToastKind::Error, "Stuck", false)];
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        settle(&ctx, &mut host, 0.0, &banners);
        frame(
            &ctx,
            &mut host,
            0.1,
            &banners,
            vec![key(egui::Key::Tab, true)],
        );
        frame(
            &ctx,
            &mut host,
            0.2,
            &banners,
            vec![key(egui::Key::Tab, false)],
        );
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(0.3),
            events: vec![key(egui::Key::Escape, true)],
            ..egui::RawInput::default()
        };
        let mut removed = Vec::new();
        let mut later_saw_escape = true;
        let mut out = ctx.run_ui(input, |ui| {
            removed = host.show(ui.ctx(), &banners).gone_banners;
            // What the fullscreen grid, drawn after the toasts, would check.
            later_saw_escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        out.textures_delta.clear();
        assert_eq!(removed.len(), 1, "the toast closed");
        assert!(!later_saw_escape, "the Escape was consumed by the toast");
    }

    #[test]
    fn escape_without_a_focused_toast_is_left_for_the_rest_of_the_ui() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let banners = [(ToastKind::Error, "Stuck", false)];
        settle(&ctx, &mut host, 0.0, &banners);
        let input = egui::RawInput {
            time: Some(0.1),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut removed = Vec::new();
        let mut later_saw_escape = false;
        let mut out = ctx.run_ui(input, |ui| {
            removed = host.show(ui.ctx(), &banners).gone_banners;
            later_saw_escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        out.textures_delta.clear();
        assert!(removed.is_empty());
        assert!(later_saw_escape);
    }
}
