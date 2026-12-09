//! Design tokens of the dark and light themes and the calls that apply them.
//!
//! Every colour, spacing step, radius and text size of the UI comes from here, so the
//! screens never pick their own. See `docs/design/ui-redesign.md` and ADR-0014.

use std::sync::atomic::{AtomicU8, Ordering};

use camdeck_config::model::{AccentPref, ThemePref};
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
    /// The 64 px navigation rail (Hearth surface 2).
    pub bg_rail: Color32,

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
    /// The accent at 16 % (dark) / 12 % (light) over `bg_panel`: the selected list row and chips.
    /// Carries `text` at >= 4.5:1 and `accent` at >= 3:1.
    pub accent_soft: Color32,

    pub online: Color32,
    pub success: Color32,
    /// Eco mode on (the toolbar leaf): the success green, semantic, never follows the accent.
    pub eco: Color32,
    /// The square behind the Eco leaf while Eco is on: `eco` at 16 % (dark) / 12 % (light) over
    /// `bg_panel`, like `accent_soft`. Carries `eco` at >= 3:1.
    pub eco_soft: Color32,
    /// `eco_soft` under the pointer: `eco` at 24 % (dark) / 18 % (light) over `bg_panel`.
    /// Carries `eco` at >= 3:1.
    pub eco_soft_hover: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub error: Color32,
    pub recording: Color32,
    /// Danger fill behind `on_danger` text (destructive buttons): >= 4.5:1.
    pub danger_fill: Color32,
    pub danger_fill_hover: Color32,
    /// Text on `danger_fill`. Fixed white, so it never follows the accent.
    pub on_danger: Color32,
    pub offline: Color32,

    /// Informational blue (info toasts, cloud-source marks). Semantic: never follows the accent.
    pub info: Color32,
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
    /// Full-viewport dark backdrop behind the picture lightbox.
    pub scrim_lightbox: Color32,
    /// Translucent button fills inside the dark picture lightbox.
    pub lightbox_btn_bg: Color32,
    pub lightbox_btn_hover: Color32,
    /// Muted caption text inside the dark picture lightbox.
    pub lightbox_sub: Color32,
    /// Placeholder living-room scene colours for the mini tile in Settings > Appearance.
    pub preview_wall: Color32,
    pub preview_floor: Color32,
    pub preview_sofa: Color32,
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
    bg_app: Color32::from_rgb(20, 21, 23),
    bg_panel: Color32::from_rgb(28, 30, 33),
    bg_raised: Color32::from_rgb(37, 40, 44),
    bg_card: Color32::from_rgb(42, 45, 50),
    bg_input: Color32::from_rgb(20, 21, 23),
    bg_tile: Color32::from_rgb(9, 10, 12),
    bg_hover: Color32::from_rgb(46, 50, 56),
    bg_active: Color32::from_rgb(56, 61, 68),
    bg_rail: Color32::from_rgb(37, 40, 44),

    border: Color32::from_rgb(47, 51, 56),
    border_strong: Color32::from_rgb(126, 133, 144),

    text: Color32::from_rgb(236, 234, 230),
    text_muted: Color32::from_rgb(180, 177, 170),
    text_faint: Color32::from_rgb(156, 153, 143),

    accent: Color32::from_rgb(91, 155, 255),
    accent_fill: Color32::from_rgb(40, 104, 214),
    accent_fill_hover: Color32::from_rgb(33, 92, 196),
    on_accent: Color32::WHITE,
    accent_soft: Color32::from_rgb(38, 50, 69),

    online: Color32::from_rgb(61, 214, 140),
    success: Color32::from_rgb(61, 214, 140),
    eco: Color32::from_rgb(61, 214, 140),
    eco_soft: Color32::from_rgb(33, 59, 50),
    eco_soft_hover: Color32::from_rgb(36, 74, 59),
    warning: Color32::from_rgb(245, 181, 68),
    danger: Color32::from_rgb(242, 123, 123),
    error: Color32::from_rgb(242, 123, 123),
    recording: Color32::from_rgb(242, 123, 123),
    danger_fill: Color32::from_rgb(184, 42, 46),
    danger_fill_hover: Color32::from_rgb(160, 34, 38),
    on_danger: Color32::WHITE,
    offline: Color32::from_rgb(154, 163, 177),

    info: Color32::from_rgb(91, 155, 255),
    info_bg: Color32::from_rgb(22, 44, 78),
    warning_bg: Color32::from_rgb(66, 48, 12),
    danger_bg: Color32::from_rgb(74, 24, 26),
    recording_bg: Color32::from_rgb(74, 24, 26),

    transparent: Color32::TRANSPARENT,
    white: Color32::WHITE,
    image_tint: Color32::WHITE,

    scrim: Color32::from_black_alpha(176),
    scrim_soft: Color32::from_black_alpha(140),
    scrim_modal: Color32::from_black_alpha(140),
    scrim_lightbox: Color32::from_rgba_premultiplied(2, 2, 3, 236),
    lightbox_btn_bg: Color32::from_rgba_premultiplied(36, 36, 36, 36),
    lightbox_btn_hover: Color32::from_rgba_premultiplied(62, 62, 62, 62),
    lightbox_sub: Color32::from_rgb(215, 219, 225),
    preview_wall: Color32::from_rgb(186, 168, 140),
    preview_floor: Color32::from_rgb(138, 118, 92),
    preview_sofa: Color32::from_rgb(92, 108, 128),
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
    popup_shadow: Color32::from_black_alpha(90),
};

/// Light palette: cool paper neutrals with matching blue accent; video tiles stay dark.
pub const LIGHT: Palette = Palette {
    bg_app: Color32::from_rgb(246, 243, 238),
    bg_panel: Color32::from_rgb(255, 255, 255),
    bg_raised: Color32::from_rgb(255, 255, 255),
    bg_card: Color32::from_rgb(249, 247, 243),
    bg_input: Color32::from_rgb(246, 243, 238),
    // Video tiles keep a dark surround in both modes.
    bg_tile: Color32::from_rgb(9, 10, 12),
    bg_hover: Color32::from_rgb(239, 235, 228),
    bg_active: Color32::from_rgb(229, 224, 214),
    bg_rail: Color32::from_rgb(239, 235, 228),

    border: Color32::from_rgb(226, 221, 211),
    border_strong: Color32::from_rgb(131, 124, 112),

    text: Color32::from_rgb(31, 29, 26),
    text_muted: Color32::from_rgb(88, 83, 74),
    text_faint: Color32::from_rgb(102, 95, 85),

    accent: Color32::from_rgb(26, 95, 204),
    accent_fill: Color32::from_rgb(32, 96, 206),
    accent_fill_hover: Color32::from_rgb(24, 80, 180),
    on_accent: Color32::WHITE,
    accent_soft: Color32::from_rgb(228, 236, 249),

    online: Color32::from_rgb(14, 104, 68),
    success: Color32::from_rgb(14, 104, 68),
    eco: Color32::from_rgb(14, 104, 68),
    eco_soft: Color32::from_rgb(226, 237, 233),
    eco_soft_hover: Color32::from_rgb(212, 228, 221),
    warning: Color32::from_rgb(134, 80, 0),
    danger: Color32::from_rgb(174, 42, 42),
    error: Color32::from_rgb(174, 42, 42),
    recording: Color32::from_rgb(174, 42, 42),
    danger_fill: Color32::from_rgb(184, 38, 42),
    danger_fill_hover: Color32::from_rgb(156, 30, 34),
    on_danger: Color32::WHITE,
    offline: Color32::from_rgb(81, 92, 107),

    info: Color32::from_rgb(26, 95, 204),
    info_bg: Color32::from_rgb(226, 238, 255),
    warning_bg: Color32::from_rgb(254, 243, 214),
    danger_bg: Color32::from_rgb(253, 232, 233),
    recording_bg: Color32::from_rgb(253, 232, 233),

    transparent: Color32::TRANSPARENT,
    white: Color32::WHITE,
    image_tint: Color32::WHITE,

    scrim: Color32::from_black_alpha(176),
    scrim_soft: Color32::from_black_alpha(140),
    scrim_modal: Color32::from_black_alpha(120),
    scrim_lightbox: Color32::from_rgba_premultiplied(2, 2, 3, 236),
    lightbox_btn_bg: Color32::from_rgba_premultiplied(36, 36, 36, 36),
    lightbox_btn_hover: Color32::from_rgba_premultiplied(62, 62, 62, 62),
    lightbox_sub: Color32::from_rgb(215, 219, 225),
    preview_wall: Color32::from_rgb(186, 168, 140),
    preview_floor: Color32::from_rgb(138, 118, 92),
    preview_sofa: Color32::from_rgb(92, 108, 128),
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
    popup_shadow: Color32::from_black_alpha(36),
};

// The active mode and accent are per test thread under `cfg(test)` (see `crate::global`).
ui_global! {
    static ACTIVE_MODE: AtomicU8 = AtomicU8::new(ThemeMode::Dark as u8);
}

pub fn current_mode() -> ThemeMode {
    ThemeMode::from_u8(ACTIVE_MODE.with(|m| m.load(Ordering::Relaxed)))
}

pub fn set_mode(mode: ThemeMode) {
    ACTIVE_MODE.with(|m| m.store(mode as u8, Ordering::Relaxed));
}

mod accent;
pub use accent::*;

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
    /// The dark halo under a tile's name, so it reads on any picture without a strip behind it
    /// (black at 78 %).
    pub const TEXT_HALO: Color32 = Color32::from_black_alpha(200);
    pub const PAD_STROKE: Color32 = DARK.pad_stroke;
    pub const PAD_DOT: Color32 = DARK.pad_dot;
    pub const BADGE_LAN_BG: Color32 = DARK.badge_lan_bg;
    pub const BADGE_CLOUD_BG: Color32 = DARK.badge_cloud_bg;
    /// The translucent circle behind a tile card's state icon (white at 14 %, ADR-0041).
    pub const BADGE_GLASS: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
    /// The track of the waking progress bar on a tile (white at 22 %).
    pub const BAR_TRACK: Color32 = Color32::from_rgba_premultiplied(56, 56, 56, 56);
    /// The backdrop of the fullscreen view, in both themes (the mockup's `#06080A`).
    pub const FULLSCREEN_BG: Color32 = Color32::from_rgb(6, 8, 10);
    /// The glass pill behind the fullscreen tool bar (the mockup's `rgba(10,12,16,.78)`).
    pub const FULLSCREEN_GLASS: Color32 = Color32::from_rgba_premultiplied(8, 9, 12, 199);
    /// The scrim behind the fullscreen top bar at its top edge (`#06080A` at 78 %), fading to
    /// nothing at its bottom edge.
    pub const FULLSCREEN_SCRIM_TOP: Color32 = Color32::from_rgba_premultiplied(5, 6, 8, 199);
    /// The scrim behind the fullscreen bottom strip at its bottom edge (`#06080A` at 84 %),
    /// fading to nothing at its top edge.
    pub const FULLSCREEN_SCRIM_BOTTOM: Color32 = Color32::from_rgba_premultiplied(5, 7, 8, 214);
    /// The fill of a fullscreen tool that is on, but for REC (white at 18 %).
    pub const FULLSCREEN_TOOL_ON: Color32 = Color32::from_rgba_premultiplied(46, 46, 46, 46);
    /// The line between the tool groups of the fullscreen tool bar (white at 18 %).
    pub const FULLSCREEN_RULE: Color32 = Color32::from_rgba_premultiplied(46, 46, 46, 46);
}

/// Spacing steps, in points. Nothing in the UI uses another gap.
pub mod space {
    /// Hairline gaps: nav row gap, segmented control padding.
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    /// Tile grid gap, label to field.
    pub const S6: f32 = 6.0;
    pub const SM: f32 = 8.0;
    /// Input horizontal padding, nav row padding.
    pub const S10: f32 = 10.0;
    pub const MD: f32 = 12.0;
    /// Content area side and bottom padding.
    pub const S14: f32 = 14.0;
    pub const LG: f32 = 16.0;
    /// Dialog horizontal padding (header, body and footer share it).
    pub const S20: f32 = 20.0;
    pub const XL: f32 = 24.0;
}

/// Corner radii, in points.
pub mod radius {
    /// Day buttons, thumbs, tooltips, small chips (R1). The old 4 px `SM` is merged into this.
    pub const MD: u8 = 6;
    /// Buttons, inputs, combos, sidebar nav pills.
    pub const CONTROL: u8 = 10;
    /// Grouped settings cards and toast banners.
    pub const CARD: u8 = 10;
    pub const LG: u8 = 10;
    /// Elevated modal windows and floating panels.
    pub const MODAL: u8 = 16;
    /// Video tile (Hearth).
    pub const TILE: u8 = 12;
    /// Popup menus and floating panels (Hearth).
    pub const POPUP: u8 = 16;
    /// In-app toasts: R3, the same 16 as popups (blueprint 6.6).
    pub const TOAST: u8 = 16;
    /// Full pill (toggle tracks, circular icon buttons).
    pub const PILL: u8 = 255;
}

/// Type scale, in points (Segoe UI).
pub mod text {
    pub const CAPTION: f32 = 11.5;
    pub const MONO: f32 = 12.0;
    pub const BODY_SM: f32 = 12.5;
    pub const BODY: f32 = 14.0;
    pub const TITLE: f32 = 16.0;
    pub const HEADING: f32 = 20.0;
    pub const DISPLAY: f32 = 26.0;
}

pub mod size {
    pub const TOOLBAR_H: f32 = 44.0;
    pub const SIDEBAR_W: f32 = 232.0;
    /// The navigation rail (Hearth).
    pub const RAIL_W: f32 = 64.0;
    /// Square rail button.
    pub const RAIL_BUTTON: f32 = 44.0;
    /// The camera list panel (Hearth).
    pub const LIST_W: f32 = 260.0;
    /// The smallest click area of any control (owner D4). An icon keeps its drawn size and its
    /// hit area grows around it to this side.
    pub const MIN_HIT: f32 = 32.0;
    /// Square icon button; meets the 24 px minimum target with room to spare.
    pub const ICON_BUTTON: f32 = 30.0;
    pub const DIALOG_BUTTON_H: f32 = 34.0;
    /// Small button height (dense rows, tile cards).
    pub const BUTTON_H_SM: f32 = 28.0;
    /// Text input height; the small variant serves dense rows.
    pub const INPUT_H: f32 = 36.0;
    pub const INPUT_H_SM: f32 = 28.0;
    pub const DIALOG_BUTTON_MIN_W: f32 = 76.0;
    pub const POPUP_HEADER_H: f32 = 52.0;
    /// Dialog footer: 12 + a 34 button + 12.
    pub const POPUP_FOOTER_H: f32 = 58.0;
    pub const SETTINGS_NAV_W: f32 = 216.0;
    pub const TOGGLE_W: f32 = 40.0;
    pub const TOGGLE_H: f32 = 22.0;
    /// In-app toast width (blueprint 6.6); it shrinks to 92 % of a narrower window.
    pub const TOAST_W: f32 = 360.0;
    /// In-app toast minimum height.
    pub const TOAST_MIN_H: f32 = 44.0;
    /// Gap between stacked toasts.
    pub const TOAST_GAP: f32 = 8.0;
    /// The toast close button.
    pub const TOAST_CLOSE: f32 = 24.0;
    /// The toast kind glyph; centred on the text block, one line or two.
    pub const TOAST_ICON: f32 = 16.0;
    /// Round accent swatch in Settings; above the 24 px minimum target.
    pub const ACCENT_SWATCH: f32 = 26.0;
    pub const TILE_BAR_H: f32 = 30.0;
    pub const TILE_GAP: f32 = 6.0;
    /// Minimum width of a popup menu (tile assignment, tile overflow).
    pub const MENU_MIN_W: f32 = 168.0;
    /// One action row of a popup menu (icon + label); above the 24 px minimum target.
    pub const MENU_ITEM_H: f32 = 32.0;
    /// The leading icon of a menu action row.
    pub const MENU_ICON: f32 = 16.0;
    /// Padding between a popup menu's border and its rows: the menu radius `POPUP` 16 minus
    /// the row radius `MD` 6, so a hovered row's corners run parallel to the menu's.
    pub const MENU_PAD: f32 = super::space::S10;
    /// How far a menu's text content (headings, labels, switches, sliders) sits in from a row's
    /// edge: the same 8 px as the icon of a [`MENU_ITEM_H`] action row, so they line up.
    pub const MENU_ROW_INSET: f32 = super::space::SM;
    /// The grid glyph of a layout switch segment (1, 4, 9 or 16 tiles).
    pub const LAYOUT_ICON: f32 = 16.0;
}

/// Visual role of a button across dialogs and panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    /// Text-only button in the accent colour (blueprint 5.1).
    Ghost,
    /// Outline: transparent fill, 1 px danger border and danger text. For destructive actions that
    /// are not the final confirm, and so never competes with the accent toggle for attention.
    Danger,
    /// Filled danger button for the final confirm of a destructive action.
    DangerSolid,
}

/// Border width [`button`] draws for `kind` in every state.
fn button_stroke_width(kind: ButtonKind) -> f32 {
    match kind {
        ButtonKind::Secondary | ButtonKind::Danger => 1.0,
        ButtonKind::Primary | ButtonKind::Ghost | ButtonKind::DangerSolid => 0.0,
    }
}

/// Rest, hover and pressed fills for kinds drawn without an explicit `.fill()`; `None` for the
/// kinds that pin their fill on the button. Ghost (accent text) and the Danger outline wash with
/// their own soft tint, never `bg_active` (accent and danger text on `bg_active` are banned pairs).
fn weak_fills(p: &Palette, kind: ButtonKind) -> Option<(Color32, Color32, Color32)> {
    match kind {
        ButtonKind::Ghost => Some((p.transparent, p.accent_soft, p.accent_soft)),
        ButtonKind::Danger => Some((p.transparent, p.danger_bg, p.danger_bg)),
        ButtonKind::Primary | ButtonKind::Secondary | ButtonKind::DangerSolid => None,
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
        if let Some((rest, hover, press)) = weak_fills(p, kind) {
            w.inactive.weak_bg_fill = rest;
            w.hovered.weak_bg_fill = hover;
            w.active.weak_bg_fill = press;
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

/// A button caption in the 600 weight.
fn button_label(label: &str) -> RichText {
    RichText::new(label).font(font_semibold(text::BODY))
}

/// Builds a themed button using an explicit palette (e.g. `&theme::DARK` over video tiles).
pub fn button_with_palette<'a>(p: &Palette, kind: ButtonKind, label: &'a str) -> egui::Button<'a> {
    match kind {
        ButtonKind::Primary => egui::Button::new(button_label(label).color(p.on_accent))
            .fill(p.accent_fill)
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Secondary => egui::Button::new(button_label(label).color(p.text))
            .fill(p.bg_hover)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Ghost => egui::Button::new(button_label(label).color(p.accent))
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Danger => egui::Button::new(button_label(label).color(p.danger))
            .stroke(Stroke::new(1.0, p.danger))
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::DangerSolid => egui::Button::new(button_label(label).color(p.on_danger))
            .fill(p.danger_fill)
            .stroke(Stroke::NONE)
            .corner_radius(radius::CONTROL)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
    }
}

/// The look of an [`icon_label_button`]. It is a separate variant from [`ButtonKind`], so the
/// text-only dialog buttons keep their look (ADR-0041).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconButtonTone {
    /// The mockup's cream `.btn.sec`: a light raised fill, a hairline and body text. Hover darkens
    /// the fill one step.
    Cream,
    /// Glass on dark video chrome (the fullscreen top bar): white text on a faint white fill.
    OnDark,
}

/// The fill, hover fill, stroke and text colour of an [`icon_label_button`].
pub fn icon_button_colors(
    p: &Palette,
    tone: IconButtonTone,
) -> (Color32, Color32, Stroke, Color32) {
    match tone {
        IconButtonTone::Cream => (p.bg_active, p.bg_hover, Stroke::new(1.0, p.border), p.text),
        IconButtonTone::OnDark => (
            Color32::from_white_alpha(20),
            Color32::from_white_alpha(36),
            Stroke::new(1.0, Color32::from_white_alpha(30)),
            Color32::WHITE,
        ),
    }
}

/// A button with a 14 px icon before its label, `width` wide (or as wide as its content when
/// `None`) and [`size::DIALOG_BUTTON_H`] high. It is announced as a button named `label` and draws
/// the focus ring.
pub fn icon_label_button(
    ui: &mut egui::Ui,
    icon: super::icons::Icon,
    label: &str,
    width: Option<f32>,
    tone: IconButtonTone,
) -> egui::Response {
    const ICON: f32 = 14.0;
    let (fill, hover, stroke, fg) = icon_button_colors(palette(), tone);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(text::BODY), fg);
    let content = ICON + space::SM + galley.size().x;
    let w = width.unwrap_or(content + 2.0 * space::MD);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(w, size::DIALOG_BUTTON_H), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let r = CornerRadius::same(radius::CONTROL);
        let bg = if resp.hovered() || resp.is_pointer_button_down_on() {
            hover
        } else {
            fill
        };
        painter.rect(rect, r, bg, stroke, egui::StrokeKind::Inside);
        let left = rect.center().x - content / 2.0;
        super::icons::paint(
            painter,
            egui::Rect::from_center_size(
                egui::pos2(left + ICON / 2.0, rect.center().y),
                egui::vec2(ICON, ICON),
            ),
            icon,
            fg,
        );
        painter.galley(
            egui::pos2(
                left + ICON + space::SM,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
        paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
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

/// One round accent swatch of the Settings accent row. It is a radio-style control: focusable with
/// the keyboard, announced as `name` (selected or not), and marked by a ring plus a check so the
/// selection never relies on colour alone. "Follow Windows" carries an inner ring.
pub fn accent_swatch(
    ui: &mut egui::Ui,
    pref: AccentPref,
    selected: bool,
    name: &str,
) -> egui::Response {
    let p = palette();
    let side = size::ACCENT_SWATCH;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
    let resp = resp.on_hover_text(name);
    if ui.is_rect_visible(rect) {
        let fill = accent_preview(pref, current_mode());
        let c = rect.center();
        let r = side / 2.0 - 4.0;
        let painter = ui.painter();
        painter.circle_filled(c, if resp.hovered() { r + 1.0 } else { r }, fill);
        painter.circle_stroke(c, r, Stroke::new(1.0, p.border_strong));
        let mark = if contrast(Color32::WHITE, fill) >= contrast(Color32::BLACK, fill) {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        if pref == AccentPref::Windows {
            painter.circle_stroke(c, r * 0.5, Stroke::new(1.5, mark));
        }
        if selected {
            painter.circle_stroke(c, side / 2.0 - 1.0, Stroke::new(2.0, p.text));
            let tick = [
                c + egui::vec2(-r * 0.45, 0.0),
                c + egui::vec2(-r * 0.1, r * 0.4),
                c + egui::vec2(r * 0.5, -r * 0.35),
            ];
            painter.line(tick.to_vec(), Stroke::new(2.0, mark));
        }
    }
    paint_focus_ring(ui, &resp, size::ACCENT_SWATCH as u8 / 2);
    resp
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

/// Track fill, track border and knob colour of a [`toggle_switch`] (blueprint 5.6).
///
/// Off is a `bg_hover` track with a 1 px `border_strong` rim and a `border_strong` knob, so it
/// reads as a control on both themes; hovering it deepens the track to `bg_active`. On is the
/// solid `accent` (>= 3:1 on every surface for every accent, which `accent_fill` is not in dark)
/// with no rim and the `toggle_knob` knob, or `bg_app` where white would be under 3:1 on the
/// track. Disabled keeps the shape but drops to the faint knob.
pub fn toggle_colors(
    p: &Palette,
    on: bool,
    hovered: bool,
    enabled: bool,
) -> (Color32, Stroke, Color32) {
    if !enabled {
        let knob = p.text_faint;
        return if on {
            (p.bg_hover, Stroke::NONE, knob)
        } else {
            (p.bg_hover, Stroke::new(1.0, p.border), knob)
        };
    }
    if on {
        let knob = if contrast(p.toggle_knob, p.accent) >= 3.0 {
            p.toggle_knob
        } else {
            p.bg_app
        };
        (p.accent, Stroke::NONE, knob)
    } else {
        let fill = if hovered { p.bg_active } else { p.bg_hover };
        (fill, Stroke::new(1.0, p.border_strong), p.border_strong)
    }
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
        let (track_color, track_stroke, knob_color) =
            toggle_colors(p, how_on >= 0.5, resp.hovered(), ui.is_enabled());
        let track_r = rect.height() * 0.5;
        ui.painter().rect_filled(rect, track_r, track_color);
        if track_stroke != Stroke::NONE {
            ui.painter()
                .rect_stroke(rect, track_r, track_stroke, egui::StrokeKind::Inside);
        }
        let knob_r = (rect.height() - 6.0) * 0.5;
        let min_x = rect.left() + 3.0 + knob_r;
        let max_x = rect.right() - 3.0 - knob_r;
        let knob_x = egui::lerp(min_x..=max_x, how_on);
        ui.painter()
            .circle_filled(egui::pos2(knob_x, rect.center().y), knob_r, knob_color);
        paint_focus_ring(ui, &resp, radius::PILL);
    }
    resp
}

/// Muted group caption rendered above a [`settings_group`] card: 12.5 bold `text_muted`.
pub fn section_heading(ui: &mut egui::Ui, title: &str) {
    let p = palette();
    let (size, color) = section_heading_style(p);
    let resp = ui.label(RichText::new(title).font(font(size)).color(color).strong());
    mark_heading(ui.ctx(), resp.id, 2, title);
    ui.add_space(space::XS);
}

/// Tells assistive technology that the label `id` is a heading of `level` (1 is the page title).
pub fn mark_heading(ctx: &egui::Context, id: egui::Id, level: usize, title: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_level(level);
        node.set_label(title.to_owned());
    });
}

/// The size and colour of a [`section_heading`] in palette `p` (bold in both).
fn section_heading_style(p: &Palette) -> (f32, Color32) {
    (text::BODY_SM, p.text_muted)
}

/// The inner margin of a [`settings_group`] card: 16 at the sides. The blueprint puts the 12 px
/// vertical room on the rows; free content in a card (a button, a list) still needs a little
/// room from the edge, so the card keeps 6 and each row adds [`SETTINGS_ROW_PAD`].
pub const SETTINGS_GROUP_MARGIN: Margin = Margin::symmetric(16, 6);

/// The space above and below a [`settings_row`]; with [`SETTINGS_GROUP_MARGIN`] a row is 12 px
/// from the card edge.
pub const SETTINGS_ROW_PAD: f32 = space::S6;

/// The inner margin of a [`status_chip`]: 10 x 5, 26 high with a caption line.
pub const STATUS_CHIP_MARGIN: Margin = Margin::symmetric(10, 5);

/// The line height inside a [`status_chip`].
const STATUS_CHIP_LINE: f32 = 16.0;

/// The inner margin of an [`error_notice`].
pub const ERROR_NOTICE_MARGIN: Margin = Margin::symmetric(12, 10);

/// The corner radius of the focus ring round a dialog footer button: the button's own radius.
pub const DIALOG_ACTION_RING: u8 = radius::CONTROL;

/// A horizontal fade over `rect` from clear to `bg`, solid on the right when `solid_right`
/// (else on the left): the "more this way" edge of a clipped strip.
pub fn paint_edge_fade(painter: &egui::Painter, rect: egui::Rect, bg: Color32, solid_right: bool) {
    let (lc, rc) = if solid_right {
        (Color32::TRANSPARENT, bg)
    } else {
        (bg, Color32::TRANSPARENT)
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), lc);
    mesh.colored_vertex(rect.right_top(), rc);
    mesh.colored_vertex(rect.right_bottom(), rc);
    mesh.colored_vertex(rect.left_bottom(), lc);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Paints `color` over `rect`, fading to transparent toward the top (`solid_bottom`) or toward
/// the bottom: the scrims behind the fullscreen bars.
pub fn paint_vertical_fade(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: Color32,
    solid_bottom: bool,
) {
    let (tc, bc) = if solid_bottom {
        (Color32::TRANSPARENT, color)
    } else {
        (color, Color32::TRANSPARENT)
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), tc);
    mesh.colored_vertex(rect.right_top(), tc);
    mesh.colored_vertex(rect.right_bottom(), bc);
    mesh.colored_vertex(rect.left_bottom(), bc);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// The 3 px `accent` bar at the left of a selected list row (camera list, settings nav): 22
/// high, centred, 4 px in from the edge so the rounded corner never cuts it.
pub fn selected_row_bar(row: egui::Rect) -> egui::Rect {
    egui::Rect::from_center_size(
        egui::pos2(row.left() + 4.0 + 1.5, row.center().y),
        egui::vec2(3.0, 22.0),
    )
}

/// Rounded card surface grouping related rows inside settings and dialogs.
pub fn settings_group<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette();
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::MODAL)
        .inner_margin(SETTINGS_GROUP_MARGIN)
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

/// How a state reads at a glance: the colour of a [`status_dot`] or [`status_chip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    /// Working: green.
    Good,
    /// Coming up or backing off: amber.
    Warn,
    /// Failed: red.
    Bad,
    /// Off or not started: the `offline` grey.
    Idle,
}

impl StatusTone {
    /// The palette colour of the tone.
    pub fn color(self) -> Color32 {
        let p = palette();
        match self {
            Self::Good => p.online,
            Self::Warn => p.warning,
            Self::Bad => p.danger,
            Self::Idle => p.offline,
        }
    }
}

/// A filled dot 8 px across, in the colour of `tone`, laid out inline with text.
pub fn status_dot(ui: &mut egui::Ui, tone: StatusTone) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, tone.color());
    resp
}

/// A pill with a status dot and a short label (the state of a bridge, say).
pub fn status_chip(ui: &mut egui::Ui, tone: StatusTone, label: &str) -> egui::Response {
    let p = palette();
    egui::Frame::new()
        .fill(if tone == StatusTone::Bad {
            p.danger_bg
        } else {
            p.bg_input
        })
        .corner_radius(radius::PILL)
        .inner_margin(STATUS_CHIP_MARGIN)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            // A 16 px line, not the 28 px control row, so the chip is 26 high.
            ui.spacing_mut().interact_size.y = STATUS_CHIP_LINE;
            ui.horizontal(|ui| {
                status_dot(ui, tone);
                ui.label(
                    RichText::new(label)
                        .font(font(text::CAPTION))
                        .color(p.text_muted),
                );
            });
        })
        .response
}

/// A red notice box with `message` wrapped inside, for a failure the user can read and act on.
pub fn error_notice(ui: &mut egui::Ui, message: &str) {
    error_notice_label(ui, message);
}

/// [`error_notice`] that a screen reader announces as soon as it appears: the message is an
/// assertive live region with the alert role. For an error that follows a user action (sign-in),
/// where nothing else tells a screen-reader user that the action failed.
pub fn error_alert(ui: &mut egui::Ui, message: &str) -> egui::Response {
    let label = error_notice_label(ui, message);
    ui.ctx().accesskit_node_builder(label.id, |node| {
        node.set_role(egui::accesskit::Role::Alert);
        node.set_live(egui::accesskit::Live::Assertive);
    });
    label
}

/// Draws the notice box and returns the response of the message label inside it.
fn error_notice_label(ui: &mut egui::Ui, message: &str) -> egui::Response {
    let p = palette();
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(Stroke::new(1.0, p.danger))
        .corner_radius(radius::CONTROL)
        .inner_margin(ERROR_NOTICE_MARGIN)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(message)
                        .font(font(text::BODY_SM))
                        .color(p.text),
                )
                .wrap(),
            )
        })
        .inner
}

/// The label column of a settings row: the title and the optional muted subtitle. Both wrap at the
/// width of the column they are placed in.
fn row_label(ui: &mut egui::Ui, label: &str, subtitle: Option<&str>) {
    let p = palette();
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.label(RichText::new(label).font(font(text::BODY)).color(p.text));
    if let Some(sub) = subtitle {
        ui.label(
            RichText::new(sub)
                .font(font(text::CAPTION))
                .color(p.text_muted),
        );
    }
}

/// One row inside a [`settings_group`]: label (+ optional subtitle) on the left, control on the right.
///
/// The control takes the width it needs on the right and the label column gets what is left, so
/// the text wraps instead of running under the control. A control group that is itself too wide
/// to leave the label a readable column (several radios) belongs in [`settings_row_stacked`].
pub fn settings_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.add_space(SETTINGS_ROW_PAD);
    let out = ui
        .horizontal(|ui| {
            ui.set_min_height(30.0);
            // Right to left: the control is placed first, the label column fills what remains.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let out = control(ui);
                let width = ui.available_width().max(0.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(width);
                    row_label(ui, label, subtitle);
                });
                out
            })
            .inner
        })
        .inner;
    ui.add_space(SETTINGS_ROW_PAD);
    out
}

/// A settings row for a group of controls too wide to sit beside the label (several radios):
/// the label and subtitle on top, the controls below them, wrapping when the pane is narrow.
/// Unlike [`settings_row`] the controls read left to right, so add them in reading order.
pub fn settings_row_stacked<R>(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.add_space(SETTINGS_ROW_PAD);
    ui.vertical(|ui| row_label(ui, label, subtitle));
    ui.add_space(space::XS);
    let out = ui.horizontal_wrapped(control).inner;
    ui.add_space(SETTINGS_ROW_PAD);
    out
}

/// Width the label column of a [`settings_row_fit`] row needs to stay readable beside its control.
const ROW_LABEL_MIN_W: f32 = 150.0;

/// Width of a row of radio buttons with these labels, as `ui.radio` lays them out.
pub fn radios_width(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let style = ui.style();
    let font = egui::TextStyle::Button.resolve(style);
    let sp = &style.spacing;
    let text: f32 = labels
        .iter()
        .map(|l| {
            let g =
                ui.painter()
                    .layout_no_wrap((*l).to_owned(), font.clone(), egui::Color32::WHITE);
            sp.icon_width + sp.icon_spacing + g.size().x
        })
        .sum();
    text + sp.item_spacing.x * labels.len().saturating_sub(1) as f32
}

/// A row for a control that is wide but still fits beside its label on a roomy pane (radios):
/// right-aligned like [`settings_row`] when the label keeps [`ROW_LABEL_MIN_W`], otherwise
/// stacked like [`settings_row_stacked`]. `control_w` is the width the control needs and
/// `control(ui, reversed)` adds it: `reversed` is true in the right-to-left slot, where widgets
/// are added last-to-first.
pub fn settings_row_fit<R>(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    control_w: f32,
    control: impl FnOnce(&mut egui::Ui, bool) -> R,
) -> R {
    if ui.available_width() - control_w >= ROW_LABEL_MIN_W {
        settings_row(ui, label, subtitle, |ui| control(ui, true))
    } else {
        settings_row_stacked(ui, label, subtitle, |ui| control(ui, false))
    }
}

/// One grouped settings row with a pill [`toggle_switch`] on the right. The switch is named by
/// `label`; `subtitle` becomes its accessible description, so a screen reader reads both.
pub fn toggle_row(
    ui: &mut egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    checked: &mut bool,
) -> egui::Response {
    settings_row(ui, label, subtitle, |ui| {
        let resp = toggle_switch(ui, checked, label);
        if let Some(sub) = subtitle {
            ui.ctx()
                .accesskit_node_builder(resp.id, |node| node.set_description(sub));
        }
        resp
    })
}

/// One pill navigation item in the left rail of the Settings dialog (Hearth style).
pub fn nav_item(
    ui: &mut egui::Ui,
    icon: Option<super::icons::Icon>,
    label: &str,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let p = palette();
        let r = CornerRadius::same(radius::CONTROL);
        if selected {
            ui.painter().rect_filled(rect, r, p.accent_soft);
            ui.painter()
                .rect_filled(selected_row_bar(rect), 1, p.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, r, p.bg_active);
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
                egui::pos2(rect.left() + 20.0, rect.center().y),
                egui::vec2(16.0, 16.0),
            );
            super::icons::paint(ui.painter(), icon_rect, ic, icon_fg);
            rect.left() + 38.0
        } else {
            rect.left() + 12.0
        };
        let label_fg = if selected {
            p.accent
        } else if resp.hovered() {
            p.text
        } else {
            p.text_muted
        };
        // One line that ends in an ellipsis instead of running out of the pill (the Vietnamese
        // "Khởi động và cập nhật" is wider than the rail at the narrowest dialog).
        let max_w = (rect.right() - NAV_LABEL_PAD - text_x).max(0.0);
        let mut job =
            egui::text::LayoutJob::simple(label.to_owned(), font(text::BODY), label_fg, max_w);
        job.wrap.max_rows = 1;
        let galley = ui.painter().layout_job(job);
        let truncated = galley.rows.len() == 1 && galley.elided;
        let pos = egui::pos2(text_x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, label_fg);
        if truncated {
            return resp.on_hover_text(label);
        }
    }
    resp
}

/// Interactive Hearth pill chip (filter bars, selectable tags).
pub fn chip(
    ui: &mut egui::Ui,
    icon: Option<super::icons::Icon>,
    label: &str,
    active: bool,
) -> egui::Response {
    let p = palette();
    let fg = if active { p.accent } else { p.text };
    let font_id = font(text::BODY_SM);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let icon_w = if icon.is_some() { 14.0 + 5.0 } else { 0.0 };
    let pad_x = 11.0;
    let w = (pad_x * 2.0 + icon_w + galley.size().x).ceil();
    let h = 28.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    if ui.is_rect_visible(rect) {
        let r = CornerRadius::same(radius::PILL);
        let bg = if active {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_active
        } else {
            p.bg_rail
        };
        ui.painter().rect_filled(rect, r, bg);
        if !active {
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + pad_x;
        if let Some(ic) = icon {
            let ic_rect = egui::Rect::from_center_size(
                egui::pos2(x + 7.0, rect.center().y),
                egui::vec2(14.0, 14.0),
            );
            super::icons::paint(ui.painter(), ic_rect, ic, fg);
            x += 19.0;
        }
        let text_pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, fg);
        paint_focus_ring(ui, &resp, radius::PILL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Non-interactive Hearth pill badge (About status / credits, Recommended chip, preview chip).
pub fn static_chip(
    ui: &mut egui::Ui,
    icon: Option<super::icons::Icon>,
    label: &str,
    accent: bool,
) -> egui::Response {
    let p = palette();
    let fg = if accent { p.accent } else { p.text };
    let font_id = font(text::BODY_SM);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let icon_w = if icon.is_some() { 13.0 + 5.0 } else { 0.0 };
    let pad_x = 10.0;
    let w = (pad_x * 2.0 + icon_w + galley.size().x).ceil();
    let h = 26.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    if ui.is_rect_visible(rect) {
        let r = CornerRadius::same(radius::PILL);
        let bg = if accent { p.accent_soft } else { p.bg_rail };
        ui.painter().rect_filled(rect, r, bg);
        if !accent {
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + pad_x;
        if let Some(ic) = icon {
            let ic_rect = egui::Rect::from_center_size(
                egui::pos2(x + 6.5, rect.center().y),
                egui::vec2(13.0, 13.0),
            );
            super::icons::paint(ui.painter(), ic_rect, ic, fg);
            x += 18.0;
        }
        let text_pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, fg);
    }
    resp
}

/// Hearth button with an optional leading vector icon and consistent styling across Primary,
/// Secondary, Ghost (accent text + soft hover) and Danger variants.
pub fn icon_text_button(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    icon: Option<super::icons::Icon>,
    label: &str,
    small: bool,
    enabled: bool,
) -> egui::Response {
    let p = palette();
    let font_id = font_semibold(if small { text::BODY_SM } else { text::BODY });
    let h = if small {
        size::BUTTON_H_SM
    } else {
        size::DIALOG_BUTTON_H
    };
    let pad_x = if small { 10.0 } else { 14.0 };
    let ic_side = if small { 14.0 } else { 15.0 };
    let fg_base = match kind {
        ButtonKind::Primary => p.on_accent,
        ButtonKind::Secondary => p.text,
        ButtonKind::Ghost => p.accent,
        ButtonKind::Danger => p.danger,
        ButtonKind::DangerSolid => p.on_danger,
    };
    let fg = if enabled { fg_base } else { p.text_faint };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let icon_w = if icon.is_some() { ic_side + 6.0 } else { 0.0 };
    let w = (pad_x * 2.0 + icon_w + galley.size().x).ceil();
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let r = CornerRadius::same(radius::CONTROL);
        let (bg, stroke) = match kind {
            ButtonKind::Primary => {
                let fill = if !enabled {
                    p.bg_hover
                } else if resp.hovered() {
                    p.accent_fill_hover
                } else {
                    p.accent_fill
                };
                (fill, Stroke::NONE)
            }
            ButtonKind::Secondary => {
                let fill = if !enabled {
                    p.bg_rail
                } else if resp.is_pointer_button_down_on() {
                    p.bg_active
                } else if resp.hovered() {
                    p.bg_rail
                } else {
                    p.bg_active
                };
                (fill, Stroke::new(1.0, p.border))
            }
            ButtonKind::Ghost => {
                let fill = if enabled && resp.hovered() {
                    p.accent_soft
                } else {
                    p.transparent
                };
                (fill, Stroke::NONE)
            }
            ButtonKind::Danger => {
                let fill = if enabled && resp.hovered() {
                    p.danger_bg
                } else {
                    p.transparent
                };
                let edge = if enabled { p.danger } else { p.border };
                (fill, Stroke::new(1.0, edge))
            }
            ButtonKind::DangerSolid => {
                let fill = if !enabled { p.bg_hover } else { p.danger_fill };
                (fill, Stroke::NONE)
            }
        };
        ui.painter().rect_filled(rect, r, bg);
        if stroke != Stroke::NONE {
            ui.painter()
                .rect_stroke(rect, r, stroke, egui::StrokeKind::Inside);
        }
        let mut x = rect.left() + pad_x;
        if let Some(ic) = icon {
            let ic_rect = egui::Rect::from_center_size(
                egui::pos2(x + ic_side / 2.0, rect.center().y),
                egui::vec2(ic_side, ic_side),
            );
            super::icons::paint(ui.painter(), ic_rect, ic, fg);
            x += ic_side + 6.0;
        }
        let text_pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, fg);
        paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Measures the total width of a Hearth [`segmented_control`] for layout-fit decisions.
pub fn segmented_width(ui: &egui::Ui, options: &[(Option<super::icons::Icon>, &str)]) -> f32 {
    let font_id = font(text::BODY_SM);
    let inner: f32 = options
        .iter()
        .map(|(ic, lbl)| {
            let g = ui
                .painter()
                .layout_no_wrap((*lbl).to_owned(), font_id.clone(), Color32::WHITE);
            let ic_w = if ic.is_some() { 13.0 + 5.0 } else { 0.0 };
            (22.0 + ic_w + g.size().x).ceil()
        })
        .sum();
    let gaps = 2.0 * options.len().saturating_sub(1) as f32;
    inner + gaps + 6.0
}

/// Hearth segmented radio control: rounded `bg_rail` pill container with a raised `bg_panel`
/// active segment. Always lays segments left-to-right so Tab order equals reading order.
///
/// The segments sit in an unnamed radio group; prefer [`segmented_control_named`] where the row
/// has a label.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: Option<T>,
    options: &[(T, Option<super::icons::Icon>, &str)],
) -> Option<T> {
    segmented_control_in_group(ui, id, None, current, options)
}

/// [`segmented_control`] whose radio group is named `name` (the row label, e.g. "At startup"), so
/// a screen reader announces the choice as "<name>, radio group" with the segments inside it.
pub fn segmented_control_named<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    current: Option<T>,
    options: &[(T, Option<super::icons::Icon>, &str)],
) -> Option<T> {
    segmented_control_in_group(ui, id, Some(name), current, options)
}

fn segmented_control_in_group<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: Option<&str>,
    current: Option<T>,
    options: &[(T, Option<super::icons::Icon>, &str)],
) -> Option<T> {
    let p = palette();
    let mut picked = None;
    let total_w = segmented_width(
        ui,
        &options
            .iter()
            .map(|(_, ic, lbl)| (*ic, *lbl))
            .collect::<Vec<_>>(),
    );
    ui.push_id(id, |ui| {
        // The group node is the accessibility parent of the segments (Role::RadioButton).
        let mut group = egui::UiBuilder::new().accessibility_role(egui::Role::RadioGroup);
        if let Some(name) = name {
            group = group.accessibility_label(name);
        }
        ui.scope_builder(group, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(total_w, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    egui::Frame::new()
                        .fill(p.bg_rail)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(radius::CONTROL)
                        .inner_margin(Margin::same(2))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let font_id = font(text::BODY_SM);
                            for &(val, icon, label) in options {
                                let active = current == Some(val);
                                let fg = if active { p.text } else { p.text_muted };
                                let galley = ui.painter().layout_no_wrap(
                                    label.to_owned(),
                                    font_id.clone(),
                                    fg,
                                );
                                let ic_w = if icon.is_some() { 13.0 + 5.0 } else { 0.0 };
                                let w = (22.0 + ic_w + galley.size().x).ceil();
                                let (rect, resp) = ui
                                    .allocate_exact_size(egui::vec2(w, 28.0), egui::Sense::click());
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::RadioButton,
                                        ui.is_enabled(),
                                        active,
                                        label,
                                    )
                                });
                                if ui.is_rect_visible(rect) {
                                    let seg_r =
                                        CornerRadius::same(radius::CONTROL.saturating_sub(2));
                                    if active {
                                        ui.painter().rect_filled(rect, seg_r, p.bg_panel);
                                        ui.painter().rect_stroke(
                                            rect,
                                            seg_r,
                                            Stroke::new(1.0, p.border),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if resp.hovered() && ui.is_enabled() {
                                        ui.painter().rect_filled(rect, seg_r, p.bg_active);
                                    }
                                    let mut x = rect.left() + 11.0;
                                    if let Some(ic) = icon {
                                        let ic_rect = egui::Rect::from_center_size(
                                            egui::pos2(x + 6.5, rect.center().y),
                                            egui::vec2(13.0, 13.0),
                                        );
                                        super::icons::paint(ui.painter(), ic_rect, ic, fg);
                                        x += 18.0;
                                    }
                                    let text_pos =
                                        egui::pos2(x, rect.center().y - galley.size().y / 2.0);
                                    ui.painter().galley(text_pos, galley, fg);
                                    paint_focus_ring(ui, &resp, radius::CONTROL.saturating_sub(2));
                                }
                                if resp.clicked() && !active {
                                    picked = Some(val);
                                }
                            }
                        });
                },
            );
        });
    });
    picked
}

/// Hearth labelled accent swatch (30 px circle + outer selection ring + short caption below).
/// Keyboard-focusable and named for screen readers; selection uses both an outer ring and a check
/// mark so it never relies on colour alone.
pub fn accent_swatch_labeled(
    ui: &mut egui::Ui,
    pref: AccentPref,
    selected: bool,
    short_label: &str,
    full_name: &str,
) -> egui::Response {
    let p = palette();
    let font_id = font(text::CAPTION);
    let label_fg = if selected { p.text } else { p.text_muted };
    let galley = ui
        .painter()
        .layout_no_wrap(short_label.to_owned(), font_id, label_fg);
    let circle_box = 36.0;
    let w = galley.size().x.max(circle_box).ceil();
    let h = circle_box + 4.0 + galley.size().y;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, full_name)
    });
    let resp = resp.on_hover_text(full_name);
    if ui.is_rect_visible(rect) {
        let fill = accent_preview(pref, current_mode());
        let c = egui::pos2(rect.center().x, rect.top() + circle_box / 2.0);
        let r = 14.0;
        let painter = ui.painter();
        if selected {
            painter.circle_stroke(c, r + 3.0, Stroke::new(2.0, fill));
            painter.circle_stroke(c, r + 1.0, Stroke::new(2.0, p.bg_panel));
        }
        painter.circle_filled(c, if resp.hovered() { r + 0.8 } else { r }, fill);
        painter.circle_stroke(c, r, Stroke::new(1.0, p.border_strong));
        let mark = if contrast(Color32::WHITE, fill) >= contrast(Color32::BLACK, fill) {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        if pref == AccentPref::Windows {
            painter.circle_stroke(c, r * 0.48, Stroke::new(1.5, mark));
        }
        if selected {
            let tick = [
                c + egui::vec2(-r * 0.36, 0.0),
                c + egui::vec2(-r * 0.08, r * 0.30),
                c + egui::vec2(r * 0.40, -r * 0.28),
            ];
            painter.line(tick.to_vec(), Stroke::new(2.0, mark));
        }
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.top() + circle_box + 3.0,
        );
        painter.galley(text_pos, galley, label_fg);
        paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Live Hearth accent preview box shown beneath the swatches in Settings > Appearance:
/// mini living-room tile with a 3 px accent ring, Selected chip, active toggle switch, and muted
/// caption. It has no buttons: a lookalike Save or Cancel would read as a pending change.
pub fn accent_preview_box(ui: &mut egui::Ui, selected_label: &str, note: &str) {
    let p = palette();
    egui::Frame::new()
        .fill(p.bg_rail)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::CONTROL)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
                // Mini tile with 3 px accent selection ring.
                let (tile_rect, _) =
                    ui.allocate_exact_size(egui::vec2(88.0, 50.0), egui::Sense::hover());
                let painter = ui.painter();
                let tr = CornerRadius::same(radius::TILE);
                painter.rect_filled(tile_rect, tr, p.preview_wall);
                let floor = egui::Rect::from_min_max(
                    egui::pos2(
                        tile_rect.left(),
                        tile_rect.top() + tile_rect.height() * 0.66,
                    ),
                    tile_rect.max,
                );
                painter.rect_filled(
                    floor,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: radius::TILE,
                        se: radius::TILE,
                    },
                    p.preview_floor,
                );
                let sofa = egui::Rect::from_min_max(
                    egui::pos2(tile_rect.left() + 14.0, tile_rect.top() + 20.0),
                    egui::pos2(tile_rect.right() - 22.0, tile_rect.top() + 38.0),
                );
                painter.rect_filled(sofa, 4.0, p.preview_sofa);
                painter.rect_stroke(
                    tile_rect,
                    tr,
                    Stroke::new(3.0, p.accent),
                    egui::StrokeKind::Inside,
                );

                // Selected chip and ON switch.
                static_chip(ui, Some(super::icons::Icon::Check), selected_label, true);
                let (sw_rect, _) = ui.allocate_exact_size(
                    egui::vec2(size::TOGGLE_W, size::TOGGLE_H),
                    egui::Sense::hover(),
                );
                let sw_r = sw_rect.height() * 0.5;
                ui.painter().rect_filled(sw_rect, sw_r, p.accent_fill);
                let knob_r = (sw_rect.height() - 6.0) * 0.5;
                ui.painter().circle_filled(
                    egui::pos2(sw_rect.right() - 3.0 - knob_r, sw_rect.center().y),
                    knob_r,
                    p.on_accent,
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(note)
                    .font(font(text::CAPTION))
                    .color(p.text_muted),
            );
        });
}

/// Monospace keycap badge (used in Settings > Gamepad mapping grid).
pub fn kbd_cap(ui: &mut egui::Ui, text: &str, min_w: f32) -> egui::Response {
    let p = palette();
    let font_id = FontId::new(text::CAPTION, FontFamily::Monospace);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font_id, p.text);
    let w = (galley.size().x + 14.0).max(min_w).ceil();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let r = CornerRadius::same(radius::MD);
        ui.painter().rect_filled(rect, r, p.bg_active);
        ui.painter().rect_stroke(
            rect,
            r,
            Stroke::new(1.0, p.border),
            egui::StrokeKind::Inside,
        );
        let pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(pos, galley, p.text);
    }
    resp
}

/// Space kept free between a rail label and the right edge of its pill.
const NAV_LABEL_PAD: f32 = 8.0;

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

/// The look a footer button gets. A disabled primary is drawn as a neutral secondary: egui only
/// fades the accent fill, which on a red accent reads as a danger button that cannot be pressed.
pub fn shown_kind(kind: ButtonKind, enabled: bool) -> ButtonKind {
    if enabled || kind != ButtonKind::Primary {
        kind
    } else {
        ButtonKind::Secondary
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
    let font = font_semibold(text::BODY);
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
            let kind = shown_kind(act.kind, act.enabled);
            let btn = button(kind, act.label)
                .min_size(egui::vec2(size::DIALOG_BUTTON_MIN_W, size::DIALOG_BUTTON_H));
            let mut resp = add_kind(ui, kind, btn, act.enabled);
            if let Some(tip) = act.disabled_tip {
                resp = resp.on_disabled_hover_text(tip);
            }
            if focus_primary && !focused_any && act.kind == ButtonKind::Primary && act.enabled {
                focus_if(ui, &resp, true);
                focused_any = true;
            }
            paint_focus_ring(ui, &resp, DIALOG_ACTION_RING);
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

/// The toast surface: `bg_raised` in dark, `bg_panel` in light (blueprint 6.6).
pub fn toast_surface() -> Color32 {
    let p = palette();
    match current_mode() {
        ThemeMode::Dark => p.bg_raised,
        ThemeMode::Light => p.bg_panel,
    }
}

/// The E1 shadow (blueprint 4.3) under a toast: [0, 6], blur 18, the palette's popup shadow colour.
pub fn toast_shadow() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: palette().popup_shadow,
    }
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// The 600 weight of the blueprint (buttons, field labels): Segoe UI Semibold when
/// [`crate::i18n::install_fonts`] found it, the regular face otherwise.
pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(crate::i18n::SEMIBOLD_FAMILY.into()))
}

/// Installs both Dark and Light styles into `ctx`. Call once at startup, after the fonts.
pub fn install(ctx: &egui::Context) {
    apply_styles(ctx);
    mark_accent_applied();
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
            FontId::new(text::MONO, FontFamily::Monospace),
        ),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(space::SM, space::SM);
    s.button_padding = egui::vec2(14.0, 7.0);
    s.interact_size = egui::vec2(40.0, size::BUTTON_H_SM);
    s.window_margin = Margin::same(space::S20 as i8);
    s.menu_margin = Margin::same(space::XS as i8 + 2);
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
    v.menu_corner_radius = CornerRadius::same(radius::POPUP);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 28,
        spread: 0,
        color: p.window_shadow,
    };
    // E1 (blueprint 4.3): menus, combo lists and tooltips. Dialogs are OS windows and paint no
    // egui shadow, so nothing needs E2 here.
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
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

    // Pressed is one step deeper than hover (`bg_active`), not the border colour.
    w.active.bg_fill = p.bg_active;
    w.active.weak_bg_fill = p.bg_active;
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

/// The colours of Google's "Sign in with Google" button: (fill, border, text), from Google's
/// branding rules for the light and the dark theme. Only that button may use them.
pub fn google_button_colors(mode: ThemeMode) -> (Color32, Color32, Color32) {
    match mode {
        ThemeMode::Light => (
            Color32::from_rgb(0xFF, 0xFF, 0xFF),
            Color32::from_rgb(0x74, 0x77, 0x75),
            Color32::from_rgb(0x1F, 0x1F, 0x1F),
        ),
        ThemeMode::Dark => (
            Color32::from_rgb(0x13, 0x13, 0x14),
            Color32::from_rgb(0x8E, 0x91, 0x8F),
            Color32::from_rgb(0xE3, 0xE3, 0xE3),
        ),
    }
}

/// The four colours of Google's "G": blue, green, yellow, red.
pub const GOOGLE_G: [Color32; 4] = [
    Color32::from_rgb(0x42, 0x85, 0xF4),
    Color32::from_rgb(0x34, 0xA8, 0x53),
    Color32::from_rgb(0xFB, 0xBC, 0x05),
    Color32::from_rgb(0xEA, 0x43, 0x35),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_google_button_follows_the_brand_colours_in_both_themes() {
        let (fill, border, ink) = google_button_colors(ThemeMode::Light);
        assert_eq!(fill, Color32::WHITE);
        assert_eq!(border, Color32::from_rgb(0x74, 0x77, 0x75));
        assert_eq!(ink, Color32::from_rgb(0x1F, 0x1F, 0x1F));
        let (fill, border, ink) = google_button_colors(ThemeMode::Dark);
        assert_eq!(fill, Color32::from_rgb(0x13, 0x13, 0x14));
        assert_eq!(border, Color32::from_rgb(0x8E, 0x91, 0x8F));
        assert_eq!(ink, Color32::from_rgb(0xE3, 0xE3, 0xE3));
        // The text stays readable on the button.
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let (fill, _, ink) = google_button_colors(mode);
            assert!(contrast(ink, fill) >= 4.5);
        }
    }

    #[test]
    fn the_cream_icon_button_raises_on_the_panel_and_darkens_on_hover() {
        for pal in [&LIGHT, &DARK] {
            let (fill, hover, stroke, fg) = icon_button_colors(pal, IconButtonTone::Cream);
            assert_eq!(fill, pal.bg_active);
            assert_eq!(hover, pal.bg_hover);
            assert_ne!(fill, hover, "hover shows");
            assert_eq!(stroke.color, pal.border);
            assert_eq!(fg, pal.text);
            // On dark video the label stays white whatever the theme.
            let (_, _, _, fg) = icon_button_colors(pal, IconButtonTone::OnDark);
            assert_eq!(fg, Color32::WHITE);
        }
    }

    const ALL_PALETTES: [(&str, ThemeMode, &Palette); 2] = [
        ("dark", ThemeMode::Dark, &DARK),
        ("light", ThemeMode::Light, &LIGHT),
    ];

    /// The owner's report (0.5.5): the Eco leaf was drawn in the app accent (blue). Eco is a
    /// "good, saving" state, so it has its own green tokens that never follow the accent.
    #[test]
    fn eco_is_green_and_reads_on_its_tint_in_both_palettes() {
        for (name, _, p) in ALL_PALETTES {
            assert_eq!(p.eco, p.success, "{name}: eco is the success green");
            assert!(
                p.eco.g() > p.eco.r() && p.eco.g() > p.eco.b(),
                "{name}: eco {:?} is green",
                p.eco
            );
            assert_ne!(
                p.eco_soft, p.accent_soft,
                "{name}: eco tint is not the accent tint"
            );
            assert!(
                contrast(p.eco, p.eco_soft) >= 3.0,
                "{name}: eco on eco_soft = {:.2}",
                contrast(p.eco, p.eco_soft)
            );
            assert!(
                contrast(p.eco, p.bg_panel) >= 3.0,
                "{name}: eco on the toolbar"
            );
        }
        // Every accent choice changes the accent tokens only, never the eco ones, so Eco stays
        // green even with the Green or Teal accent.
        for (mode, base) in [(ThemeMode::Dark, &DARK), (ThemeMode::Light, &LIGHT)] {
            assert_ne!(
                base.eco, base.accent,
                "{mode:?}: eco is not the default accent"
            );
            for pref in AccentPref::ALL {
                let Some(seed) = accent_seed(pref, Some([0, 120, 215])) else {
                    continue;
                };
                let p = derived_palette(mode, seed, base);
                assert_eq!(p.eco, base.eco, "{mode:?} {pref:?}: eco");
                assert_eq!(p.eco_soft, base.eco_soft, "{mode:?} {pref:?}: eco_soft");
                assert_eq!(
                    p.eco_soft_hover, base.eco_soft_hover,
                    "{mode:?} {pref:?}: eco_soft_hover"
                );
            }
        }
    }

    /// Hovering the Eco leaf while it is on shows a stronger tint, and the leaf still reads.
    #[test]
    fn the_eco_tint_has_a_stronger_hover_step_that_still_carries_the_leaf() {
        let panel = |p: &Palette, t: f32| mix(p.bg_panel, p.eco, t);
        for (name, mode, p) in ALL_PALETTES {
            let (rest, hover) = match mode {
                ThemeMode::Dark => (0.16, 0.24),
                ThemeMode::Light => (0.12, 0.18),
            };
            assert_eq!(p.eco_soft, panel(p, rest), "{name}: eco_soft");
            assert_eq!(p.eco_soft_hover, panel(p, hover), "{name}: eco_soft_hover");
            assert!(
                contrast(p.eco, p.eco_soft_hover) >= 3.0,
                "{name}: eco on eco_soft_hover = {:.2}",
                contrast(p.eco, p.eco_soft_hover)
            );
        }
    }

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
            assert!(
                contrast(p.info, p.info_bg) >= 4.5,
                "{name}: info on info_bg"
            );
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
                contrast(p.on_danger, p.danger_fill) >= 4.5,
                "{name} danger_fill"
            );
            assert!(
                contrast(p.on_danger, p.danger_fill_hover) >= 4.5,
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
    fn a_disabled_primary_is_drawn_neutral() {
        assert_eq!(shown_kind(ButtonKind::Primary, true), ButtonKind::Primary);
        assert_eq!(
            shown_kind(ButtonKind::Primary, false),
            ButtonKind::Secondary
        );
        for k in [ButtonKind::Secondary, ButtonKind::Ghost, ButtonKind::Danger] {
            assert_eq!(shown_kind(k, false), k);
        }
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

    /// The Hearth neutrals and state colours of the approved mockup (`docs/design/redesign`).
    #[test]
    fn hearth_tokens_exist_for_both_themes_and_match_the_mockup() {
        let hex = |c: Color32| format!("{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
        let light = [
            (LIGHT.bg_app, "F6F3EE"),
            (LIGHT.bg_panel, "FFFFFF"),
            (LIGHT.bg_rail, "EFEBE4"),
            (LIGHT.bg_active, "E5E0D6"),
            (LIGHT.border, "E2DDD3"),
            (LIGHT.border_strong, "837C70"),
            (LIGHT.text, "1F1D1A"),
            (LIGHT.text_muted, "58534A"),
            (LIGHT.text_faint, "665F55"),
            (LIGHT.online, "0E6844"),
            (LIGHT.warning, "865000"),
            (LIGHT.danger, "AE2A2A"),
            (LIGHT.offline, "515C6B"),
        ];
        let dark = [
            (DARK.bg_app, "141517"),
            (DARK.bg_panel, "1C1E21"),
            (DARK.bg_rail, "25282C"),
            (DARK.bg_active, "383D44"),
            (DARK.border, "2F3338"),
            (DARK.border_strong, "7E8590"),
            (DARK.text, "ECEAE6"),
            (DARK.text_muted, "B4B1AA"),
            (DARK.text_faint, "9C998F"),
            (DARK.online, "3DD68C"),
            (DARK.warning, "F5B544"),
            (DARK.danger, "F27B7B"),
            (DARK.offline, "9AA3B1"),
        ];
        for (c, want) in light.into_iter().chain(dark) {
            assert_eq!(hex(c), want);
        }
        assert_eq!(
            [size::RAIL_W, size::LIST_W, size::TILE_GAP],
            [64.0, 260.0, 6.0]
        );
        assert_eq!([radius::TILE, radius::POPUP, radius::MODAL], [12, 16, 16]);
        assert_eq!(
            [
                text::CAPTION,
                text::BODY_SM,
                text::BODY,
                text::TITLE,
                text::HEADING,
                text::DISPLAY
            ],
            [11.5, 12.5, 14.0, 16.0, 20.0, 26.0]
        );
    }

    #[test]
    fn state_colours_and_accent_soft_pass_contrast_on_the_hearth_surfaces() {
        for (name, mode, p) in ALL_PALETTES {
            let soft = accent_soft(p.accent, p.bg_panel, mode);
            assert_eq!(soft, p.accent_soft, "{name}: the const matches the formula");
            for bg in [
                p.bg_app,
                p.bg_panel,
                p.bg_rail,
                p.bg_raised,
                p.bg_card,
                soft,
            ] {
                for (what, c) in [
                    ("ok", p.online),
                    ("warn", p.warning),
                    ("bad", p.danger),
                    ("off", p.offline),
                ] {
                    assert!(
                        contrast(c, bg) >= 4.5,
                        "{name}: {what} on {bg:?} = {:.2}",
                        contrast(c, bg)
                    );
                }
                assert!(contrast(p.text_muted, bg) >= 4.5, "{name}: text2 on {bg:?}");
            }
            assert!(contrast(p.border_strong, p.bg_panel) >= 3.0, "{name}: line");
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
            ButtonKind::DangerSolid,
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
    #[test]
    fn accent_swatch_is_named_focusable_and_keyboard_activatable() {
        use egui::output::OutputEvent;

        let ctx = egui::Context::default();
        install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 60.0));
        let events = std::cell::RefCell::new(Vec::new());
        let clicked = std::cell::Cell::new(false);
        let frame = |input_events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: input_events,
                    ..Default::default()
                },
                |ui| {
                    ui.horizontal(|ui| {
                        accent_swatch(ui, AccentPref::Blue, true, "Blue");
                        clicked.set(
                            clicked.get()
                                | accent_swatch(ui, AccentPref::Teal, false, "Teal").clicked(),
                        );
                    });
                },
            );
            out.textures_delta.clear();
            events.borrow_mut().extend(out.platform_output.events);
        };
        frame(Vec::new());
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        // Tab twice: the first swatch, then the second one.
        for _ in 0..2 {
            frame(vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)]);
            frame(Vec::new());
        }
        let focused: Vec<_> = events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                OutputEvent::FocusGained(info) => Some((info.role, info.label.clone())),
                _ => None,
            })
            .collect();
        assert!(
            focused.contains(&(egui::Role::RadioButton, Some("Teal".to_owned()))),
            "the Teal swatch never took keyboard focus: {focused:?}"
        );
        assert!(!clicked.get());
        frame(vec![
            key(egui::Key::Enter, true),
            key(egui::Key::Enter, false),
        ]);
        frame(Vec::new());
        assert!(
            clicked.get(),
            "Enter on the focused swatch did not activate it"
        );
    }

    #[test]
    fn blueprint_control_sizes() {
        assert_eq!(size::DIALOG_BUTTON_H, 34.0);
        assert_eq!(size::BUTTON_H_SM, 28.0);
        assert_eq!(size::INPUT_H, 36.0);
        assert_eq!(size::INPUT_H_SM, 28.0);
        assert_eq!((size::TOGGLE_W, size::TOGGLE_H), (40.0, 22.0));
        assert_eq!(size::POPUP_HEADER_H, 52.0);
        assert_eq!(size::POPUP_FOOTER_H, 58.0);
        assert_eq!(space::S20, 20.0);
        // Footer = 12 + button + 12.
        assert_eq!(2.0 * 12.0 + size::DIALOG_BUTTON_H, size::POPUP_FOOTER_H);
    }

    #[test]
    fn toggle_off_state_is_a_visible_control_on_both_themes() {
        for p in [&DARK, &LIGHT] {
            let (fill, stroke, knob) = toggle_colors(p, false, false, true);
            assert_eq!(fill, p.bg_hover);
            assert_eq!(stroke, Stroke::new(1.0, p.border_strong));
            assert_eq!(knob, p.border_strong);
            // Rim and knob must clear 3:1 against the track (WCAG 1.4.11).
            assert!(contrast(p.border_strong, p.bg_hover) >= 3.0);
            let (hover_fill, _, _) = toggle_colors(p, false, true, true);
            assert_eq!(hover_fill, p.bg_active);
            let (on_fill, on_stroke, on_knob) = toggle_colors(p, true, false, true);
            assert_eq!(on_fill, p.accent);
            assert_eq!(on_stroke, Stroke::NONE);
            // The knob is white where that clears 3:1 on the track, the app background otherwise.
            assert!(contrast(on_knob, on_fill) >= 3.0);
        }
    }

    #[test]
    fn danger_is_an_outline_and_danger_solid_is_filled() {
        let p = &DARK;
        assert_eq!(button_stroke_width(ButtonKind::Danger), 1.0);
        assert_eq!(button_stroke_width(ButtonKind::DangerSolid), 0.0);
        assert!(contrast(p.danger_fill, p.on_danger) >= 4.5);
        assert!(contrast(p.danger, p.bg_raised) >= 4.5);
    }

    #[test]
    fn ghost_and_danger_outline_wash_on_hover_never_bg_active() {
        for p in [&DARK, &LIGHT] {
            let (rest, hover, press) = weak_fills(p, ButtonKind::Ghost).unwrap();
            assert_eq!(
                (rest, hover, press),
                (p.transparent, p.accent_soft, p.accent_soft)
            );
            let (rest, hover, press) = weak_fills(p, ButtonKind::Danger).unwrap();
            assert_eq!(
                (rest, hover, press),
                (p.transparent, p.danger_bg, p.danger_bg)
            );
            // The other kinds keep egui's own fills (their explicit `.fill()` is constant).
            assert!(weak_fills(p, ButtonKind::Primary).is_none());
            assert!(weak_fills(p, ButtonKind::Secondary).is_none());
            assert!(weak_fills(p, ButtonKind::DangerSolid).is_none());
        }
    }

    #[test]
    fn pressed_fill_is_bg_active() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let mut style = egui::Style::default();
            apply_palette(&mut style, mode);
            let p = palette_for(mode);
            assert_eq!(style.visuals.widgets.active.bg_fill, p.bg_active);
            assert_eq!(style.visuals.widgets.active.weak_bg_fill, p.bg_active);
            assert_eq!(style.spacing.button_padding, egui::vec2(14.0, 7.0));
        }
    }

    #[test]
    fn menus_and_tooltips_use_the_light_e1_shadow() {
        let mut style = egui::Style::default();
        apply_palette(&mut style, ThemeMode::Dark);
        let sh = style.visuals.popup_shadow;
        assert_eq!((sh.offset, sh.blur), ([0, 6], 18));
        assert_eq!(sh.color.a(), 90);
        apply_palette(&mut style, ThemeMode::Light);
        assert_eq!(style.visuals.popup_shadow.color.a(), 36);
    }

    /// Runs `add` once in a 600 x 400 screen and returns what it gave back.
    fn in_ui<R>(add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut add = Some(add);
        let mut out = None;
        run_headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                ..Default::default()
            },
            |ui| {
                if let Some(f) = add.take() {
                    out = Some(f(ui));
                }
            },
        );
        out.expect("the frame ran")
    }

    #[test]
    fn section_headings_are_body_sm_in_text_muted() {
        for p in [&LIGHT, &DARK] {
            assert_eq!(section_heading_style(p), (text::BODY_SM, p.text_muted));
        }
    }

    #[test]
    fn the_idle_status_tone_uses_the_offline_grey() {
        assert_eq!(StatusTone::Idle.color(), palette().offline);
        assert_ne!(StatusTone::Idle.color(), palette().text_faint);
    }

    #[test]
    fn a_status_chip_pads_10_by_5_round_its_line() {
        assert_eq!(STATUS_CHIP_MARGIN, Margin::symmetric(10, 5));
        let chip = in_ui(|ui| status_chip(ui, StatusTone::Good, "Running").rect);
        assert_eq!(chip.height(), 26.0, "{chip:?}");
    }

    #[test]
    fn an_error_notice_pads_12_by_10() {
        assert_eq!(ERROR_NOTICE_MARGIN, Margin::symmetric(12, 10));
        let (outer, line) = in_ui(|ui| {
            let line = ui.fonts_mut(|f| f.row_height(&font(text::BODY_SM)));
            let outer = ui.scope(|ui| error_notice(ui, "Failed")).response.rect;
            (outer, line)
        });
        // One line, 10 above and below, inside a 1 px border.
        assert!(
            (outer.height() - (line + 20.0 + 2.0)).abs() < 0.5,
            "notice {} high for a {line} line",
            outer.height()
        );
    }

    #[test]
    fn a_settings_row_sits_12_from_the_card_edge() {
        assert_eq!(SETTINGS_GROUP_MARGIN, Margin::symmetric(16, 6));
        let (card, start, end) = in_ui(|ui| {
            let mut start = egui::Pos2::ZERO;
            let mut end = egui::Pos2::ZERO;
            let card = ui
                .scope(|ui| {
                    settings_group(ui, |ui| {
                        start = ui.cursor().min;
                        settings_row(ui, "Label", None, |ui| ui.label("x"));
                        end = ui.cursor().min;
                    });
                })
                .response
                .rect;
            (card, start, end)
        });
        // Inside the 1 px border: the card's 6 plus the row's own 6 make the blueprint's 12.
        assert_eq!(start.y - card.top(), 1.0 + 6.0);
        assert_eq!(start.x - card.left(), 1.0 + 16.0);
        assert_eq!(SETTINGS_ROW_PAD + 6.0, 12.0);
        assert!(end.y - start.y >= 2.0 * SETTINGS_ROW_PAD + 30.0);
    }

    #[test]
    fn the_selected_row_bar_is_3_by_22_centred_4_in() {
        for h in [38.0, 46.0, 60.0] {
            let row = egui::Rect::from_min_size(egui::pos2(10.0, 100.0), egui::vec2(240.0, h));
            let bar = selected_row_bar(row);
            assert_eq!(bar.size(), egui::vec2(3.0, 22.0));
            assert_eq!(bar.left(), row.left() + 4.0);
            assert_eq!(bar.center().y, row.center().y);
            assert!(row.contains_rect(bar));
        }
    }

    #[test]
    fn dialog_footer_focus_rings_follow_the_control_radius() {
        assert_eq!(DIALOG_ACTION_RING, radius::CONTROL);
    }
}
