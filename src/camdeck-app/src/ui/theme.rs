//! Owner: V2 UI. Design tokens of the dark theme and the one call that applies them.
//!
//! Every colour, spacing step, radius and text size of the UI comes from here, so the
//! screens never pick their own. See `docs/design/ui-redesign.md` for the rationale.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Shadow, Stroke,
};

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
    pub const SUCCESS: Color32 = ONLINE;
    pub const WARNING: Color32 = Color32::from_rgb(245, 181, 68);
    pub const DANGER: Color32 = Color32::from_rgb(240, 106, 106);
    pub const ERROR: Color32 = DANGER;
    pub const RECORDING: Color32 = DANGER;
    /// Danger fill behind white text (destructive buttons): 6.1:1 with white.
    pub const DANGER_FILL: Color32 = Color32::from_rgb(184, 42, 46);
    pub const DANGER_FILL_HOVER: Color32 = Color32::from_rgb(160, 34, 38);
    pub const OFFLINE: Color32 = Color32::from_rgb(107, 114, 128);

    /// Banner fills: tinted, dark enough for `TEXT` at 4.5:1 or more.
    pub const INFO_BG: Color32 = Color32::from_rgb(22, 44, 78);
    pub const WARNING_BG: Color32 = Color32::from_rgb(66, 48, 12);
    pub const DANGER_BG: Color32 = Color32::from_rgb(74, 24, 26);
    pub const RECORDING_BG: Color32 = DANGER_BG;

    /// Fully transparent fill.
    pub const TRANSPARENT: Color32 = Color32::TRANSPARENT;
    /// Full white / un-tinted texture tint.
    pub const WHITE: Color32 = Color32::WHITE;
    pub const IMAGE_TINT: Color32 = Color32::WHITE;

    /// Scrim under text drawn on video.
    pub const SCRIM: Color32 = Color32::from_black_alpha(176);
    /// Light scrim at the top edge of a tile (name bar).
    pub const SCRIM_SOFT: Color32 = Color32::from_black_alpha(140);

    /// Circular PTZ pad outer stroke.
    pub const PAD_STROKE: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);
    /// Circular PTZ pad center dead-zone dot.
    pub const PAD_DOT: Color32 = Color32::from_rgba_premultiplied(70, 70, 70, 70);

    /// Source badge backgrounds on tile header.
    pub const BADGE_LAN_BG: Color32 = Color32::from_rgba_premultiplied(28, 28, 28, 28);
    pub const BADGE_CLOUD_BG: Color32 = Color32::from_rgba_premultiplied(21, 36, 60, 60);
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

pub mod size {
    pub const TOOLBAR_H: f32 = 44.0;
    pub const SIDEBAR_W: f32 = 232.0;
    /// Square icon button; meets the 24 px minimum target with room to spare.
    pub const ICON_BUTTON: f32 = 30.0;
    pub const DIALOG_BUTTON_H: f32 = 30.0;
    pub const DIALOG_BUTTON_MIN_W: f32 = 72.0;
    pub const TILE_BAR_H: f32 = 30.0;
    pub const TILE_GAP: f32 = 4.0;
}

/// Visual role of a button across dialogs and panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

/// Border width [`button`] draws for `kind` in every state.
fn button_stroke_width(kind: ButtonKind) -> f32 {
    match kind {
        ButtonKind::Secondary => 1.0,
        ButtonKind::Primary | ButtonKind::Danger => 0.0,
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
        ui.add_enabled(enabled, btn)
    })
    .inner
}

/// Builds a themed button with consistent height, radius and WCAG AA contrast.
/// Add it with [`add_kind`] (or [`add_button`]) so hovering does not resize it.
pub fn button(kind: ButtonKind, label: &str) -> egui::Button<'_> {
    match kind {
        ButtonKind::Primary => {
            egui::Button::new(RichText::new(label).color(color::ON_ACCENT).strong())
                .fill(color::ACCENT_FILL)
                .stroke(Stroke::NONE)
                .corner_radius(radius::MD)
                .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H))
        }
        ButtonKind::Secondary => egui::Button::new(RichText::new(label).color(color::TEXT))
            .fill(color::BG_HOVER)
            .stroke(Stroke::new(1.0, color::BORDER_STRONG))
            .corner_radius(radius::MD)
            .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H)),
        ButtonKind::Danger => {
            egui::Button::new(RichText::new(label).color(color::ON_ACCENT).strong())
                .fill(color::DANGER_FILL)
                .stroke(Stroke::NONE)
                .corner_radius(radius::MD)
                .min_size(egui::vec2(0.0, size::DIALOG_BUTTON_H))
        }
    }
}

/// Paints a 2 px accent focus ring around `resp` when it holds keyboard focus.
pub fn paint_focus_ring(ui: &egui::Ui, resp: &egui::Response, r: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            resp.rect,
            CornerRadius::same(r),
            Stroke::new(2.0, color::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
}

/// Adds a themed button (`Primary`, `Secondary` or `Danger`) with a visible focus ring.
pub fn add_button(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let resp = add_kind(ui, kind, button(kind, label), enabled);
    paint_focus_ring(ui, &resp, radius::MD);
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
        .layout_no_wrap(label.to_owned(), font, color::TEXT);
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
    v.weak_text_color = Some(color::TEXT_FAINT);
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
    w.active.bg_stroke = Stroke::new(2.0, color::ACCENT);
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
        assert!(contrast(ON_ACCENT, DANGER_FILL) >= 4.5);
        assert!(contrast(ON_ACCENT, DANGER_FILL_HOVER) >= 4.5);
    }

    #[test]
    fn status_text_meets_wcag_aa_on_dialog_surfaces() {
        for bg in [BG_RAISED, BG_INPUT] {
            assert!(contrast(ONLINE, bg) >= 4.5, "ONLINE on {bg:?}");
            assert!(contrast(DANGER, bg) >= 4.5, "DANGER on {bg:?}");
        }
    }

    #[test]
    fn applied_style_uses_aa_weak_text_and_accent_focus_stroke() {
        let mut style = egui::Style::default();
        apply(&mut style);
        let weak = style.visuals.weak_text_color();
        assert_eq!(weak, TEXT_FAINT);
        assert!(contrast(weak, BG_RAISED) >= 4.5);
        assert_eq!(style.visuals.widgets.active.bg_stroke.color, ACCENT);
        assert!(style.visuals.widgets.active.bg_stroke.width >= 2.0);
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
    fn status_and_focus_colours_are_visible_on_panels() {
        // Non-text UI components need 3:1 (WCAG 1.4.11).
        for c in [ACCENT, ONLINE, WARNING, DANGER] {
            assert!(contrast(c, BG_PANEL) >= 3.0, "{c:?}");
            assert!(contrast(c, BG_TILE) >= 3.0, "{c:?}");
        }
    }

    #[test]
    fn text_and_status_tokens_meet_wcag_aa_on_app_and_tile_backgrounds() {
        for bg in [BG_APP, BG_TILE, BG_PANEL, BG_RAISED] {
            assert!(contrast(TEXT, bg) >= 4.5, "TEXT on {bg:?}");
            assert!(contrast(TEXT_MUTED, bg) >= 4.5, "TEXT_MUTED on {bg:?}");
            assert!(contrast(TEXT_FAINT, bg) >= 4.5, "TEXT_FAINT on {bg:?}");
            assert!(contrast(ERROR, bg) >= 4.5, "ERROR on {bg:?}");
            assert!(contrast(WARNING, bg) >= 4.5, "WARNING on {bg:?}");
            assert!(contrast(SUCCESS, bg) >= 4.5, "SUCCESS on {bg:?}");
            assert!(contrast(RECORDING, bg) >= 4.5, "RECORDING on {bg:?}");
        }
        assert!(
            contrast(RECORDING, RECORDING_BG) >= 4.5,
            "RECORDING on RECORDING_BG"
        );
        assert!(contrast(ERROR, DANGER_BG) >= 4.5, "ERROR on DANGER_BG");
    }

    #[test]
    fn no_color_literals_in_ui_outside_theme() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let ui_dir = manifest_dir.join("src").join("ui");
        let mut violations = Vec::new();

        // ui/bridges.rs and ui/record.rs are allow-listed because they are maintained by concurrent workers.
        let allow_list = ["theme.rs", "bridges.rs", "record.rs"];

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
}
