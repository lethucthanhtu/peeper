//! The strip with local area suggestions (never applied silently).

use camdeck_config::areas::AreaSuggestion;
use camdeck_core::ids::DeviceId;
use eframe::egui::{self, CornerRadius, RichText, Stroke, accesskit::Role};

use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, space, text};

pub(super) fn show_suggestions_strip(
    ui: &mut egui::Ui,
    suggestions: &[AreaSuggestion],
    label_of: &impl Fn(&DeviceId) -> String,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    egui::Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(radius::CONTROL))
        .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(i18n::t(Key::AreasSuggestionsTitle))
                    .font(theme::font_semibold(text::BODY_SM))
                    .color(pal.text),
            );
            ui.add_space(space::XS);
            for (idx, s) in suggestions.iter().enumerate() {
                if idx > 0 {
                    theme::settings_divider(ui);
                }
                let cams = s
                    .cameras
                    .iter()
                    .map(label_of)
                    .collect::<Vec<_>>()
                    .join(", ");
                let reason = i18n::areas_suggestion_reason(s.reason);
                let summary = format!("{} · {reason} · {cams}", s.name);
                let ignore_a11y = i18n::areas_ignore_a11y(&s.name);
                let accept_a11y = i18n::areas_accept_a11y(&s.name);
                ui.push_id(("map2d.sugg", &s.name), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        ui.label(
                            RichText::new(&summary)
                                .font(theme::font(text::BODY_SM))
                                .color(pal.text_muted),
                        );
                        let ignore = theme::add_button(
                            ui,
                            ButtonKind::Ghost,
                            i18n::t(Key::AreasIgnore),
                            true,
                        );
                        set_a11y(ui, &ignore, Role::Button, &ignore_a11y, None);
                        mem.focus_if(&MapFocus::SuggestionIgnore(s.name.clone()), &ignore);
                        if ignore.clicked() {
                            mem.dismissed_suggestions.insert(s.name.to_lowercase());
                            let next = after(suggestions, idx, MapFocus::SuggestionIgnore);
                            mem.schedule_focus(ui.ctx(), next);
                        }
                        let accept = theme::add_button(
                            ui,
                            ButtonKind::Secondary,
                            i18n::t(Key::AreasAccept),
                            true,
                        );
                        set_a11y(ui, &accept, Role::Button, &accept_a11y, None);
                        mem.focus_if(&MapFocus::SuggestionAccept(s.name.clone()), &accept);
                        if accept.clicked() {
                            let next = after(suggestions, idx, MapFocus::SuggestionAccept);
                            mem.schedule_focus(ui.ctx(), next);
                            msgs.push(Msg::AcceptAreaSuggestion {
                                name: s.name.clone(),
                                cameras: s.cameras.clone(),
                            });
                        }
                    });
                });
            }
        });
}

/// Where the focus goes once suggestion `idx` leaves the strip: the same button of the next
/// suggestion, else of the one before, else the New area button.
fn after(
    suggestions: &[AreaSuggestion],
    idx: usize,
    button: impl Fn(String) -> MapFocus,
) -> MapFocus {
    suggestions
        .get(idx + 1)
        .or_else(|| idx.checked_sub(1).and_then(|p| suggestions.get(p)))
        .map_or(MapFocus::NewAreaButton, |other| button(other.name.clone()))
}
