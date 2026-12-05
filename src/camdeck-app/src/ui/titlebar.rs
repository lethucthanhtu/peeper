//! Custom frameless window title bar, Windows-sized caption buttons, and edge/corner resizing.
//!
//! By default CamDeck runs frameless (`ViewportBuilder::with_decorations(false)`) and merges the
//! window controls + drag handle into the existing top toolbar to save vertical space. Users who
//! prefer native chrome can toggle "Use system title bar" in Settings (`config.toml` `[ui]
//! system_title_bar = true`), which restores native decorations live and persists across restarts.
//!
//! ## Snap behaviour and egui/winit limits on Windows
//! - Dragging the title bar calls [`egui::ViewportCommand::StartDrag`], which delegates to Win32
//!   caption dragging so dragging to screen edges/corners triggers Windows Aero Snap.
//! - Keyboard snapping (`Win+Left`, `Win+Right`, `Win+Up`, `Win+Down`) works normally because the
//!   window stays resizable.
//! - Double-clicking the title bar toggles maximize/restore.
//! - Hovering the Maximize button shows Windows 11's *Snap Layouts* flyout. Windows only shows it
//!   over an `HTMAXBUTTON` hit-test result, so [`crate::snap_layouts`] subclasses the window and
//!   answers `WM_NCHITTEST` for the button's rect, which this module publishes every frame. Over a
//!   non-client result egui gets no mouse events, so that module also reports the hover and
//!   pressed state (drawn here) and handles the click itself. With the system title bar Windows
//!   draws the buttons and the rect is withdrawn.
//! - **Limit:** Some Windows builds omit the native DWM drop shadow on undecorated windows, so
//!   CamDeck paints a 1 px themed outer border while unmaximized.

use eframe::egui::{self, Color32, Pos2, Rect, ResizeDirection, Sense, Stroke};

use super::icons::{self, Icon};
use super::theme::{self, Palette};
use crate::i18n::{self, Key};
use crate::snap_layouts::{self, NonClientState, PxRect};

/// Standard Windows 10/11 caption button width (46 px).
pub const CAPTION_BTN_W: f32 = 46.0;
/// Outer edge thickness that triggers window resizing when frameless and unmaximized.
pub const RESIZE_BORDER: f32 = 6.0;
/// Corner hit zone size so diagonal resizing is easy to grab.
pub const RESIZE_CORNER: f32 = 12.0;

/// Syncs native window decorations when the user toggles `system_title_bar` live in Settings.
///
/// The initial value is applied at window creation via `ViewportBuilder::with_decorations`;
/// this helper only sends `ViewportCommand::Decorations` when the preference changes.
pub fn sync_decorations(ctx: &egui::Context, system_title_bar: bool, last: &mut Option<bool>) {
    if *last == Some(system_title_bar) {
        return;
    }
    if last.is_some() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(system_title_bar));
    }
    *last = Some(system_title_bar);
}

/// Computes which resize edge or corner `pos` hits inside `window_rect`, if any.
pub fn resize_direction(
    window_rect: Rect,
    pos: Pos2,
    border: f32,
    corner: f32,
) -> Option<ResizeDirection> {
    if !window_rect.contains(pos) || border <= 0.0 {
        return None;
    }
    let d_left = pos.x - window_rect.left();
    let d_right = window_rect.right() - pos.x;
    let d_top = pos.y - window_rect.top();
    let d_bottom = window_rect.bottom() - pos.y;

    let on_left = d_left < border;
    let on_right = d_right < border;
    let on_top = d_top < border;
    let on_bottom = d_bottom < border;
    if !(on_left || on_right || on_top || on_bottom) {
        return None;
    }

    let c = corner.max(border);
    let near_left = d_left < c;
    let near_right = d_right < c;
    let near_top = d_top < c;
    let near_bottom = d_bottom < c;

    if (on_top && near_left) || (on_left && near_top) {
        Some(ResizeDirection::NorthWest)
    } else if (on_top && near_right) || (on_right && near_top) {
        Some(ResizeDirection::NorthEast)
    } else if (on_bottom && near_left) || (on_left && near_bottom) {
        Some(ResizeDirection::SouthWest)
    } else if (on_bottom && near_right) || (on_right && near_bottom) {
        Some(ResizeDirection::SouthEast)
    } else if on_top {
        Some(ResizeDirection::North)
    } else if on_bottom {
        Some(ResizeDirection::South)
    } else if on_left {
        Some(ResizeDirection::West)
    } else {
        Some(ResizeDirection::East)
    }
}

/// Mouse cursor icon for a window resize direction.
pub fn resize_cursor(dir: ResizeDirection) -> egui::CursorIcon {
    match dir {
        ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

/// Handles edge/corner resizing and paints a 1 px outer border while frameless and unmaximized.
pub fn handle_frameless_chrome(ctx: &egui::Context, system_title_bar: bool) {
    if system_title_bar {
        return;
    }
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if maximized {
        return;
    }
    let rect = ctx.content_rect();
    let p = theme::palette();

    // Subtle outer border so the frameless window separates cleanly from adjacent windows.
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("camdeck.frameless.border"),
    ))
    .rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, p.border_strong),
        egui::StrokeKind::Inside,
    );

    if egui::Popup::is_any_open(ctx) {
        return;
    }
    let hover = ctx.input(|i| i.pointer.hover_pos());
    if let Some(dir) =
        hover.and_then(|pos| resize_direction(rect, pos, RESIZE_BORDER, RESIZE_CORNER))
    {
        ctx.set_cursor_icon(resize_cursor(dir));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

/// Turns `rect` into a window drag/double-click-to-maximize region when frameless.
pub fn drag_region(ui: &mut egui::Ui, rect: Rect, id: egui::Id) {
    if !rect.is_positive() {
        return;
    }
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if resp.double_clicked() {
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// Background and icon foreground colours for a caption button in `p`.
pub fn caption_button_colors(
    p: &Palette,
    close: bool,
    hovered: bool,
    pressed: bool,
) -> (Color32, Color32) {
    if close {
        if pressed {
            (p.danger_fill_hover, p.on_danger)
        } else if hovered {
            (p.danger_fill, p.on_danger)
        } else {
            (p.transparent, p.text_muted)
        }
    } else if pressed {
        (p.bg_active, p.text)
    } else if hovered {
        (p.bg_hover, p.text)
    } else {
        (p.transparent, p.text_muted)
    }
}

/// The width of the three caption buttons together.
pub const CAPTION_CLUSTER_W: f32 = 3.0 * CAPTION_BTN_W;

/// Draws Windows-sized Minimize, Maximize/Restore and Close buttons in a left-to-right layout,
/// so the Tab order is the visual order. The caller places the row at the right edge.
pub fn caption_buttons_ltr(ui: &mut egui::Ui, height: f32) {
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if caption_button(
            ui,
            Icon::WindowMinimize,
            i18n::t(Key::WindowMinimize),
            height,
            false,
            NonClientState::default(),
        )
        .clicked()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let (max_icon, max_tip) = if maximized {
            (Icon::WindowRestore, i18n::t(Key::WindowRestore))
        } else {
            (Icon::WindowMaximize, i18n::t(Key::WindowMaximize))
        };
        let max = caption_button(
            ui,
            max_icon,
            max_tip,
            height,
            false,
            snap_layouts::non_client_state(),
        );
        if max.clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        let ppp = ctx.pixels_per_point();
        snap_layouts::publish(
            PxRect::from_points(max.rect, ppp),
            snap_layouts::top_inset(RESIZE_BORDER, ppp, maximized),
        );
        if caption_button(
            ui,
            Icon::Close,
            i18n::t(Key::WindowClose),
            height,
            true,
            NonClientState::default(),
        )
        .clicked()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });
}

/// Whether a caption button looks hovered and pressed: from egui's own pointer events, or from
/// the non-client messages `native` that stand in for them over the Maximize button.
fn caption_look(
    hovered: bool,
    focused: bool,
    pressed: bool,
    native: NonClientState,
) -> (bool, bool) {
    (
        hovered || focused || native.hovered,
        pressed || native.pressed,
    )
}

fn caption_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    height: f32,
    close: bool,
    native: NonClientState,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(CAPTION_BTN_W, height), Sense::click());
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if ui.is_rect_visible(rect) {
        let p = theme::palette();
        let (hovered, pressed) = caption_look(
            resp.hovered(),
            resp.has_focus(),
            resp.is_pointer_button_down_on(),
            native,
        );
        let (bg, fg) = caption_button_colors(p, close, hovered, pressed);
        ui.painter().rect_filled(rect, 0.0, bg);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0));
        icons::paint(ui.painter(), icon_rect, icon, fg);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_direction_covers_all_eight_edges_and_corners() {
        let win = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 600.0));
        let dir = |x, y| resize_direction(win, Pos2::new(x, y), RESIZE_BORDER, RESIZE_CORNER);

        assert_eq!(dir(2.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(10.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(798.0, 2.0), Some(ResizeDirection::NorthEast));
        assert_eq!(dir(2.0, 598.0), Some(ResizeDirection::SouthWest));
        assert_eq!(dir(798.0, 598.0), Some(ResizeDirection::SouthEast));

        assert_eq!(dir(400.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(dir(400.0, 598.0), Some(ResizeDirection::South));
        assert_eq!(dir(2.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(dir(798.0, 300.0), Some(ResizeDirection::East));

        // Interior and outside return None.
        assert_eq!(dir(400.0, 300.0), None);
        assert_eq!(dir(20.0, 20.0), None);
        assert_eq!(dir(-1.0, 300.0), None);
    }

    #[test]
    fn caption_button_colors_work_in_both_themes() {
        for p in [&theme::DARK, &theme::LIGHT] {
            let (close_bg, close_fg) = caption_button_colors(p, true, true, false);
            assert_eq!(close_bg, p.danger_fill);
            assert_eq!(close_fg, p.on_danger);
            assert!(theme::contrast(close_fg, close_bg) >= 4.5);

            let (min_bg, min_fg) = caption_button_colors(p, false, true, false);
            assert_eq!(min_bg, p.bg_hover);
            assert_eq!(min_fg, p.text);
            assert!(theme::contrast(min_fg, min_bg) >= 7.0);
        }
    }

    #[test]
    fn the_native_maximize_state_stands_in_for_pointer_events() {
        let none = NonClientState::default();
        assert_eq!(caption_look(false, false, false, none), (false, false));
        assert_eq!(caption_look(true, false, false, none), (true, false));
        assert_eq!(caption_look(false, true, false, none), (true, false));
        let over = NonClientState {
            hovered: true,
            pressed: false,
        };
        assert_eq!(caption_look(false, false, false, over), (true, false));
        let down = NonClientState {
            hovered: true,
            pressed: true,
        };
        assert_eq!(caption_look(false, false, false, down), (true, true));
    }

    /// Runs one frame that draws the caption buttons in a 138 x 44 bar at the window's top right.
    fn draw_caption(ctx: &egui::Context, maximized: bool) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 600.0))),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .maximized = Some(maximized);
        theme::run_headless(ctx, input, |ui| {
            let bar = Rect::from_min_size(
                Pos2::new(1000.0 - CAPTION_CLUSTER_W, 0.0),
                egui::vec2(CAPTION_CLUSTER_W, 44.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(bar)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| caption_buttons_ltr(ui, 44.0),
            );
        });
    }

    #[test]
    fn drawing_the_caption_buttons_publishes_the_maximize_rect() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        snap_layouts::withdraw();
        draw_caption(&ctx, false);
        // Minimize, then Maximize, then Close: the middle third of the cluster.
        let left = (1000.0 - CAPTION_CLUSTER_W + CAPTION_BTN_W) as i32;
        let r = snap_layouts::published();
        assert_eq!(
            (r.left, r.right),
            (left, left + CAPTION_BTN_W as i32),
            "{r:?}"
        );
        assert_eq!((r.top, r.bottom), (0, 44));
        assert!(snap_layouts::hits_max_button(
            (left + 20, 20),
            r,
            snap_layouts::top_inset(RESIZE_BORDER, 1.0, false)
        ));
        assert!(
            !snap_layouts::hits_max_button((left - 5, 20), r, 0),
            "the Minimize button is not Maximize"
        );
    }

    #[test]
    fn sync_decorations_only_emits_command_on_change() {
        let ctx = egui::Context::default();
        let mut last = None;
        sync_decorations(&ctx, false, &mut last);
        assert_eq!(last, Some(false));
        // Same value again: no change.
        sync_decorations(&ctx, false, &mut last);
        assert_eq!(last, Some(false));
        // Flipping live updates `last`.
        sync_decorations(&ctx, true, &mut last);
        assert_eq!(last, Some(true));
    }
}
