//! Design tokens of the dark and light themes and the calls that apply them.
//!
//! Every colour, spacing step, radius and text size of the UI comes from here, so the
//! screens never pick their own. See `docs/design/ui-redesign.md` and ADR-0014.

use std::sync::atomic::{AtomicU8, Ordering};

use camdeck_config::model::ThemePref;
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Shadow, Stroke,
};

/// Active visual theme mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ThemeMode {
    Dark = 0,
    Light = 1,
}

impl ThemeMode {
    fn from_u8(v: u8) -> ThemeMode {
        match v {
            1 => ThemeMode::Light,
            _ => ThemeMode::Dark,
        }
    }
}

/// Complete colour token set for one theme mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Window background behind the grid.
    pub bg_app: Color32,
    /// Toolbar, sidebar, empty grid slots, playback chrome.
    pub bg_panel: Color32,
    /// Dialogs, popups, cards.
    pub bg_raised: Color32,
    /// Grouped settings cards and inset sections inside popups.
    pub bg_card: Color32,
    /// Inputs and wells inside raised surfaces.
    pub bg_input: Color32,
    /// A video tile with no picture (dark in both modes).
    pub bg_tile: Color32,
    /// Hovered row / secondary button fill.
    pub bg_hover: Color32,
    /// Pressed / selected row.
    pub bg_active: Color32,

    pub border: Color32,
    pub border_strong: Color32,

    /// Primary text (AAA >= 7:1 on app/panel/raised/input/hover).
    pub text: Color32,
    /// Secondary text (AA >= 4.5:1 on surfaces).
    pub text_muted: Color32,
    /// Hints and placeholders (AA >= 4.5:1 on app/panel/raised/input).
    pub text_faint: Color32,

    /// Accent for strokes, focus rings, selected tile, links.
    pub accent: Color32,
    /// Accent fill behind `on_accent` text (primary buttons): >= 4.5:1.
    pub accent_fill: Color32,
    pub accent_fill_hover: Color32,
    pub on_accent: Color32,

    pub online: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub error: Color32,
    pub recording: Color32,
    /// Danger fill behind `on_accent` text (destructive buttons): >= 4.5:1.
    pub danger_fill: Color32,
    pub danger_fill_hover: Color32,
    pub offline: Color32,

    /// Tinted banner/toast backgrounds carrying `text` at >= 4.5:1.
    pub info_bg: Color32,
    pub warning_bg: Color32,
    pub danger_bg: Color32,
    pub recording_bg: Color32,

    pub transparent: Color32,
    pub white: Color32,
    pub image_tint: Color32,

    /// Scrims and overlays drawn on dark video tiles.
    pub scrim: Color32,
    pub scrim_soft: Color32,
    /// Translucent main-window backdrop while a modal popup is open.
    pub scrim_modal: Color32,
    /// Toggle switch off-state track and circular thumb.
    pub toggle_off: Color32,
    pub toggle_knob: Color32,
    pub pad_stroke: Color32,
    pub pad_dot: Color32,
    pub badge_lan_bg: Color32,
    pub badge_cloud_bg: Color32,
    /// Cloud recordings on the playback timeline.
    pub cloud_segment: Color32,
    /// Detection boxes drawn over video; always bright because video is dark or busy.
    pub detect_person: Color32,
    pub detect_vehicle: Color32,
    pub detect_animal: Color32,
    pub detect_motion: Color32,

    pub window_shadow: Color32,
    pub popup_shadow: Color32,
}

/// Dark palette: graphite neutrals with one blue accent.
pub const DARK: Palette = Palette {
    bg_app: Color32::from_rgb(14, 16, 19),
    bg_panel: Color32::from_rgb(21, 24, 28),
    bg_raised: Color32::from_rgb(28, 32, 38),
    bg_card: Color32::from_rgb(34, 39, 47),
    bg_input: Color32::from_rgb(12, 14, 17),
    bg_tile: Color32::from_rgb(9, 10, 12),
    bg_hover: Color32::from_rgb(38, 43, 51),
    bg_active: Color32::from_rgb(46, 53, 63),

    border: Color32::from_rgb(42, 47, 54),
    border_strong: Color32::from_rgb(64, 72, 83),

    text: Color32::from_rgb(230, 232, 235),
    text_muted: Color32::from_rgb(163, 170, 179),
    text_faint: Color32::from_rgb(138, 146, 156),

    accent: Color32::from_rgb(91, 155, 255),
    accent_fill: Color32::from_rgb(40, 104, 214),
    accent_fill_hover: Color32::from_rgb(33, 92, 196),
    on_accent: Color32::WHITE,

    online: Color32::from_rgb(61, 214, 140),
    success: Color32::from_rgb(61, 214, 140),
    warning: Color32::from_rgb(245, 181, 68),
    danger: Color32::from_rgb(240, 106, 106),
    error: Color32::from_rgb(240, 106, 106),
    recording: Color32::from_rgb(240, 106, 106),
    danger_fill: Color32::from_rgb(184, 42, 46),
    danger_fill_hover: Color32::from_rgb(160, 34, 38),
    offline: Color32::from_rgb(107, 114, 128),

    info_bg: Color32::from_rgb(22, 44, 78),
    warning_bg: Color32::from_rgb(66, 48, 12),
    danger_bg: Color32::from_rgb(74, 24, 26),
    recording_bg: Color32::from_rgb(74, 24, 26),

    transparent: Color32::TRANSPARENT,
    white: Color32::WHITE,
    image_tint: Color32::WHITE,

    scrim: Color32::from_black_alpha(176),
    scrim_soft: Color32::from_black_alpha(140),
    scrim_modal: Color32::from_black_alpha(112),
    toggle_off: Color32::from_rgb(58, 66, 78),
    toggle_knob: Color32::WHITE,
    pad_stroke: Color32::from_rgba_premultiplied(40, 40, 40, 40),
    pad_dot: Color32::from_rgba_premultiplied(70, 70, 70, 70),
    badge_lan_bg: Color32::from_rgba_premultiplied(28, 28, 28, 28),
    badge_cloud_bg: Color32::from_rgba_premultiplied(21, 36, 60, 60),
    cloud_segment: Color32::from_rgb(45, 170, 160),
    detect_person: Color32::from_rgb(255, 184, 28),
    detect_vehicle: Color32::from_rgb(40, 200, 255),
    detect_animal: Color32::from_rgb(110, 230, 90),
    detect_motion: Color32::from_rgb(255, 90, 210),

    window_shadow: Color32::from_black_alpha(150),
    popup_shadow: Color32::from_black_alpha(130),
};

/// Light palette: cool paper neutrals with matching blue accent; video tiles stay dark.
pub const LIGHT: Palette = Palette {
    bg_app: Color32::from_rgb(238, 241, 245),
    bg_panel: Color32::from_rgb(244, 246, 249),
    bg_raised: Color32::from_rgb(255, 255, 255),
    bg_card: Color32::from_rgb(247, 248, 250),
    bg_input: Color32::from_rgb(243, 245, 248),
    // Video tiles keep a dark surround in both modes.
    bg_tile: Color32::from_rgb(9, 10, 12),
    bg_hover: Color32::from_rgb(226, 231, 238),
    bg_active: Color32::from_rgb(212, 220, 231),

    border: Color32::from_rgb(214, 220, 228),
    border_strong: Color32::from_rgb(176, 185, 198),

    text: Color32::from_rgb(20, 24, 31),
    text_muted: Color32::from_rgb(66, 74, 87),
    text_faint: Color32::from_rgb(89, 98, 112),

    accent: Color32::from_rgb(26, 95, 204),
    accent_fill: Color32::from_rgb(32, 96, 206),
    accent_fill_hover: Color32::from_rgb(24, 80, 180),
    on_accent: Color32::WHITE,

    online: Color32::from_rgb(13, 110, 65),
    success: Color32::from_rgb(13, 110, 65),
    warning: Color32::from_rgb(146, 86, 6),
    danger: Color32::from_rgb(186, 36, 40),
    error: Color32::from_rgb(186, 36, 40),
    recording: Color32::from_rgb(186, 36, 40),
    danger_fill: Color32::from_rgb(184, 38, 42),
    danger_fill_hover: Color32::from_rgb(156, 30, 34),
    offline: Color32::from_rgb(100, 108, 120),

    info_bg: Color32::from_rgb(226, 238, 255),
    warning_bg: Color32::from_rgb(254, 243, 214),
    danger_bg: Color32::from_rgb(253, 232, 233),
    recording_bg: Color32::from_rgb(253, 232, 233),

    transparent: Color32::TRANSPARENT,
    white: Color32::WHITE,
    image_tint: Color32::WHITE,

    scrim: Color32::from_black_alpha(176),
    scrim_soft: Color32::from_black_alpha(140),
    scrim_modal: Color32::from_rgba_premultiplied(4, 6, 10, 62),
    toggle_off: Color32::from_rgb(197, 205, 216),
    toggle_knob: Color32::WHITE,
    pad_stroke: Color32::from_rgba_premultiplied(40, 40, 40, 40),
    pad_dot: Color32::from_rgba_premultiplied(70, 70, 70, 70),
    badge_lan_bg: Color32::from_rgba_premultiplied(28, 28, 28, 28),
    badge_cloud_bg: Color32::from_rgba_premultiplied(21, 36, 60, 60),
    cloud_segment: Color32::from_rgb(14, 124, 116),
    detect_person: Color32::from_rgb(255, 184, 28),
    detect_vehicle: Color32::from_rgb(40, 200, 255),
    detect_animal: Color32::from_rgb(110, 230, 90),
    detect_motion: Color32::from_rgb(255, 90, 210),

    window_shadow: Color32::from_black_alpha(44),
    popup_shadow: Color32::from_black_alpha(32),
};

static ACTIVE_MODE: AtomicU8 = AtomicU8::new(ThemeMode::Dark as u8);

pub fn current_mode() -> ThemeMode {
    ThemeMode::from_u8(ACTIVE_MODE.load(Ordering::Relaxed))
}

pub fn set_mode(mode: ThemeMode) {
    ACTIVE_MODE.store(mode as u8, Ordering::Relaxed);
}

pub fn palette_for(mode: ThemeMode) -> &'static Palette {
    match mode {
        ThemeMode::Dark => &DARK,
        ThemeMode::Light => &LIGHT,
    }
}

/// The active palette for chrome, dialogs, sidebar, toolbar and empty slots.
pub fn palette() -> &'static Palette {
    palette_for(current_mode())
}

/// Resolves a theme preference against egui's live system theme and Windows `AppsUseLightTheme`.
pub fn resolve_theme(
    pref: ThemePref,
    egui_system: Option<egui::Theme>,
    os_light: Option<bool>,
) -> ThemeMode {
    match pref {
        ThemePref::Dark => ThemeMode::Dark,
        ThemePref::Light => ThemeMode::Light,
        ThemePref::System => match egui_system {
            Some(egui::Theme::Light) => ThemeMode::Light,
            Some(egui::Theme::Dark) => ThemeMode::Dark,
            None => match os_light {
                Some(true) => ThemeMode::Light,
                _ => ThemeMode::Dark,
            },
        },
    }
}

/// Legacy dark colour constants kept for dark-tile surfaces and compatibility.
pub mod color {
    use super::{Color32, DARK};

    pub const BG_APP: Color32 = DARK.bg_app;
    pub const BG_PANEL: Color32 = DARK.bg_panel;
    pub const BG_RAISED: Color32 = DARK.bg_raised;
    pub const BG_INPUT: Color32 = DARK.bg_input;
    pub const BG_TILE: Color32 = DARK.bg_tile;
    pub const BG_HOVER: Color32 = DARK.bg_hover;
    pub const BG_ACTIVE: Color32 = DARK.bg_active;

    pub const BORDER: Color32 = DARK.border;
    pub const BORDER_STRONG: Color32 = DARK.border_strong;

    pub const TEXT: Color32 = DARK.text;
    pub const TEXT_MUTED: Color32 = DARK.text_muted;
    pub const TEXT_FAINT: Color32 = DARK.text_faint;

    pub const ACCENT: Color32 = DARK.accent;
    pub const ACCENT_FILL: Color32 = DARK.accent_fill;
    pub const ACCENT_FILL_HOVER: Color32 = DARK.accent_fill_hover;
    pub const ON_ACCENT: Color32 = DARK.on_accent;

    pub const ONLINE: Color32 = DARK.online;
    pub const SUCCESS: Color32 = DARK.success;
    pub const WARNING: Color32 = DARK.warning;
    pub const DANGER: Color32 = DARK.danger;
    pub const ERROR: Color32 = DARK.error;
    pub const RECORDING: Color32 = DARK.recording;
    pub const DANGER_FILL: Color32 = DARK.danger_fill;
    pub const DANGER_FILL_HOVER: Color32 = DARK.danger_fill_hover;
    pub const OFFLINE: Color32 = DARK.offline;

    pub const INFO_BG: Color32 = DARK.info_bg;
    pub const WARNING_BG: Color32 = DARK.warning_bg;
    pub const DANGER_BG: Color32 = DARK.danger_bg;
    pub const RECORDING_BG: Color32 = DARK.recording_bg;

    pub const TRANSPARENT: Color32 = DARK.transparent;
    pub const WHITE: Color32 = DARK.white;
    pub const IMAGE_TINT: Color32 = DARK.image_tint;

    pub const SCRIM: Color32 = DARK.scrim;
    pub const SCRIM_SOFT: Color32 = DARK.scrim_soft;
    pub const PAD_STROKE: Color32 = DARK.pad_stroke;
    pub const PAD_DOT: Color32 = DARK.pad_dot;
    pub const BADGE_LAN_BG: Color32 = DARK.badge_lan_bg;
    pub const BADGE_CLOUD_BG: Color32 = DARK.badge_cloud_bg;
}

/// Spacing steps, in points. Nothing in the UI uses another gap.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Corner radii, in points.
pub mod radius {
    pub const SM: u8 = 4;
    pub const MD: u8 = 6;
    /// Buttons, inputs, combos, sidebar nav pills.
    pub const CONTROL: u8 = 8;
    /// Grouped settings cards and toast banners.
    pub const CARD: u8 = 10;
    pub const LG: u8 = 10;
    /// Elevated modal windows and floating panels.
    pub const MODAL: u8 = 12;
    /// Full pill (toggle tracks, circular icon buttons).
    pub const PILL: u8 = 255;
}

/// Type scale, in points (Segoe UI).
pub mod text {
    pub const CAPTION: f32 = 11.5;
    pub const BODY_SM: f32 = 12.5;
    pub const BODY: f32 = 13.5;
    pub const TITLE: f32 = 15.0;
    pub const HEADING: f32 = 18.0;
    pub const DISPLAY: f32 = 22.0;
}

pub mod size {
    pub const TOOLBAR_H: f32 = 44.0;
    pub const SIDEBAR_W: f32 = 232.0;
    /// Square icon button; meets the 24 px minimum target with room to spare.
    pub const ICON_BUTTON: f32 = 30.0;
    pub const DIALOG_BUTTON_H: f32 = 32.0;
    pub const DIALOG_BUTTON_MIN_W: f32 = 76.0;
    pub const POPUP_HEADER_H: f32 = 44.0;
    pub const SETTINGS_NAV_W: f32 = 184.0;
    pub const TOGGLE_W: f32 = 36.0;
    pub const TOGGLE_H: f32 = 20.0;
    pub const TILE_BAR_H: f32 = 30.0;
    pub const TILE_GAP: f32 = 4.0;
    /// Minimum width of a popup menu (tile assignment, tile overflow).
    pub const MENU_MIN_W: f32 = 180.0;
}

/// Visual role of a button across dialogs and panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// Border width [`button`] draws for `kind` in every state.
fn button_stroke_width(kind: ButtonKind) -> f32 {
    match kind {
        ButtonKind::Secondary => 1.0,
        ButtonKind::Primary | ButtonKind::Ghost | ButtonKind::Danger => 0.0,
    }
}

/// Adds a [`button`] of `kind` so its size is the same idle, hovered, pressed, focused or
/// disabled. egui trims the inner margin by the state's border width so a thicker hover
/// border does not shift layout; [`button`] draws a fixed border instead, so every state's
/// border width is pinned to that fixed width while the button is laid out.
pub fn add_kind(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    btn: egui::Button<'_>,
    enabled: bool,
) -> egui::Response {
    let p = palette();
    ui.scope(|ui| {
        let width = button_stroke_width(kind);
        let w = &mut ui.visuals_mut().widgets;
        for v in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            v.bg_stroke.width = width;
            v.expansion = 0.0;
        }
        if kind == ButtonKind::Ghost {
            w.inactive.weak_bg_fill = p.transparent;
            w.hovered.weak_bg_fill = p.bg_hover;
            w.active.weak_bg_fill = p.bg_active;
        }
        ui.add_enabled(enabled, btn)
    })
    .inner
}

/// Builds a themed button with consistent height, radius and WCAG AA contrast.
/// Add it with [`add_kind`] (or [`add_button`]) so hovering does not resize it.
pub fn button(kind: ButtonKind, label: &str) -> egui::Button<'_> {
    button_with_palette(palette(), kind, label)
}

/// Builds a themed button using an explicit palette (e.g. `&theme::DARK` over video tiles).
pub fn button_with_palette<'a>(p: &Palette, kind: ButtonKind, label: &'a str) -> egui::Button<'a> {
    match kind {
        ButtonKind::Primary => egui::Button::new(RichText::new(label).color(p.on_accent).strong())
            .fill(p.accent_fill)
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Secondary => egui::Button::new(RichText::new(label).color(p.text))
            .fill(p.bg_hover)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Ghost => egui::Button::new(RichText::new(label).color(p.text_muted))
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Danger => egui::Button::new(RichText::new(label).color(p.on_accent).strong())
            .fill(p.danger_fill)
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
    }
}

/// Paints a 2 px accent focus ring around `resp` when it holds keyboard focus.
pub fn paint_focus_ring(ui: &egui::Ui, resp: &egui::Response, r: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            resp.rect,
            CornerRadius::same(r),
            Stroke::new(2.0, palette().accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// Adds a themed button (`Primary`, `Secondary`, `Ghost` or `Danger`) with a visible focus ring.
pub fn add_button(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let resp = add_kind(ui, kind, button(kind, label), enabled);
    paint_focus_ring(ui, &resp, radius::CONTROL);
    resp
}

/// Smooth pill toggle switch styled after Beeper Desktop.
///
/// Animates for 120 ms on state change and requests no repaints while idle.
pub fn toggle_switch(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    let desired = egui::vec2(size::TOGGLE_W, size::TOGGLE_H);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *checked, label)
    });
    if ui.is_rect_visible(rect) {
        let p = palette();
        let how_on = ui.ctx().animate_bool_with_time(resp.id, *checked, 0.12);
        let track_color = if !ui.is_enabled() {
            p.bg_hover
        } else if how_on >= 0.5 {
            p.accent_fill
        } else if resp.hovered() {
            p.border_strong
        } else {
            p.toggle_off
        };
        let track_r = rect.height() * 0.5;
        ui.painter().rect_filled(rect, track_r, track_color);
        let knob_r = (rect.height() - 6.0) * 0.5;
        let min_x = rect.left() + 3.0 + knob_r;
        let max_x = rect.right() - 3.0 - knob_r;
        let knob_x = egui::lerp(min_x..=max_x, how_on);
        let knob_color = if ui.is_enabled() {
            p.toggle_knob
        } else {
            p.text_faint
        };
        ui.painter()
            .circle_filled(egui::pos2(knob_x, rect.center().y), knob_r, knob_color);
        paint_focus_ring(ui, &resp, radius::PILL);
    }
    resp
}

/// Muted group caption rendered above a [`settings_group`] card.
pub fn section_heading(ui: &mut egui::Ui, title: &str) {
    let p = palette();
    ui.label(
        RichText::new(title)
            .font(font(text::CAPTION))
            .color(p.text_faint)
            .strong(),
    );
    ui.add_space(space::XS);
}

/// Rounded card surface grouping related rows inside settings and dialogs.
pub fn settings_group<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette();
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::CARD)
        .inner_margin(Margin::symmetric(14, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// 1 px hairline divider between sibling rows inside a [`settings_group`].
pub fn settings_divider(ui: &mut egui::Ui) {
    let p = palette();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.border));
}

/// One row inside a [`settings_group`]: label (+ optional subtitle) on the left, control on the right.
pub fn settings_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let p = palette();
    ui.add_space(space::XS);
    let out = ui
        .horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(label).font(font(text::BODY)).color(p.text));
                if let Some(sub) = subtitle {
                    ui.label(
                        RichText::new(sub)
                            .font(font(text::CAPTION))
                            .color(p.text_muted),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
                .inner
        })
        .inner;
    ui.add_space(space::XS);
    out
}

/// One grouped settings row with a pill [`toggle_switch`] on the right.
pub fn toggle_row(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    checked: &mut bool,
) -> egui::Response {
    settings_row(ui, label, subtitle, |ui| toggle_switch(ui, checked, label))
}

/// One pill navigation item in the left rail of the Settings dialog.
pub fn nav_item(
    ui: &mut egui::Ui,
    icon: Option<super::icons::Icon>,
    label: &str,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let p = palette();
        let r = CornerRadius::same(radius::CONTROL);
        if selected {
            ui.painter().rect_filled(rect, r, p.bg_active);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, r, p.bg_hover);
        }
        paint_focus_ring(ui, &resp, radius::CONTROL);

        let text_x = if let Some(ic) = icon {
            let icon_fg = if selected {
                p.accent
            } else if resp.hovered() {
                p.text
            } else {
                p.text_muted
            };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 18.0, rect.center().y),
                egui::vec2(15.0, 15.0),
            );
            super::icons::paint(ui.painter(), icon_rect, ic, icon_fg);
            rect.left() + 34.0
        } else {
            rect.left() + 12.0
        };
        let label_fg = if selected || resp.hovered() {
            p.text
        } else {
            p.text_muted
        };
        ui.painter().text(
            egui::pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font(text::BODY),
            label_fg,
        );
    }
    resp
}

/// Circular/rounded ghost close icon button used in popup headers.
pub fn close_icon_button(ui: &mut egui::Ui, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if ui.is_rect_visible(rect) {
        let p = palette();
        let r = CornerRadius::same(radius::PILL);
        if resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, r, p.bg_active);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, r, p.bg_hover);
        }
        paint_focus_ring(ui, &resp, radius::PILL);
        let fg = if resp.hovered() || resp.has_focus() {
            p.text
        } else {
            p.text_muted
        };
        let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0));
        super::icons::paint(ui.painter(), icon_rect, super::icons::Icon::Close, fg);
    }
    resp
}

/// Descriptor for one button in a dialog action bar.
#[derive(Clone, Copy, Debug)]
pub struct DialogAction<'a> {
    pub kind: ButtonKind,
    pub label: &'a str,
    pub enabled: bool,
    pub disabled_tip: Option<&'a str>,
}

impl<'a> DialogAction<'a> {
    pub fn primary(label: &'a str) -> Self {
        DialogAction {
            kind: ButtonKind::Primary,
            label,
            enabled: true,
            disabled_tip: None,
        }
    }

    pub fn secondary(label: &'a str) -> Self {
        DialogAction {
            kind: ButtonKind::Secondary,
            label,
            enabled: true,
            disabled_tip: None,
        }
    }

    pub fn ghost(label: &'a str) -> Self {
        DialogAction {
            kind: ButtonKind::Ghost,
            label,
            enabled: true,
            disabled_tip: None,
        }
    }

    pub fn danger(label: &'a str) -> Self {
        DialogAction {
            kind: ButtonKind::Danger,
            label,
            enabled: true,
            disabled_tip: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn disabled_tip(mut self, tip: &'a str) -> Self {
        self.disabled_tip = Some(tip);
        self
    }
}

/// Canonical order for dialog footer buttons: non-primary left (preserving order), primary right.
pub fn dialog_button_order(kinds: &[ButtonKind]) -> Vec<usize> {
    let mut order: Vec<usize> = kinds
        .iter()
        .enumerate()
        .filter(|(_, k)| **k != ButtonKind::Primary)
        .map(|(i, _)| i)
        .collect();
    order.extend(
        kinds
            .iter()
            .enumerate()
            .filter(|(_, k)| **k == ButtonKind::Primary)
            .map(|(i, _)| i),
    );
    order
}

fn action_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette().text);
    let pad_x = ui.spacing().button_padding.x * 2.0;
    (galley.size().x + pad_x + 2.0).max(size::DIALOG_BUTTON_MIN_W)
}

/// Renders a right-aligned dialog button bar with consistent size, spacing and order
/// (primary on the right), creating widgets left-to-right so Tab order matches visual order.
/// Returns the index in `actions` of the button clicked this frame, if any.
pub fn dialog_actions(ui: &mut egui::Ui, actions: &[DialogAction<'_>]) -> Option<usize> {
    dialog_actions_with_focus(ui, actions, false)
}

/// Like [`dialog_actions`], optionally requesting keyboard focus on the primary button.
pub fn dialog_actions_with_focus(
    ui: &mut egui::Ui,
    actions: &[DialogAction<'_>],
    focus_primary: bool,
) -> Option<usize> {
    if actions.is_empty() {
        return None;
    }
    let kinds: Vec<ButtonKind> = actions.iter().map(|a| a.kind).collect();
    let order = dialog_button_order(&kinds);
    let gap = space::SM;
    let total_w: f32 = order
        .iter()
        .map(|&i| action_width(ui, actions[i].label))
        .sum::<f32>()
        + gap * (order.len().saturating_sub(1) as f32);

    let mut clicked = None;
    let mut focused_any = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let lead = (ui.available_width() - total_w).max(0.0);
        if lead > 0.0 {
            ui.add_space(lead);
        }
        for &idx in &order {
            let act = &actions[idx];
            let btn = button(act.kind, act.label)
                .min_size(egui::vec2(size::DIALOG_BUTTON_MIN_W, size::DIALOG_BUTTON_H));
            let mut resp = add_kind(ui, act.kind, btn, act.enabled);
            if let Some(tip) = act.disabled_tip {
                resp = resp.on_disabled_hover_text(tip);
            }
            if focus_primary && !focused_any && act.kind == ButtonKind::Primary && act.enabled {
                focus_if(ui, &resp, true);
                focused_any = true;
            }
            paint_focus_ring(ui, &resp, radius::MD);
            if resp.clicked() {
                clicked = Some(idx);
            }
        }
    });
    clicked
}

/// Moves keyboard focus to `resp` when `should_focus` is `true`, scheduling a repaint so
/// focus takes effect on the next frame immediately.
pub fn focus_if(ui: &egui::Ui, resp: &egui::Response, should_focus: bool) {
    if should_focus {
        resp.request_focus();
        ui.ctx().request_repaint();
    }
}

/// Returns `true` when a singleline `TextEdit` just submitted via the Enter key.
pub fn text_edit_enter(ui: &egui::Ui, resp: &egui::Response) -> bool {
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Returns `true` when Enter should trigger a dialog's primary action: either a text field
/// submitted via Enter (`field_enter`), or no popup/widget has focus and Enter was pressed.
pub fn dialog_enter(ui: &mut egui::Ui, field_enter: bool, popup_was_open: bool) -> bool {
    if field_enter {
        return true;
    }
    if popup_was_open || egui::Popup::is_any_open(ui.ctx()) {
        return false;
    }
    let nothing_focused = ui.memory(|m| m.focused().is_none());
    nothing_focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
}

#[cfg(test)]
pub(crate) fn run_headless(
    ctx: &egui::Context,
    input: egui::RawInput,
    run: impl FnMut(&mut egui::Ui),
) {
    let mut out = ctx.run_ui(input, run);
    out.textures_delta.clear();
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Installs both Dark and Light styles into `ctx`. Call once at startup, after the fonts.
pub fn install(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |s| apply_palette(s, ThemeMode::Dark));
    ctx.style_mut_of(egui::Theme::Light, |s| apply_palette(s, ThemeMode::Light));
    ctx.set_theme(egui::Theme::Dark);
    set_mode(ThemeMode::Dark);
}

/// Syncs `ctx` and the active palette with the user's [`ThemePref`], switching live.
pub fn sync_theme(ctx: &egui::Context, pref: ThemePref) -> ThemeMode {
    let system = ctx.system_theme();
    // The registry is read only when egui does not know the OS theme, never on every frame.
    let os_light = if pref == ThemePref::System && system.is_none() {
        crate::single_instance::system_uses_light_theme()
    } else {
        None
    };
    let mode = resolve_theme(pref, system, os_light);
    let egui_theme = match mode {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    };
    if ctx.theme() != egui_theme {
        ctx.set_theme(egui_theme);
    }
    set_mode(mode);
    mode
}

/// Scroll bars for every `ScrollArea`: solid, so the bar takes its own gutter instead of
/// floating over the content, with a gap on both sides so it never touches a button.
pub fn scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_width: 8.0,
        bar_inner_margin: space::SM,
        bar_outer_margin: space::XS / 2.0,
        ..egui::style::ScrollStyle::solid()
    }
}

/// Applies the dark token values into one egui [`egui::Style`].
pub fn apply(style: &mut egui::Style) {
    apply_palette(style, ThemeMode::Dark);
}

/// Writes the token values of `mode` into one egui [`egui::Style`].
pub fn apply_palette(style: &mut egui::Style, mode: ThemeMode) {
    use egui::TextStyle;
    let p = palette_for(mode);

    style.text_styles = [
        (TextStyle::Small, font(text::CAPTION)),
        (TextStyle::Body, font(text::BODY)),
        (TextStyle::Button, font(text::BODY)),
        (TextStyle::Heading, font(text::HEADING)),
        (
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        ),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(space::SM, space::SM);
    s.button_padding = egui::vec2(space::MD, 5.0);
    s.interact_size = egui::vec2(40.0, 28.0);
    s.window_margin = Margin::same(space::LG as i8);
    s.menu_margin = Margin::same(space::SM as i8);
    s.indent = space::LG;
    s.combo_width = 160.0;
    s.text_edit_width = 240.0;
    s.scroll = scroll_style();

    let v = &mut style.visuals;
    *v = match mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };
    v.override_text_color = None;
    v.weak_text_color = Some(p.text_faint);
    v.panel_fill = p.bg_app;
    v.window_fill = p.bg_raised;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(radius::MODAL);
    v.menu_corner_radius = CornerRadius::same(radius::CONTROL);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 28,
        spread: 0,
        color: p.window_shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 2,
        color: p.popup_shadow,
    };
    v.extreme_bg_color = p.bg_input;
    v.text_edit_bg_color = Some(p.bg_input);
    v.faint_bg_color = p.bg_panel;
    v.code_bg_color = p.bg_input;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.accent_fill;
    v.selection.stroke = Stroke::new(1.0, p.on_accent);
    v.text_cursor.stroke = Stroke::new(2.0, p.accent);
    v.striped = false;

    let r = CornerRadius::same(radius::CONTROL);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.bg_raised;
    w.noninteractive.weak_bg_fill = p.bg_raised;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text_muted);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = p.bg_hover;
    w.inactive.weak_bg_fill = p.bg_hover;
    w.inactive.bg_stroke = match mode {
        ThemeMode::Dark => Stroke::NONE,
        ThemeMode::Light => Stroke::new(1.0, p.border),
    };
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = p.bg_active;
    w.hovered.weak_bg_fill = p.bg_active;
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = p.border_strong;
    w.active.weak_bg_fill = p.border_strong;
    w.active.bg_stroke = Stroke::new(2.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.bg_fill = p.bg_active;
    w.open.weak_bg_fill = p.bg_active;
    w.open.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = r;
}

/// Linear-light relative luminance (WCAG 2.x).
fn luminance(c: Color32) -> f32 {
    let ch = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

/// WCAG contrast ratio of two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_PALETTES: [(&str, ThemeMode, &Palette); 2] = [
        ("dark", ThemeMode::Dark, &DARK),
        ("light", ThemeMode::Light, &LIGHT),
    ];

    #[test]
    fn every_palette_reserves_a_scroll_bar_gutter() {
        for (name, mode, _) in ALL_PALETTES {
            let mut style = egui::Style::default();
            apply_palette(&mut style, mode);
            let s = &style.spacing.scroll;
            assert!(
                !s.floating,
                "{name}: scroll bars must not float over content"
            );
            assert!(s.bar_inner_margin >= space::SM, "{name}: gap to content");
        }
    }

    #[test]
    fn full_width_button_in_a_scroll_area_keeps_a_gap_from_the_bar() {
        let ctx = egui::Context::default();
        install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 200.0),
            )),
            ..Default::default()
        };
        let mut outer = egui::Rect::NOTHING;
        let mut button = egui::Rect::NOTHING;
        // The bar fades in once the area knows its content overflows; let
        // the animation finish.
        for frame in 0..30 {
            let input = egui::RawInput {
                time: Some(frame as f64 / 10.0),
                ..input.clone()
            };
            run_headless(&ctx, input, |ui| {
                outer = ui.max_rect();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for i in 0..40 {
                        let r = ui.add_sized([ui.available_width(), 24.0], egui::Button::new("x"));
                        if i == 0 {
                            button = r.rect;
                        }
                    }
                });
            });
        }
        let s = scroll_style();
        let gutter = s.bar_width + s.bar_inner_margin + s.bar_outer_margin;
        assert!(
            button.right() <= outer.right() - gutter + 0.5,
            "button {button:?} runs under the scroll bar of {outer:?}"
        );
    }

    #[test]
    fn text_tokens_meet_wcag_aa_on_their_surfaces_in_both_palettes() {
        for (name, _, p) in ALL_PALETTES {
            for bg in [
                p.bg_app,
                p.bg_panel,
                p.bg_raised,
                p.bg_card,
                p.bg_input,
                p.bg_hover,
            ] {
                assert!(
                    contrast(p.text, bg) >= 7.0,
                    "{name}: text on {bg:?} = {:.2}",
                    contrast(p.text, bg)
                );
                assert!(
                    contrast(p.text_muted, bg) >= 4.5,
                    "{name}: text_muted on {bg:?} = {:.2}",
                    contrast(p.text_muted, bg)
                );
            }
            for bg in [p.bg_app, p.bg_panel, p.bg_raised, p.bg_card, p.bg_input] {
                assert!(
                    contrast(p.text_faint, bg) >= 4.5,
                    "{name}: text_faint on {bg:?} = {:.2}",
                    contrast(p.text_faint, bg)
                );
            }
            for bg in [p.info_bg, p.warning_bg, p.danger_bg] {
                assert!(
                    contrast(p.text, bg) >= 4.5,
                    "{name}: banner {bg:?} = {:.2}",
                    contrast(p.text, bg)
                );
            }
        }
    }

    #[test]
    fn accent_fill_carries_white_text_in_both_palettes() {
        for (name, _, p) in ALL_PALETTES {
            assert!(
                contrast(p.on_accent, p.accent_fill) >= 4.5,
                "{name} accent_fill"
            );
            assert!(
                contrast(p.on_accent, p.accent_fill_hover) >= 4.5,
                "{name} accent_fill_hover"
            );
            assert!(
                contrast(p.on_accent, p.danger_fill) >= 4.5,
                "{name} danger_fill"
            );
            assert!(
                contrast(p.on_accent, p.danger_fill_hover) >= 4.5,
                "{name} danger_fill_hover"
            );
        }
    }

    #[test]
    fn status_text_meets_wcag_aa_on_dialog_surfaces_in_both_palettes() {
        for (name, _, p) in ALL_PALETTES {
            for bg in [p.bg_raised, p.bg_input] {
                assert!(
                    contrast(p.online, bg) >= 4.5,
                    "{name}: online on {bg:?} = {:.2}",
                    contrast(p.online, bg)
                );
                assert!(
                    contrast(p.danger, bg) >= 4.5,
                    "{name}: danger on {bg:?} = {:.2}",
                    contrast(p.danger, bg)
                );
            }
        }
    }

    #[test]
    fn applied_style_uses_aa_weak_text_and_accent_focus_stroke_in_both_palettes() {
        for (name, mode, p) in ALL_PALETTES {
            let mut style = egui::Style::default();
            apply_palette(&mut style, mode);
            let weak = style.visuals.weak_text_color();
            assert_eq!(weak, p.text_faint, "{name}");
            assert!(contrast(weak, p.bg_raised) >= 4.5, "{name}");
            assert_eq!(
                style.visuals.widgets.active.bg_stroke.color, p.accent,
                "{name}"
            );
            assert!(
                style.visuals.widgets.active.bg_stroke.width >= 2.0,
                "{name}"
            );
        }
    }

    #[test]
    fn video_tiles_stay_dark_in_both_modes() {
        assert_eq!(DARK.bg_tile, LIGHT.bg_tile);
        assert!(luminance(LIGHT.bg_tile) < 0.02);
        // Overlays on dark tiles use DARK tokens and pass WCAG AA on bg_tile.
        for c in [
            DARK.text,
            DARK.text_muted,
            DARK.text_faint,
            DARK.online,
            DARK.warning,
            DARK.danger,
            DARK.accent,
        ] {
            assert!(contrast(c, LIGHT.bg_tile) >= 4.5, "{c:?} on bg_tile");
        }
    }

    #[test]
    fn resolve_theme_follows_preference_then_egui_then_os_registry() {
        assert_eq!(
            resolve_theme(ThemePref::Dark, Some(egui::Theme::Light), Some(true)),
            ThemeMode::Dark
        );
        assert_eq!(
            resolve_theme(ThemePref::Light, Some(egui::Theme::Dark), Some(false)),
            ThemeMode::Light
        );
        assert_eq!(
            resolve_theme(ThemePref::System, Some(egui::Theme::Light), Some(false)),
            ThemeMode::Light
        );
        assert_eq!(
            resolve_theme(ThemePref::System, Some(egui::Theme::Dark), Some(true)),
            ThemeMode::Dark
        );
        assert_eq!(
            resolve_theme(ThemePref::System, None, Some(true)),
            ThemeMode::Light
        );
        assert_eq!(
            resolve_theme(ThemePref::System, None, Some(false)),
            ThemeMode::Dark
        );
        assert_eq!(
            resolve_theme(ThemePref::System, None, None),
            ThemeMode::Dark
        );
    }

    #[test]
    fn sync_theme_switches_egui_visuals_and_active_palette_live() {
        let ctx = egui::Context::default();
        install(&ctx);
        assert_eq!(sync_theme(&ctx, ThemePref::Light), ThemeMode::Light);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert_eq!(palette().bg_app, LIGHT.bg_app);
        assert_eq!(ctx.global_style().visuals.panel_fill, LIGHT.bg_app);

        assert_eq!(sync_theme(&ctx, ThemePref::Dark), ThemeMode::Dark);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert_eq!(palette().bg_app, DARK.bg_app);
        assert_eq!(ctx.global_style().visuals.panel_fill, DARK.bg_app);
    }

    #[test]
    fn dialog_button_order_places_primary_on_the_right() {
        assert_eq!(
            dialog_button_order(&[ButtonKind::Primary, ButtonKind::Secondary]),
            vec![1, 0]
        );
        assert_eq!(
            dialog_button_order(&[
                ButtonKind::Secondary,
                ButtonKind::Danger,
                ButtonKind::Primary
            ]),
            vec![0, 1, 2]
        );
        assert_eq!(
            dialog_button_order(&[
                ButtonKind::Primary,
                ButtonKind::Danger,
                ButtonKind::Secondary
            ]),
            vec![1, 2, 0]
        );
    }

    #[test]
    fn dialog_actions_places_primary_right_of_secondary_and_handles_clicks() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut sec_rect = egui::Rect::NOTHING;
        let mut pri_rect = egui::Rect::NOTHING;
        run_headless(&ctx, egui::RawInput::default(), |ui| {
            let mut rects = Vec::new();
            let actions = [DialogAction::primary("Lưu"), DialogAction::secondary("Huỷ")];
            let order = dialog_button_order(&[actions[0].kind, actions[1].kind]);
            ui.horizontal(|ui| {
                for &idx in &order {
                    let r = add_button(ui, actions[idx].kind, actions[idx].label, true).rect;
                    rects.push((idx, r));
                }
            });
            for (idx, r) in rects {
                if idx == 1 {
                    sec_rect = r;
                } else {
                    pri_rect = r;
                }
            }
        });
        assert!(
            pri_rect.left() >= sec_rect.right(),
            "primary {pri_rect:?} should be right of secondary {sec_rect:?}"
        );

        let mut clicked = None;
        let mut bar_rect = egui::Rect::NOTHING;
        run_headless(&ctx, egui::RawInput::default(), |ui| {
            ui.set_width(360.0);
            let actions = [DialogAction::secondary("Huỷ"), DialogAction::primary("Lưu")];
            clicked = dialog_actions(ui, &actions);
            bar_rect = ui.min_rect();
        });
        assert_eq!(clicked, None);
        assert!(bar_rect.height() >= size::DIALOG_BUTTON_H);
    }

    #[test]
    fn dialog_enter_triggers_only_when_unblocked() {
        let ctx = egui::Context::default();
        let enter_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };

        let mut triggered = false;
        run_headless(&ctx, enter_input.clone(), |ui| {
            triggered = dialog_enter(ui, false, false);
        });
        assert!(triggered, "Enter with no focus or popup triggers primary");

        let mut blocked = true;
        run_headless(&ctx, enter_input, |ui| {
            blocked = dialog_enter(ui, false, true);
        });
        assert!(!blocked, "open popup blocks dialog-level Enter");
    }

    #[test]
    fn status_and_focus_colours_are_visible_on_panels_in_both_palettes() {
        // Non-text UI components need 3:1 (WCAG 1.4.11).
        for (name, _, p) in ALL_PALETTES {
            for c in [p.accent, p.online, p.warning, p.danger] {
                assert!(
                    contrast(c, p.bg_panel) >= 3.0,
                    "{name}: {c:?} on bg_panel = {:.2}",
                    contrast(c, p.bg_panel)
                );
            }
        }
        for c in [DARK.accent, DARK.online, DARK.warning, DARK.danger] {
            assert!(contrast(c, DARK.bg_tile) >= 3.0, "{c:?} on bg_tile");
        }
    }

    #[test]
    fn text_and_status_tokens_meet_wcag_aa_on_app_and_tile_backgrounds_in_both_palettes() {
        for (name, _, p) in ALL_PALETTES {
            for bg in [p.bg_app, p.bg_panel, p.bg_raised] {
                assert!(contrast(p.text, bg) >= 4.5, "{name}: text on {bg:?}");
                assert!(
                    contrast(p.text_muted, bg) >= 4.5,
                    "{name}: text_muted on {bg:?}"
                );
                assert!(
                    contrast(p.text_faint, bg) >= 4.5,
                    "{name}: text_faint on {bg:?}"
                );
                assert!(contrast(p.error, bg) >= 4.5, "{name}: error on {bg:?}");
                assert!(contrast(p.warning, bg) >= 4.5, "{name}: warning on {bg:?}");
                assert!(contrast(p.success, bg) >= 4.5, "{name}: success on {bg:?}");
                assert!(
                    contrast(p.recording, bg) >= 4.5,
                    "{name}: recording on {bg:?}"
                );
            }
            assert!(
                contrast(p.recording, p.recording_bg) >= 4.5,
                "{name}: recording on recording_bg"
            );
            assert!(
                contrast(p.error, p.danger_bg) >= 4.5,
                "{name}: error on danger_bg"
            );
        }
    }

    #[test]
    fn no_color_literals_in_ui_outside_theme() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let ui_dir = manifest_dir.join("src").join("ui");
        let mut violations = Vec::new();

        let allow_list = ["theme.rs"];

        for entry in std::fs::read_dir(&ui_dir).expect("read ui dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let file_name = path.file_name().unwrap().to_str().unwrap();
            if allow_list.contains(&file_name) {
                continue;
            }

            let content = std::fs::read_to_string(&path).expect("read file");
            for (line_no, line) in content.lines().enumerate() {
                // Decoding pixels into an image is not a colour literal.
                if line.contains("ColorImage::from_rgba") {
                    continue;
                }
                if line.contains("Color32::")
                    || line.contains("from_rgb")
                    || line.contains("from_rgba")
                    || line.contains("from_white_alpha")
                    || line.contains("from_black_alpha")
                {
                    violations.push(format!("{file_name}:{}: {}", line_no + 1, line.trim()));
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Found hardcoded color literals in ui files outside theme.rs:\n{}",
            violations.join("\n")
        );
    }

    /// Renders one themed button at a fixed spot with the pointer at `pointer`, optionally
    /// pressed, and returns its response rect and whether it was hovered.
    fn button_frame(
        ctx: &egui::Context,
        kind: ButtonKind,
        pointer: egui::Pos2,
        pressed: bool,
    ) -> (egui::Rect, bool) {
        let mut events = vec![egui::Event::PointerMoved(pointer)];
        if pressed {
            events.push(egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        let mut out = (egui::Rect::NOTHING, false);
        run_headless(ctx, input, |ui| {
            let resp = add_button(ui, kind, "Thêm camera", true);
            out = (resp.rect, resp.hovered());
        });
        out
    }

    #[test]
    fn themed_buttons_keep_their_size_when_hovered_or_pressed() {
        for kind in [
            ButtonKind::Primary,
            ButtonKind::Secondary,
            ButtonKind::Ghost,
            ButtonKind::Danger,
        ] {
            let ctx = egui::Context::default();
            install(&ctx);
            let away = egui::pos2(390.0, 190.0);
            button_frame(&ctx, kind, away, false);
            let (idle, _) = button_frame(&ctx, kind, away, false);
            let over = idle.center();
            button_frame(&ctx, kind, over, false);
            let (hover, is_hovered) = button_frame(&ctx, kind, over, false);
            assert!(is_hovered, "{kind:?}: pointer should hover the button");
            assert_eq!(hover, idle, "{kind:?}: hover changed the button rect");
            let (pressed, _) = button_frame(&ctx, kind, over, true);
            assert_eq!(pressed, idle, "{kind:?}: press changed the button rect");
        }
    }

    #[test]
    fn contrast_of_black_and_white_is_21() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    }

    #[test]
    fn toggle_switch_flips_on_click_and_keeps_fixed_size() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut checked = false;
        let mut rect = egui::Rect::NOTHING;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 80.0));

        // Frame 1: measure rect.
        run_headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                rect = toggle_switch(ui, &mut checked, "Demo toggle").rect;
            },
        );
        assert_eq!(rect.size(), egui::vec2(size::TOGGLE_W, size::TOGGLE_H));
        assert!(!checked);

        // Frame 2 + 3: pointer down then up inside toggle rect flips checked.
        let center = rect.center();
        for pressed in [true, false] {
            run_headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(center),
                        egui::Event::PointerButton {
                            pos: center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let _ = toggle_switch(ui, &mut checked, "Demo toggle");
                },
            );
        }
        assert!(checked, "clicking toggle_switch must flip checked");
    }
}
