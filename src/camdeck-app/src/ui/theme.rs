//! Owner: V2 UI. Design tokens of the dark theme and the one call that applies them.
//!
//! Every colour, spacing step, radius and text size of the UI comes from here, so the
//! screens never pick their own. See `docs/design/ui-redesign.md` for the rationale.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke};

/// Colour tokens. Graphite neutrals with one blue accent; status colours only for status.
pub mod color {
    use super::Color32;

    /// Window background behind the grid.
    pub const BG_APP: Color32 = Color32::from_rgb(14, 16, 19);
    /// Toolbar and sidebar.
    pub const BG_PANEL: Color32 = Color32::from_rgb(21, 24, 28);
    /// Dialogs, popups, cards.
    pub const BG_RAISED: Color32 = Color32::from_rgb(28, 32, 38);
    /// Inputs and wells inside raised surfaces.
    pub const BG_INPUT: Color32 = Color32::from_rgb(12, 14, 17);
    /// A tile with no picture.
    pub const BG_TILE: Color32 = Color32::from_rgb(9, 10, 12);
    /// Hovered row / button.
    pub const BG_HOVER: Color32 = Color32::from_rgb(38, 43, 51);
    /// Pressed / selected row.
    pub const BG_ACTIVE: Color32 = Color32::from_rgb(46, 53, 63);

    pub const BORDER: Color32 = Color32::from_rgb(42, 47, 54);
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(64, 72, 83);

    /// Primary text: 15.9:1 on `BG_APP`.
    pub const TEXT: Color32 = Color32::from_rgb(230, 232, 235);
    /// Secondary text: 7.6:1 on `BG_PANEL`.
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(163, 170, 179);
    /// Hints and placeholders: 4.8:1 on `BG_RAISED`.
    pub const TEXT_FAINT: Color32 = Color32::from_rgb(132, 140, 150);

    /// Accent for strokes, focus rings, selected tile, links.
    pub const ACCENT: Color32 = Color32::from_rgb(91, 155, 255);
    /// Accent fill behind white text (primary buttons): 4.6:1 with white.
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(40, 104, 214);
    pub const ACCENT_FILL_HOVER: Color32 = Color32::from_rgb(33, 92, 196);
    pub const ON_ACCENT: Color32 = Color32::WHITE;

    pub const ONLINE: Color32 = Color32::from_rgb(61, 214, 140);
    pub const WARNING: Color32 = Color32::from_rgb(245, 181, 68);
    pub const DANGER: Color32 = Color32::from_rgb(240, 106, 106);
    pub const OFFLINE: Color32 = Color32::from_rgb(107, 114, 128);

    /// Banner fills: tinted, dark enough for `TEXT` at 4.5:1 or more.
    pub const INFO_BG: Color32 = Color32::from_rgb(22, 44, 78);
    pub const WARNING_BG: Color32 = Color32::from_rgb(66, 48, 12);
    pub const DANGER_BG: Color32 = Color32::from_rgb(74, 24, 26);

    /// Scrim under text drawn on video.
    pub const SCRIM: Color32 = Color32::from_black_alpha(176);
    /// Light scrim at the top edge of a tile (name bar).
    pub const SCRIM_SOFT: Color32 = Color32::from_black_alpha(140);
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
    pub const LG: u8 = 10;
}

/// Type scale, in points (Segoe UI).
pub mod text {
    pub const CAPTION: f32 = 11.5;
    pub const BODY: f32 = 13.5;
    pub const TITLE: f32 = 15.0;
    pub const HEADING: f32 = 18.0;
    pub const DISPLAY: f32 = 22.0;
}

/// Fixed sizes of the chrome.
pub mod size {
    /// Height of the top toolbar.
    pub const TOOLBAR_H: f32 = 44.0;
    /// Width of the camera sidebar when open.
    pub const SIDEBAR_W: f32 = 232.0;
    /// Square icon button; meets the 24 px minimum target with room to spare.
    pub const ICON_BUTTON: f32 = 30.0;
    /// Height of the name bar at the top of a tile.
    pub const TILE_BAR_H: f32 = 30.0;
    /// Gap between tiles.
    pub const TILE_GAP: f32 = 4.0;
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Applies the tokens to every egui style. Call once at startup, after the fonts.
pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(apply);
}

/// The token values written into one egui [`egui::Style`].
pub fn apply(style: &mut egui::Style) {
    use egui::TextStyle;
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

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = color::BG_APP;
    v.window_fill = color::BG_RAISED;
    v.window_stroke = Stroke::new(1.0, color::BORDER);
    v.window_corner_radius = CornerRadius::same(radius::LG);
    v.menu_corner_radius = CornerRadius::same(radius::MD);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    v.extreme_bg_color = color::BG_INPUT;
    v.text_edit_bg_color = Some(color::BG_INPUT);
    v.faint_bg_color = color::BG_PANEL;
    v.code_bg_color = color::BG_INPUT;
    v.hyperlink_color = color::ACCENT;
    v.warn_fg_color = color::WARNING;
    v.error_fg_color = color::DANGER;
    v.selection.bg_fill = color::ACCENT_FILL;
    v.selection.stroke = Stroke::new(1.0, color::ON_ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, color::ACCENT);
    v.striped = false;

    let r = CornerRadius::same(radius::MD);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = color::BG_RAISED;
    w.noninteractive.weak_bg_fill = color::BG_RAISED;
    w.noninteractive.bg_stroke = Stroke::new(1.0, color::BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, color::TEXT_MUTED);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = color::BG_HOVER;
    w.inactive.weak_bg_fill = color::BG_HOVER;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = color::BG_ACTIVE;
    w.hovered.weak_bg_fill = color::BG_ACTIVE;
    w.hovered.bg_stroke = Stroke::new(1.0, color::BORDER_STRONG);
    w.hovered.fg_stroke = Stroke::new(1.5, color::TEXT);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = color::BORDER_STRONG;
    w.active.weak_bg_fill = color::BORDER_STRONG;
    w.active.bg_stroke = Stroke::new(1.0, color::ACCENT);
    w.active.fg_stroke = Stroke::new(1.5, color::TEXT);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.bg_fill = color::BG_ACTIVE;
    w.open.weak_bg_fill = color::BG_ACTIVE;
    w.open.bg_stroke = Stroke::new(1.0, color::BORDER_STRONG);
    w.open.fg_stroke = Stroke::new(1.0, color::TEXT);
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
    use super::color::*;
    use super::*;

    #[test]
    fn text_tokens_meet_wcag_aa_on_their_surfaces() {
        for bg in [BG_APP, BG_PANEL, BG_RAISED, BG_INPUT, BG_HOVER] {
            assert!(contrast(TEXT, bg) >= 7.0, "TEXT on {bg:?}");
            assert!(contrast(TEXT_MUTED, bg) >= 4.5, "TEXT_MUTED on {bg:?}");
        }
        for bg in [BG_APP, BG_PANEL, BG_RAISED, BG_INPUT] {
            assert!(contrast(TEXT_FAINT, bg) >= 4.5, "TEXT_FAINT on {bg:?}");
        }
        for bg in [INFO_BG, WARNING_BG, DANGER_BG] {
            assert!(contrast(TEXT, bg) >= 4.5, "banner {bg:?}");
        }
    }

    #[test]
    fn accent_fill_carries_white_text() {
        assert!(contrast(ON_ACCENT, ACCENT_FILL) >= 4.5);
        assert!(contrast(ON_ACCENT, ACCENT_FILL_HOVER) >= 4.5);
    }

    #[test]
    fn status_and_focus_colours_are_visible_on_panels() {
        // Non-text UI components need 3:1 (WCAG 1.4.11).
        for c in [ACCENT, ONLINE, WARNING, DANGER] {
            assert!(contrast(c, BG_PANEL) >= 3.0, "{c:?}");
            assert!(contrast(c, BG_TILE) >= 3.0, "{c:?}");
        }
    }

    #[test]
    fn contrast_of_black_and_white_is_21() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    }
}
