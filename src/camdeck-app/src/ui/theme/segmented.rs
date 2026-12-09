//! The segmented radio control (`Light | Dark | Auto`) and its keyboard behaviour.
//!
//! The group is always named, so a screen reader announces "<name>, radio group". Left / Right
//! (and Up / Down) move the selection to the neighbouring segment and wrap round, Home / End jump
//! to the first / last one, as in the WAI-ARIA radio-group pattern.

use eframe::egui::{self, Color32, CornerRadius, Key, Margin, Stroke};

use super::{font, paint_focus_ring, palette, radius, text};
use crate::ui::icons::{self, Icon};

/// One option: the value it stands for, an optional icon and its label.
pub type Segment<'a, T> = (T, Option<Icon>, &'a str);

/// Height of the whole control, and of one segment inside its 2 px frame.
const CONTROL_H: f32 = 34.0;
const SEGMENT_H: f32 = 28.0;

/// Measures the total width of a [`segmented_control_named`] for layout-fit decisions.
pub fn segmented_width(ui: &egui::Ui, options: &[(Option<Icon>, &str)]) -> f32 {
    let font_id = font(text::BODY_SM);
    let inner: f32 = options
        .iter()
        .map(|(ic, lbl)| {
            let g = ui
                .painter()
                .layout_no_wrap((*lbl).to_owned(), font_id.clone(), Color32::WHITE);
            (22.0 + icon_w(*ic) + g.size().x).ceil()
        })
        .sum();
    let gaps = 2.0 * options.len().saturating_sub(1) as f32;
    inner + gaps + 6.0
}

fn icon_w(icon: Option<Icon>) -> f32 {
    if icon.is_some() { 13.0 + 5.0 } else { 0.0 }
}

/// Hearth segmented radio control: rounded `bg_rail` pill container with a raised `bg_panel`
/// active segment. Always lays segments left-to-right so Tab order equals reading order.
///
/// `name` (the row label, e.g. "At startup") names the radio group for screen readers; there is
/// no unnamed variant on purpose. Returns the newly picked value, from a click or an arrow key.
pub fn segmented_control_named<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    current: Option<T>,
    options: &[Segment<'_, T>],
) -> Option<T> {
    let total_w = segmented_width(
        ui,
        &options
            .iter()
            .map(|(_, ic, lbl)| (*ic, *lbl))
            .collect::<Vec<_>>(),
    );
    let mut picked = None;
    ui.push_id(id, |ui| {
        // The group node is the accessibility parent of the segments (Role::RadioButton).
        let group = egui::UiBuilder::new()
            .accessibility_role(egui::Role::RadioGroup)
            .accessibility_label(name);
        ui.scope_builder(group, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(total_w, CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    egui::Frame::new()
                        .fill(palette().bg_rail)
                        .stroke(Stroke::new(1.0, palette().border))
                        .corner_radius(radius::CONTROL)
                        .inner_margin(Margin::same(2))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            picked = segments(ui, current, options);
                        });
                },
            );
        });
    });
    picked
}

/// Draws the segments and returns the value picked by a click or by an arrow key on the focused one.
fn segments<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: Option<T>,
    options: &[Segment<'_, T>],
) -> Option<T> {
    let mut picked = None;
    let mut ids = Vec::with_capacity(options.len());
    let mut focused = None;
    for (i, &(val, icon, label)) in options.iter().enumerate() {
        let active = current == Some(val);
        let resp = segment(ui, active, icon, label);
        if resp.clicked() && !active {
            picked = Some(val);
        }
        if resp.has_focus() {
            focused = Some(i);
            // The arrows act on the group, so egui must not also move the focus by itself.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
        }
        ids.push(resp.id);
    }
    let target = focused.and_then(|from| {
        let key = ui.input_mut(pressed_navigation_key)?;
        moved_index(from, options.len(), key)
    });
    if let Some(to) = target {
        ui.memory_mut(|m| m.request_focus(ids[to]));
        if current != Some(options[to].0) {
            picked = Some(options[to].0);
        }
    }
    picked
}

/// The first plain arrow / Home / End key pressed this frame, consumed so nothing else reacts
/// to it. A key held with Shift, Alt or Ctrl is left alone: `consume_key` would also take it,
/// as it ignores Shift and Alt when matching.
fn pressed_navigation_key(input: &mut egui::InputState) -> Option<Key> {
    const KEYS: [Key; 6] = [
        Key::ArrowLeft,
        Key::ArrowUp,
        Key::ArrowRight,
        Key::ArrowDown,
        Key::Home,
        Key::End,
    ];
    let mut found = None;
    input.events.retain(|event| match event {
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if found.is_none() && modifiers.is_none() && KEYS.contains(key) => {
            found = Some(*key);
            false
        }
        _ => true,
    });
    found
}

/// The segment `key` moves to from `from` among `len`: the previous / next one (wrapping round),
/// the first (Home) or the last (End). `None` for any other key or an empty control.
pub(super) fn moved_index(from: usize, len: usize, key: Key) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match key {
        Key::ArrowLeft | Key::ArrowUp => Some(from.checked_sub(1).unwrap_or(last)),
        Key::ArrowRight | Key::ArrowDown => Some(if from >= last { 0 } else { from + 1 }),
        Key::Home => Some(0),
        Key::End => Some(last),
        _ => None,
    }
}

/// Allocates and paints one segment; the response is its focusable, clickable radio button.
fn segment(ui: &mut egui::Ui, active: bool, icon: Option<Icon>, label: &str) -> egui::Response {
    let p = palette();
    let fg = if active { p.text } else { p.text_muted };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(text::BODY_SM), fg);
    let w = (22.0 + icon_w(icon) + galley.size().x).ceil();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, SEGMENT_H), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), active, label)
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let seg_r = CornerRadius::same(radius::CONTROL.saturating_sub(2));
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
        icons::paint(ui.painter(), ic_rect, ic, fg);
        x += 18.0;
    }
    let text_pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, fg);
    paint_focus_ring(ui, &resp, radius::CONTROL.saturating_sub(2));
    resp
}

#[cfg(test)]
mod tests;
