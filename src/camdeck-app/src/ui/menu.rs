//! Anchored tile menus: one fixed width, one scroll cap, one set of section parts.
//!
//! The "More" menu of a tile (and any entry added to it later) goes through [`anchored`], so
//! it has the same width on every tile, never outgrows the window, scrolls when the window is
//! short, and closes on Escape or an outside click. [`heading`], [`segmented`], [`action`]
//! and [`separator`] are the shared building blocks of its sections.

use eframe::egui::{self, CornerRadius, RichText, Stroke};

use super::icons::{self, Icon};
use super::modal;
use super::theme::{self, radius, size, space, text};

/// Preferred content width of a tile menu, in points.
pub const WIDTH: f32 = 264.0;
/// The narrowest a tile menu is squeezed to in a very small window.
const MIN_WIDTH: f32 = size::MENU_MIN_W;
/// What the popup frame adds around the content across both sides: the [`size::MENU_PAD`]
/// padding and the 1 px border, left and right.
const FRAME_PAD: f32 = 2.0 * (size::MENU_PAD + 1.0);

/// Content width of a tile menu in a viewport `viewport_w` points wide: [`WIDTH`], or less
/// when the window is too narrow to hold it with a small margin on both sides.
pub fn width_for(viewport_w: f32) -> f32 {
    if viewport_w <= 0.0 {
        return WIDTH;
    }
    (viewport_w - 2.0 * space::SM - FRAME_PAD).clamp(MIN_WIDTH.min(WIDTH), WIDTH)
}

/// Shows a menu popup under `anchor` and returns what `add` returned while it is open.
///
/// The content is exactly [`width_for`] wide (egui sizes a menu from its widest child, which
/// let a scroll area stretch it to the default 600 point area width), so the popup is
/// measured right on the first frame and egui can pick the side that fits the window.
pub fn anchored<R>(
    anchor: &egui::Response,
    id: egui::Id,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let popup = egui::Popup::menu(anchor)
        .id(id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    sized(popup, &anchor.ctx, id.with("scroll"), WIDTH, add)
}

/// Shows a menu popup under `anchor` with preferred content width `want_width` (clamped to the
/// viewport width), returning what `add` returned while open. Used by wider anchored pickers
/// such as the two-column PTZ preset thumbnail grid (ADR-0056).
pub fn anchored_wide<R>(
    anchor: &egui::Response,
    id: egui::Id,
    want_width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let popup = egui::Popup::menu(anchor)
        .id(id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    sized_wide(popup, &anchor.ctx, id.with("scroll"), want_width, add)
}

/// Content width for a wider anchored popup that wants `want` points, clamped to fit `viewport_w`.
pub fn fit_wide(want: f32, viewport_w: f32) -> f32 {
    if viewport_w <= 0.0 {
        return want;
    }
    (viewport_w - 2.0 * space::SM - FRAME_PAD).clamp(MIN_WIDTH.min(want), want)
}

fn sized_wide<R>(
    popup: egui::Popup<'_>,
    ctx: &egui::Context,
    scroll_id: egui::Id,
    want: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let viewport = ctx.content_rect();
    let width = fit_wide(want, viewport.width());
    let max_h = modal::max_popup_height(viewport.height());
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(menu_margin());
    popup
        .frame(frame)
        .show(|ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(scroll_id)
                .max_width(width)
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, add)
                .inner
        })
        .map(|r| r.inner)
}

/// Width of a plain pick list (empty-slot camera choice, right-click menu): narrower than
/// the settings menu, still fixed so it never balloons with a long camera name.
pub const LIST_WIDTH: f32 = 220.0;

/// Shows a pick-list popup: one fixed [`LIST_WIDTH`], one scroll cap, closes after a click,
/// on Escape and on an outside click. `popup` is `Popup::menu(..)` or `Popup::context_menu(..)`.
pub fn list<R>(
    popup: egui::Popup<'_>,
    ctx: &egui::Context,
    salt: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    sized(
        popup,
        ctx,
        egui::Id::unique(("camdeck.menu.list", salt)),
        LIST_WIDTH,
        add,
    )
}

/// Width of a menu content area when the window is `viewport_w` points wide and the menu
/// wants `want`: `want`, or less in a window too narrow to hold it.
pub fn fit_width(want: f32, viewport_w: f32) -> f32 {
    want.min(width_for(viewport_w)).max(MIN_WIDTH.min(want))
}

fn sized<R>(
    popup: egui::Popup<'_>,
    ctx: &egui::Context,
    scroll_id: egui::Id,
    want: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let viewport = ctx.content_rect();
    let width = fit_width(want, viewport.width());
    let max_h = modal::max_popup_height(viewport.height());
    // Every menu gets the menu padding, not egui's shared popup margin (tooltips, combo boxes),
    // so a row never runs up to the rounded border.
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(menu_margin());
    popup
        .frame(frame)
        .show(|ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(scroll_id)
                .max_width(width)
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, add)
                .inner
        })
        .map(|r| r.inner)
}

/// The padding inside a menu's border, [`size::MENU_PAD`] on every side.
fn menu_margin() -> egui::Margin {
    egui::Margin::same(size::MENU_PAD as i8)
}

/// Lays out `add` [`size::MENU_ROW_INSET`] in from both sides of the menu, so text content
/// (headings, labels, switches, sliders, segmented controls) starts where the icon of an
/// [`action`] row starts instead of on the menu's edge. Action and pick-list rows stay outside
/// it: they are full width and inset their own content.
pub fn inset<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(size::MENU_ROW_INSET as i8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// One row of a pick list: full width, left aligned, a long label is cut with an ellipsis
/// (and shown whole on hover) instead of widening the popup. Announced as a menu item.
pub fn item(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(label).size(text::BODY).color(p.text))
        .fill(p.transparent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(radius::MD))
        .truncate()
        .min_size(egui::vec2(ui.available_width(), size::BUTTON_H_SM));
    let resp = ui.add(btn).on_hover_text(label);
    // A menu row, like every [`action`] row, not a free-standing button.
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, label));
    theme::paint_focus_ring(ui, &resp, radius::MD);
    resp
}

/// One action row of a menu: a leading icon and a label, full width and
/// [`size::MENU_ITEM_H`] tall, with no frame. Hover and press fill the whole row; keyboard
/// focus draws the focus ring. A long label is cut with an ellipsis and shown whole on hover.
/// When disabled, both the label and the icon are dimmed.
pub fn action(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    row(ui, icon, label, None, || {
        egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, label)
    })
}

/// A selectable menu choice row (for example picking a camera area in "Move to area"). Shows a
/// check mark when active and exposes its checked state for screen readers.
pub fn choice_action(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let lead = if selected { Icon::Check } else { icon };
    row(ui, lead, label, None, || {
        egui::WidgetInfo::selected(egui::Role::MenuItemCheckBox, enabled, selected, label)
    })
}

/// A menu row that pins an action to the hover bar: an [`action`] row with a trailing pin,
/// filled while the action is pinned. Announced as a menu check box named `name` and checked
/// while pinned, so a screen reader hears the same name before and after the click.
pub fn pin_row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    pinned: bool,
    name: &str,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let pin = if pinned { Icon::PinFilled } else { Icon::Pin };
    row(ui, icon, label, Some((pin, pinned)), || {
        egui::WidgetInfo::selected(egui::Role::MenuItemCheckBox, enabled, pinned, name)
    })
}

/// Draws an [`action`] row with an optional trailing icon (`strong` paints it in the text
/// colour instead of the muted one).
fn row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    trailing: Option<(Icon, bool)>,
    info: impl Fn() -> egui::WidgetInfo,
) -> egui::Response {
    let p = theme::palette();
    let enabled = ui.is_enabled();
    let w = ui.available_width();
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(w, size::MENU_ITEM_H), egui::Sense::click());
    resp.widget_info(info);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled && (resp.hovered() || resp.has_focus()) {
            let fill = if resp.is_pointer_button_down_on() {
                p.bg_active
            } else {
                p.bg_hover
            };
            painter.rect_filled(rect, CornerRadius::same(radius::MD), fill);
        }
        let (fg, icon_fg) = if enabled {
            (p.text, p.text_muted)
        } else {
            (p.text_muted, p.text_faint)
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(
                rect.left() + size::MENU_ROW_INSET + size::MENU_ICON / 2.0,
                rect.center().y,
            ),
            egui::Vec2::splat(size::MENU_ICON),
        );
        icons::paint(painter, icon_rect, icon, icon_fg);
        let text_left = icon_rect.right() + space::SM;
        let mut text_right = rect.right() - size::MENU_ROW_INSET;
        if let Some((t, strong)) = trailing {
            let t_rect = egui::Rect::from_center_size(
                egui::pos2(text_right - size::MENU_ICON / 2.0, rect.center().y),
                egui::Vec2::splat(size::MENU_ICON),
            );
            let t_fg = if !enabled {
                p.text_faint
            } else if strong {
                p.text
            } else {
                p.text_muted
            };
            icons::paint(painter, t_rect, t, t_fg);
            text_right = t_rect.left() - space::SM;
        }
        let galley = egui::WidgetText::from(RichText::new(label).size(text::BODY).color(fg))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (text_right - text_left).max(0.0),
                egui::TextStyle::Body,
            );
        let pos = egui::pos2(text_left, rect.center().y - galley.size().y / 2.0);
        let cut = galley.elided;
        ui.painter().galley(pos, galley, fg);
        if cut {
            resp = resp.on_hover_text(label);
        }
    }
    theme::paint_focus_ring(ui, &resp, radius::MD);
    resp
}

/// The line between two groups of a menu: 8 px above and below (the item spacing on each
/// side of a 1 px line).
pub fn separator(ui: &mut egui::Ui) {
    ui.add(egui::Separator::default().spacing(1.0));
}

/// A [`separator`] drawn inside [`inset`]: it grows back out by `MENU_ROW_INSET` on each side,
/// so it is as wide as the separators between the menu's sections.
pub fn inset_separator(ui: &mut egui::Ui) {
    ui.add(
        egui::Separator::default()
            .spacing(1.0)
            .grow(size::MENU_ROW_INSET),
    );
}

/// A small muted section title.
pub fn heading(ui: &mut egui::Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .size(text::CAPTION)
            .color(theme::palette().text_muted)
            .strong(),
    );
}

/// A segmented control: one button per item, all the same width and filling the row. Returns
/// the item picked this frame (never the one that is already active).
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    items: &[(T, &str)],
    active: Option<T>,
    enabled: bool,
) -> Option<T> {
    let p = theme::palette();
    let mut picked = None;
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            let gap = 2.0;
            ui.spacing_mut().item_spacing.x = gap;
            let n = items.len().max(1) as f32;
            let cell = ((ui.available_width() - gap * (n - 1.0)) / n)
                .floor()
                .max(24.0);
            // Top-aligned: a centred row takes its height from the last frame, which moved
            // the cells down after the first frame and made the menu taller than measured,
            // so a scroll bar appeared and narrowed every row below.
            ui.horizontal_top(|ui| {
                for &(item, label) in items {
                    let selected = active == Some(item);
                    let (fill, fg) = if selected {
                        (p.accent_fill, p.on_accent)
                    } else {
                        (p.transparent, p.text_muted)
                    };
                    let btn = egui::Button::new(RichText::new(label).size(text::CAPTION).color(fg))
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(radius::MD))
                        .truncate();
                    let resp = ui.add_enabled(enabled, |ui: &mut egui::Ui| {
                        ui.add_sized(egui::vec2(cell, 24.0), btn)
                    });
                    theme::paint_focus_ring(ui, &resp, radius::MD);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::RadioButton,
                            enabled,
                            selected,
                            label,
                        )
                    });
                    if resp.clicked() && !selected {
                        picked = Some(item);
                    }
                }
            });
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_width_shrinks_only_in_a_narrow_window() {
        assert_eq!(width_for(1920.0), WIDTH);
        assert_eq!(width_for(0.0), WIDTH);
        assert!(width_for(240.0) < WIDTH);
        assert!(width_for(240.0) + FRAME_PAD + 2.0 * space::SM <= 240.0 + 0.01);
        assert!(width_for(100.0) >= MIN_WIDTH);
        assert_eq!(fit_width(LIST_WIDTH, 1920.0), LIST_WIDTH);
        assert!(fit_width(LIST_WIDTH, 200.0) < LIST_WIDTH);
    }

    /// Runs a pick list opened under a button at `at` in a `screen` window and returns the
    /// popup rect after each frame (None once closed).
    fn list_frames(
        screen: egui::Vec2,
        at: egui::Pos2,
        escape_on: Option<usize>,
    ) -> Vec<Option<egui::Rect>> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let id = egui::Id::unique("test.list");
        egui::Popup::open_id(&ctx, id);
        let long = "A very long camera name that would widen the popup far beyond the tile";
        let mut out = Vec::new();
        for frame in 0..6 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                ..egui::RawInput::default()
            };
            if escape_on == Some(frame) {
                input.events.push(egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            theme::run_headless(&ctx, input, |ui| {
                let strip = egui::Rect::from_min_size(at, egui::vec2(60.0, 24.0));
                let resp = ui.put(strip, egui::Button::new("slot"));
                let popup = egui::Popup::menu(&resp).id(id);
                let ctx2 = ui.ctx().clone();
                list(popup, &ctx2, "t", |ui| {
                    for label in ["Front", long, "Back"] {
                        let _ = item(ui, label);
                    }
                });
            });
            let open = egui::Popup::is_id_open(&ctx, id);
            out.push(ctx.memory(|m| m.area_rect(id)).filter(|_| open));
        }
        out
    }

    #[test]
    fn pick_list_has_a_fixed_width_and_stays_in_the_window() {
        for screen in [egui::vec2(640.0, 360.0), egui::vec2(260.0, 200.0)] {
            for at in [
                egui::pos2(4.0, 4.0),
                egui::pos2(screen.x - 70.0, 4.0),
                egui::pos2(screen.x - 70.0, screen.y - 30.0),
            ] {
                let frames = list_frames(screen, at, None);
                let win = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
                let last = frames.last().unwrap().expect("popup is open");
                for r in frames.iter().skip(1).flatten() {
                    assert!(
                        win.expand(0.5).contains_rect(*r),
                        "pick list leaves the window {r:?} (screen {screen:?}, at {at:?})"
                    );
                }
                assert!(
                    last.width() <= LIST_WIDTH + FRAME_PAD + 2.0,
                    "a long label widened the pick list: {last:?}"
                );
            }
        }
    }

    /// Height of the two reference lines [`painted_row`] adds: `text_muted` at x 10, then
    /// `text_faint` at x 30.
    const PROBE_Y: f32 = 300.0;

    /// The painted colours of the `text_muted` and `text_faint` reference lines.
    fn probes(shapes: &[egui::epaint::Shape]) -> Vec<egui::Color32> {
        let mut out: Vec<(f32, egui::Color32)> = flat(shapes)
            .into_iter()
            .filter_map(|s| match s {
                egui::epaint::Shape::LineSegment { points, stroke } if points[0].y == PROBE_Y => {
                    Some((points[0].x, stroke.color))
                }
                _ => None,
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, c)| c).collect()
    }

    /// Every shape painted when [`action`] shows `label` in a row
    /// `w` points wide at (10, 10), after a few frames with the pointer on the row (`hover`)
    /// or away from it. Tooltips show at once.
    fn painted_row(label: &str, w: f32, enabled: bool, hover: bool) -> Vec<egui::epaint::Shape> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
        let row =
            egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(w, size::MENU_ITEM_H));
        let at = if hover {
            row.center()
        } else {
            egui::pos2(500.0, 300.0)
        };
        let mut shapes = Vec::new();
        for frame in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 360.0),
                )),
                time: Some(frame as f64 * 0.1),
                events: vec![egui::Event::PointerMoved(at)],
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        let _ = action(ui, Icon::Camera, label);
                        // Reference colours, faded the same way as the row when disabled.
                        let p = theme::palette();
                        for (x, c) in [(10.0, p.text_muted), (30.0, p.text_faint)] {
                            let a = egui::pos2(x, PROBE_Y);
                            ui.painter()
                                .line_segment([a, a + egui::vec2(8.0, 0.0)], (1.0, c));
                        }
                    });
                });
            });
            out.textures_delta.clear();
            shapes = out.shapes.into_iter().map(|c| c.shape).collect();
        }
        shapes
    }

    /// `shapes` with every `Shape::Vec` opened up.
    fn flat(shapes: &[egui::epaint::Shape]) -> Vec<&egui::epaint::Shape> {
        let mut out = Vec::new();
        for s in shapes {
            match s {
                egui::epaint::Shape::Vec(v) => out.extend(flat(v)),
                s => out.push(s),
            }
        }
        out
    }

    /// The text of every galley in `shapes` that is shown whole (not cut with an ellipsis).
    fn texts(shapes: &[egui::epaint::Shape]) -> Vec<String> {
        let mut out = Vec::new();
        for s in flat(shapes) {
            if let egui::epaint::Shape::Text(t) = s
                && !t.galley.elided
            {
                out.push(t.galley.text().to_owned());
            }
        }
        out
    }

    #[test]
    fn a_cut_action_label_is_shown_whole_on_hover() {
        let long = "A very long action label that cannot fit in a narrow menu row";
        let shown = texts(&painted_row(long, 140.0, true, true));
        assert!(
            shown.iter().any(|t| t == long),
            "the whole label shows under the pointer: {shown:?}"
        );
        let away = texts(&painted_row(long, 140.0, true, false));
        assert!(
            !away.iter().any(|t| t == long),
            "the row itself cuts the label: {away:?}"
        );
        let short = texts(&painted_row("Device", 240.0, true, true));
        assert_eq!(
            short.iter().filter(|t| *t == "Device").count(),
            1,
            "a label that fits gets no tooltip: {short:?}"
        );
    }

    /// The colours of every non-text, non-rect shape in `shapes`: the icon strokes and fills.
    fn icon_colors(shapes: &[egui::epaint::Shape]) -> Vec<egui::Color32> {
        use egui::epaint::{ColorMode, Shape};
        let mut out = Vec::new();
        for s in flat(shapes) {
            match s {
                Shape::Path(p) => {
                    out.push(p.fill);
                    if let ColorMode::Solid(c) = p.stroke.color {
                        out.push(c);
                    }
                }
                Shape::LineSegment { points, stroke } if points[0].y != PROBE_Y => {
                    out.push(stroke.color)
                }
                Shape::Circle(c) => {
                    out.push(c.fill);
                    out.push(c.stroke.color);
                }
                Shape::Ellipse(e) => {
                    out.push(e.fill);
                    out.push(e.stroke.color);
                }
                _ => {}
            }
        }
        out.retain(|c| c.a() > 0);
        out
    }

    #[test]
    fn a_disabled_action_dims_its_icon_too() {
        for enabled in [true, false] {
            let shapes = painted_row("Device", 240.0, enabled, false);
            let [muted, faint] = probes(&shapes)[..] else {
                panic!("two reference lines")
            };
            let want = if enabled { muted } else { faint };
            let icon = icon_colors(&shapes);
            assert!(
                !icon.is_empty() && icon.iter().all(|&c| c == want),
                "enabled {enabled}: icon {icon:?}, want {want:?}"
            );
        }
    }

    #[test]
    fn escape_closes_a_pick_list() {
        let frames = list_frames(egui::vec2(640.0, 360.0), egui::pos2(100.0, 100.0), Some(3));
        assert!(frames[2].is_some(), "open before Escape");
        assert!(
            frames.last().unwrap().is_none(),
            "Escape closes the pick list"
        );
    }

    /// The popup rect and the row rects of a More-style menu opened under a button at
    /// (100, 100): two action rows, a separator, an action row and a plain item.
    fn menu_layout() -> (egui::Rect, Vec<egui::Rect>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let id = egui::Id::unique("test.menu.layout");
        egui::Popup::open_id(&ctx, id);
        let rows = std::cell::RefCell::new(Vec::new());
        for _ in 0..4 {
            rows.borrow_mut().clear();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let at =
                    egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(30.0, 30.0));
                let b = ui.put(at, egui::Button::new("m"));
                anchored(&b, id, |ui| {
                    let mut r = rows.borrow_mut();
                    r.push(action(ui, Icon::Camera, "One").rect);
                    r.push(action(ui, Icon::Camera, "Two").rect);
                    separator(ui);
                    r.push(action(ui, Icon::Camera, "Three").rect);
                    r.push(item(ui, "Four").rect);
                });
            });
        }
        let area = ctx.memory(|m| m.area_rect(id)).expect("menu is open");
        (area, rows.into_inner())
    }

    #[test]
    fn a_segmented_section_keeps_the_menu_at_its_measured_height() {
        // The popup keeps the height it measured on its first frame. A section that grows
        // after that frame overflows into a scroll bar, which narrows every row below it.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let id = egui::Id::unique("test.menu.segmented");
        egui::Popup::open_id(&ctx, id);
        let mut rows = Vec::new();
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let at =
                    egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(30.0, 30.0));
                let b = ui.put(at, egui::Button::new("m"));
                anchored(&b, id, |ui| {
                    heading(ui, "Detect");
                    let items = [(1, "Off"), (2, "Motion"), (3, "Objects")];
                    let _ = segmented(ui, &items, Some(1), true);
                    separator(ui);
                    rows.push(action(ui, Icon::Camera, "Row").rect);
                });
            });
        }
        assert!(
            rows.windows(2).all(|w| w[0] == w[1]),
            "the row moved: {rows:?}"
        );
        let area = ctx.memory(|m| m.area_rect(id)).expect("menu is open");
        let row = rows[rows.len() - 1];
        assert_eq!(
            row.width(),
            WIDTH,
            "no scroll bar narrows the row: {row:?} in {area:?}"
        );
        assert!(area.contains_rect(row), "{row:?} in {area:?}");
    }

    #[test]
    fn menu_rows_follow_the_spacing_spec() {
        let (area, rows) = menu_layout();
        // The menu padding plus the 1 px border on each side.
        let inset = size::MENU_PAD + 1.0;
        assert_eq!(
            FRAME_PAD,
            2.0 * inset,
            "FRAME_PAD is margin and border, both sides"
        );
        assert_eq!(area.width(), WIDTH + FRAME_PAD, "{area:?}");
        for r in &rows {
            assert_eq!(
                r.left() - area.left(),
                inset,
                "left padding {r:?} in {area:?}"
            );
            assert_eq!(
                area.right() - r.right(),
                inset,
                "full width {r:?} in {area:?}"
            );
        }
        for r in &rows[..3] {
            assert_eq!(r.height(), size::MENU_ITEM_H, "action row height {r:?}");
        }
        assert!(
            rows[3].height() >= size::BUTTON_H_SM,
            "plain item {:?}",
            rows[3]
        );
        for w in rows.windows(2) {
            assert!(w[0].bottom() <= w[1].top(), "rows overlap: {w:?}");
        }
        // The separator: a 1 px line with 8 px above and below.
        assert_eq!(
            rows[2].top() - rows[1].bottom(),
            2.0 * space::SM + 1.0,
            "separator gap {:?} -> {:?}",
            rows[1],
            rows[2]
        );
    }

    #[test]
    fn a_hovered_action_fills_the_whole_row_and_lines_up_icon_and_label() {
        let w = 240.0;
        let row =
            egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(w, size::MENU_ITEM_H));
        let p = theme::palette();
        let fills = |shapes: &[egui::epaint::Shape]| -> Vec<egui::Rect> {
            flat(shapes)
                .into_iter()
                .filter_map(|s| match s {
                    egui::epaint::Shape::Rect(r) if r.fill == p.bg_hover => Some(r.rect),
                    _ => None,
                })
                .collect()
        };
        let hovered = painted_row("Device", w, true, true);
        assert_eq!(fills(&hovered), vec![row], "hover fills the whole row");
        assert!(
            fills(&painted_row("Device", w, true, false)).is_empty(),
            "no fill at rest"
        );
        let (label, label_h) = flat(&hovered)
            .into_iter()
            .find_map(|s| match s {
                egui::epaint::Shape::Text(t) if t.galley.text() == "Device" => {
                    Some((t.pos, t.galley.size().y))
                }
                _ => None,
            })
            .expect("label painted");
        assert_eq!(
            label.x,
            row.left() + space::SM + size::MENU_ICON + space::SM,
            "label sits 8 px after a 16 px icon 8 px in"
        );
        assert!(
            (label.y + label_h / 2.0 - row.center().y).abs() <= 0.5,
            "label centred on the row: {label:?} h {label_h}"
        );
    }
}
