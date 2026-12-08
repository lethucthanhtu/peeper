//! Settings > Areas page (ADR-0060): create, rename, delete, assign/reorder cameras, and accept
//! or ignore pure name-based area suggestions.
//!
//! Layout and accessibility rules (UI DNA §3.7, §6; WCAG 2.1.1, 2.4.3, 2.4.7, 2.5.3, 2.5.8,
//! 4.1.2, 4.1.3):
//! - All colours, sizes, spacing, radii and fonts come from `theme` tokens (zero literals).
//! - Visual order matches keyboard Tab order (left-to-right, top-to-bottom).
//! - Inline rename, inline delete confirmation and the inline camera-assignment tray consume
//!   `Esc` so cancelling them never closes the Settings dialog, and return focus to their trigger
//!   control (or to the New area input after an area is deleted).
//! - Delete confirmation focuses Cancel first (safe Enter default) and marks the question as a
//!   polite live region. Validation errors use an assertive live region.
//! - Linked twin cameras appear once as their canonical camera.

use std::collections::{HashMap, HashSet};

use camdeck_config::areas::{AreaSuggestion, MAX_AREA_NAME_CHARS, clean_area_name};
use camdeck_core::ids::DeviceId;
use eframe::egui::accesskit::Live;
use eframe::egui::{self, Align, Layout, Modifiers, RichText};

use crate::camera_label::camera_labels_for;
use crate::i18n::{self, Key};
use crate::state::{AppState, AreaSummary, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ButtonKind, size, space, text};

/// Transient UI state for Settings > Areas. Lives on `SettingsState` and clears when leaving the
/// tab or reopening Settings.
#[derive(Debug, Default)]
pub struct AreaPanel {
    /// Draft name in the "New area" input.
    pub new_name: String,
    /// Inline validation error for the "New area" input.
    pub new_error: Option<NameError>,
    /// Area currently being renamed inline, if any.
    pub renaming: Option<RenameState>,
    /// Area awaiting inline delete confirmation, if any.
    pub confirm_delete: Option<DeleteConfirm>,
    /// Area whose inline "Add cameras" tray is open, if any.
    pub assigning: Option<String>,
    /// Suggestion names (lowercased) ignored by the user in this Settings session.
    pub dismissed_suggestions: HashSet<String>,
    /// One-shot focus restoration active on the current frame.
    focus_target: Option<FocusTarget>,
    /// Focus target scheduled by an interaction in the current frame; promoted to `focus_target`
    /// on the next frame so it never competes with the triggering pointer/key release.
    next_focus: Option<FocusTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Duplicate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameState {
    pub area_id: String,
    pub draft: String,
    pub error: Option<NameError>,
    pub focus_input: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteConfirm {
    pub area_id: String,
    pub focus_cancel: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FocusTarget {
    NewInput,
    Assign(String),
    AreaByNameAssign(String),
    Rename(String),
    Delete(String),
    SuggestionIgnore(String),
    SuggestionAccept(String),
    CameraRemove { area_id: String, camera: DeviceId },
    AssignCandidate { area_id: String, camera: DeviceId },
    AssignDone(String),
}

impl AreaPanel {
    /// Clears transient inline modes (rename, delete confirmation, assign tray, errors) when
    /// switching away from Areas or reopening Settings.
    pub fn clear(&mut self) {
        self.new_error = None;
        self.renaming = None;
        self.confirm_delete = None;
        self.assigning = None;
        self.focus_target = None;
        self.next_focus = None;
    }

    fn schedule_focus(&mut self, ctx: &egui::Context, target: FocusTarget) {
        self.next_focus = Some(target);
        ctx.request_repaint();
    }

    fn has_pending_inline(&self) -> bool {
        self.renaming.is_some() || self.confirm_delete.is_some() || self.assigning.is_some()
    }

    fn cancel_inline(&mut self) {
        if let Some(ren) = self.renaming.take() {
            self.focus_target = Some(FocusTarget::Rename(ren.area_id));
        } else if let Some(del) = self.confirm_delete.take() {
            self.focus_target = Some(FocusTarget::Delete(del.area_id));
        } else if let Some(area_id) = self.assigning.take() {
            self.focus_target = Some(FocusTarget::Assign(area_id));
        }
    }
}

fn take_escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape))
}

fn live(ui: &egui::Ui, resp: &egui::Response, mode: Live) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(mode);
    });
}

fn set_a11y_label(ui: &egui::Ui, resp: &egui::Response, label: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_label(label.to_owned());
    });
}

fn set_a11y_description(ui: &egui::Ui, resp: &egui::Response, desc: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(desc.to_owned());
    });
}

/// Renders a row with a left label block and a right-side LTR action cluster when wide enough,
/// stacking cleanly on narrow dialogs (`MIN_W = 540`) while keeping visual == Tab order.
fn row_with_actions(
    ui: &mut egui::Ui,
    control_w: f32,
    label: impl FnOnce(&mut egui::Ui),
    actions: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    let gap = space::SM;
    let side_by_side = avail >= control_w + gap + 120.0;
    ui.add_space(space::S6);
    if side_by_side {
        let left_w = (avail - control_w - gap).max(120.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 0.0),
                Layout::top_down(Align::Min),
                label,
            );
            ui.allocate_ui_with_layout(
                egui::vec2(control_w, 0.0),
                Layout::left_to_right(Align::Center),
                actions,
            );
        });
    } else {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S6;
            label(ui);
            ui.horizontal_wrapped(actions);
        });
    }
    ui.add_space(space::S6);
}

fn name_error_text(err: NameError) -> &'static str {
    match err {
        NameError::Empty => i18n::t(Key::AreasNameEmpty),
        NameError::Duplicate => i18n::t(Key::AreasNameDuplicate),
    }
}

fn validate_area_name(
    state: &AppState,
    raw: &str,
    ignore_id: Option<&str>,
) -> Result<String, NameError> {
    let Some(clean) = clean_area_name(raw) else {
        return Err(NameError::Empty);
    };
    if state.area_name_taken(&clean, ignore_id) {
        return Err(NameError::Duplicate);
    }
    Ok(clean)
}

pub fn show(ui: &mut egui::Ui, state: &AppState, panel: &mut AreaPanel) -> Vec<Msg> {
    let pal = theme::palette();
    let mut msgs = Vec::new();

    if let Some(target) = panel.next_focus.take() {
        panel.focus_target = Some(target);
    }

    // Drop stale inline state if the referenced area no longer exists before handling Esc,
    // so Escape never restores focus to a deleted area.
    let area_exists = |id: &str| state.areas().iter().any(|a| a.id == id);
    if panel
        .renaming
        .as_ref()
        .is_some_and(|r| !area_exists(&r.area_id))
    {
        panel.renaming = None;
    }
    if panel
        .confirm_delete
        .as_ref()
        .is_some_and(|d| !area_exists(&d.area_id))
    {
        panel.confirm_delete = None;
    }
    if panel
        .assigning
        .as_deref()
        .is_some_and(|id| !area_exists(id))
    {
        panel.assigning = None;
    }

    // Esc cancels any inline edit, delete confirmation or open assign tray without closing the
    // Settings dialog, and restores focus to the trigger control.
    if panel.has_pending_inline() && take_escape(ui.ctx()) {
        panel.cancel_inline();
    }

    // Disambiguated display labels for all canonical cameras (linked twins collapsed to one).
    let canonical = state.canonical_cameras();
    let labels_vec = camera_labels_for(state, &canonical);
    let cam_labels: HashMap<DeviceId, String> = canonical.iter().cloned().zip(labels_vec).collect();
    let label_of = |id: &DeviceId| -> String {
        cam_labels
            .get(id)
            .cloned()
            .unwrap_or_else(|| state.display_name(id))
    };

    ui.label(
        RichText::new(i18n::t(Key::AreasIntro))
            .font(theme::font(text::BODY_SM))
            .color(pal.text_muted),
    );
    ui.add_space(space::MD);

    // 0. 2D sketch map entry card (ADR-0060 addendum)
    theme::settings_group(ui, |ui| {
        row_with_actions(
            ui,
            136.0,
            |ui| {
                ui.label(
                    RichText::new(i18n::t(Key::MapTitle))
                        .font(theme::font_semibold(text::BODY))
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(i18n::t(Key::AreasOpenMapHint))
                        .font(theme::font(text::BODY_SM))
                        .color(pal.text_muted),
                );
            },
            |ui| {
                if theme::add_button(
                    ui,
                    ButtonKind::Secondary,
                    i18n::t(Key::AreasOpenMap),
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::OpenMap);
                }
            },
        );
    });
    ui.add_space(space::MD);

    // 1. Create area card
    create_area_card(ui, state, panel, &mut msgs);

    // 2. Suggested areas card (pure camera-name suggestions; shown only when active)
    let suggestions: Vec<AreaSuggestion> = state
        .area_suggestions()
        .into_iter()
        .filter(|s| !panel.dismissed_suggestions.contains(&s.name.to_lowercase()))
        .collect();
    if !suggestions.is_empty() {
        ui.add_space(space::MD);
        suggestions_card(ui, &suggestions, &label_of, panel, &mut msgs);
    }

    // 3. Existing areas (one settings_group card per area, or a calm empty-state card)
    ui.add_space(space::MD);
    theme::section_heading(ui, i18n::t(Key::AreasListTitle));

    let summaries = state.area_groups();
    if summaries.is_empty() {
        theme::settings_group(ui, |ui| {
            ui.add_space(space::S6);
            let msg = if canonical.is_empty() {
                i18n::t(Key::AreasNoCamerasYet)
            } else {
                i18n::t(Key::AreasEmpty)
            };
            ui.label(
                RichText::new(msg)
                    .font(theme::font(text::BODY_SM))
                    .color(pal.text_muted),
            );
            ui.add_space(space::S6);
        });
    } else {
        for (idx, summary) in summaries.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::MD);
            }
            ui.push_id(&summary.id, |ui| {
                area_card(ui, state, summary, &canonical, &label_of, panel, &mut msgs);
            });
        }
    }

    // 4. Unassigned cameras overview (helps see which cameras still have no area)
    let unassigned = state.unassigned_cameras();
    if !unassigned.is_empty() {
        ui.add_space(space::MD);
        unassigned_card(ui, &unassigned, &label_of);
    }

    // Drop any unconsumed one-shot focus target so a missing control cannot steal focus later.
    panel.focus_target = None;

    msgs
}

fn create_area_card(
    ui: &mut egui::Ui,
    state: &AppState,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    theme::settings_group(ui, |ui| {
        ui.add_space(space::S6);
        let lbl = ui.label(
            RichText::new(i18n::t(Key::AreasNewLabel))
                .font(theme::font_semibold(text::BODY))
                .color(pal.text),
        );
        ui.add_space(space::XS);

        let edit = ui.add(
            egui::TextEdit::singleline(&mut panel.new_name)
                .id_salt("camdeck.areas.new_name")
                .hint_text(i18n::t(Key::AreasNewPlaceholder))
                .char_limit(MAX_AREA_NAME_CHARS)
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(120.0, size::INPUT_H)),
        );
        let edit = edit.labelled_by(lbl.id);
        if panel.focus_target == Some(FocusTarget::NewInput) {
            panel.focus_target = None;
            edit.request_focus();
        }
        if edit.changed() {
            panel.new_error = None;
        }
        let submitted = theme::text_edit_enter(ui, &edit);

        let validation = validate_area_name(state, &panel.new_name, None);
        let can_create = validation.is_ok();

        if let Some(err) = panel.new_error {
            ui.add_space(space::XS);
            let err_resp = ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S6;
                icons::glyph(ui, Icon::Warning, 14.0, pal.danger);
                ui.label(
                    RichText::new(name_error_text(err))
                        .font(theme::font(text::BODY_SM))
                        .color(pal.danger),
                )
            });
            live(ui, &err_resp.inner, Live::Assertive);
        }

        ui.add_space(space::SM);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            // Disabled Primary renders as neutral Secondary per UI DNA §3.3.
            let kind = if can_create {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let btn = theme::add_button(ui, kind, i18n::t(Key::AreasCreate), can_create);
            let disabled_tip = match validation {
                Err(NameError::Empty) => i18n::t(Key::AreasCreateEmptyTip),
                Err(NameError::Duplicate) => i18n::t(Key::AreasNameDuplicate),
                Ok(_) => "",
            };
            let btn = if !can_create {
                btn.on_disabled_hover_text(disabled_tip)
            } else {
                btn
            };
            if btn.clicked() || submitted {
                match validate_area_name(state, &panel.new_name, None) {
                    Ok(clean) => {
                        panel.new_name.clear();
                        panel.new_error = None;
                        panel.dismissed_suggestions.remove(&clean.to_lowercase());
                        msgs.push(Msg::CreateArea { name: clean });
                    }
                    Err(err) => {
                        panel.new_error = Some(err);
                    }
                }
            }
        });
        ui.add_space(space::S6);
    });
}

fn suggestions_card(
    ui: &mut egui::Ui,
    suggestions: &[AreaSuggestion],
    label_of: &impl Fn(&DeviceId) -> String,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    theme::section_heading(ui, i18n::t(Key::AreasSuggestionsTitle));
    ui.label(
        RichText::new(i18n::t(Key::AreasSuggestionsHint))
            .font(theme::font(text::BODY_SM))
            .color(pal.text_muted),
    );
    ui.add_space(space::XS);

    theme::settings_group(ui, |ui| {
        for (idx, s) in suggestions.iter().enumerate() {
            if idx > 0 {
                theme::settings_divider(ui);
            }
            let cam_list = s
                .cameras
                .iter()
                .map(label_of)
                .collect::<Vec<_>>()
                .join(", ");
            let reason = i18n::areas_suggestion_reason(s.reason);
            let detail = format!("{reason} · {cam_list}");
            let ignore_a11y = i18n::areas_ignore_a11y(&s.name);
            let accept_a11y = i18n::areas_accept_a11y(&s.name);
            ui.push_id(("suggestion", &s.name), |ui| {
                row_with_actions(
                    ui,
                    196.0,
                    |ui| {
                        ui.label(
                            RichText::new(&s.name)
                                .font(theme::font_semibold(text::BODY))
                                .color(pal.text),
                        );
                        ui.label(
                            RichText::new(&detail)
                                .font(theme::font(text::BODY_SM))
                                .color(pal.text_muted),
                        );
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let ignore = theme::add_button(
                            ui,
                            ButtonKind::Ghost,
                            i18n::t(Key::AreasIgnore),
                            true,
                        );
                        set_a11y_label(ui, &ignore, &ignore_a11y);
                        if panel.focus_target.as_ref()
                            == Some(&FocusTarget::SuggestionIgnore(s.name.clone()))
                        {
                            panel.focus_target = None;
                            ignore.request_focus();
                        }
                        if ignore.clicked() {
                            panel.dismissed_suggestions.insert(s.name.to_lowercase());
                            let next = suggestions
                                .get(idx + 1)
                                .or_else(|| idx.checked_sub(1).and_then(|p| suggestions.get(p)));
                            panel.schedule_focus(
                                ui.ctx(),
                                match next {
                                    Some(other) => {
                                        FocusTarget::SuggestionIgnore(other.name.clone())
                                    }
                                    None => FocusTarget::NewInput,
                                },
                            );
                        }
                        let accept = theme::add_button(
                            ui,
                            ButtonKind::Secondary,
                            i18n::t(Key::AreasAccept),
                            true,
                        );
                        set_a11y_label(ui, &accept, &accept_a11y);
                        if panel.focus_target.as_ref()
                            == Some(&FocusTarget::SuggestionAccept(s.name.clone()))
                        {
                            panel.focus_target = None;
                            accept.request_focus();
                        }
                        if accept.clicked() {
                            let next = suggestions
                                .get(idx + 1)
                                .or_else(|| idx.checked_sub(1).and_then(|p| suggestions.get(p)));
                            panel.schedule_focus(
                                ui.ctx(),
                                match next {
                                    Some(other) => {
                                        FocusTarget::SuggestionAccept(other.name.clone())
                                    }
                                    None => FocusTarget::AreaByNameAssign(s.name.clone()),
                                },
                            );
                            msgs.push(Msg::AcceptAreaSuggestion {
                                name: s.name.clone(),
                                cameras: s.cameras.clone(),
                            });
                        }
                    },
                );
            });
        }
    });
}

fn area_card(
    ui: &mut egui::Ui,
    state: &AppState,
    summary: &AreaSummary,
    canonical: &[DeviceId],
    label_of: &impl Fn(&DeviceId) -> String,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let is_renaming = panel
        .renaming
        .as_ref()
        .is_some_and(|r| r.area_id == summary.id);
    let is_deleting = panel
        .confirm_delete
        .as_ref()
        .is_some_and(|d| d.area_id == summary.id);
    let is_assigning = panel.assigning.as_deref() == Some(summary.id.as_str());

    theme::settings_group(ui, |ui| {
        // Header: inline rename editor OR area name + camera count + Assign / Rename / Delete.
        if is_renaming {
            rename_header(ui, state, summary, panel, msgs);
        } else {
            let assign_tip = i18n::areas_assign_a11y(&summary.name);
            let rename_tip = i18n::areas_rename_a11y(&summary.name);
            let delete_tip = i18n::areas_delete_a11y(&summary.name);
            let count_text = i18n::areas_camera_count(summary.cameras.len());

            // 3 icon buttons (30 px each) + 2 * 4 px gaps = 98 px.
            row_with_actions(
                ui,
                3.0 * size::ICON_BUTTON + 2.0 * space::XS,
                |ui| {
                    ui.label(
                        RichText::new(&summary.name)
                            .font(theme::font_semibold(text::BODY))
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(&count_text)
                            .font(theme::font(text::BODY_SM))
                            .color(pal.text_muted),
                    );
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    let assign_btn = icons::button(
                        ui,
                        Icon::Plus,
                        &assign_tip,
                        !canonical.is_empty(),
                        is_assigning,
                    );
                    if panel.focus_target.as_ref() == Some(&FocusTarget::Assign(summary.id.clone()))
                        || panel.focus_target.as_ref()
                            == Some(&FocusTarget::AreaByNameAssign(summary.name.clone()))
                    {
                        panel.focus_target = None;
                        assign_btn.request_focus();
                    }
                    if assign_btn.clicked() {
                        if is_assigning {
                            panel.assigning = None;
                        } else {
                            panel.renaming = None;
                            panel.confirm_delete = None;
                            panel.assigning = Some(summary.id.clone());
                        }
                    }

                    let rename_btn = icons::button(ui, Icon::Edit, &rename_tip, true, false);
                    if panel.focus_target.as_ref() == Some(&FocusTarget::Rename(summary.id.clone()))
                    {
                        panel.focus_target = None;
                        rename_btn.request_focus();
                    }
                    if rename_btn.clicked() {
                        panel.confirm_delete = None;
                        panel.assigning = None;
                        panel.renaming = Some(RenameState {
                            area_id: summary.id.clone(),
                            draft: summary.name.clone(),
                            error: None,
                            focus_input: true,
                        });
                    }

                    let delete_btn = icons::button(ui, Icon::Trash, &delete_tip, true, is_deleting);
                    if panel.focus_target.as_ref() == Some(&FocusTarget::Delete(summary.id.clone()))
                    {
                        panel.focus_target = None;
                        delete_btn.request_focus();
                    }
                    if delete_btn.clicked() {
                        panel.renaming = None;
                        panel.assigning = None;
                        panel.confirm_delete = Some(DeleteConfirm {
                            area_id: summary.id.clone(),
                            focus_cancel: true,
                        });
                    }
                },
            );
        }

        // Inline delete confirmation (never a nested modal; Cancel focused first).
        if is_deleting {
            theme::settings_divider(ui);
            delete_confirm_row(ui, summary, panel, msgs);
        }

        // Ordered camera rows inside this area.
        theme::settings_divider(ui);
        if summary.cameras.is_empty() {
            ui.add_space(space::S6);
            ui.label(
                RichText::new(i18n::t(Key::AreasAreaEmpty))
                    .font(theme::font(text::BODY_SM))
                    .color(pal.text_muted),
            );
            ui.add_space(space::S6);
        } else {
            let count = summary.cameras.len();
            for (idx, cam_id) in summary.cameras.iter().enumerate() {
                if idx > 0 {
                    theme::settings_divider(ui);
                }
                let cam_name = label_of(cam_id);
                let up_tip = i18n::areas_move_up_a11y(&cam_name, &summary.name);
                let down_tip = i18n::areas_move_down_a11y(&cam_name, &summary.name);
                let remove_tip = i18n::areas_remove_cam_a11y(&cam_name, &summary.name);
                ui.push_id(cam_id.as_str(), |ui| {
                    // 3 compact icon buttons (28 px each, WCAG 2.5.8 ≥ 24 px) + 2 * 4 px gaps = 92 px.
                    row_with_actions(
                        ui,
                        3.0 * size::BUTTON_H_SM + 2.0 * space::XS,
                        |ui| {
                            ui.label(
                                RichText::new(&cam_name)
                                    .font(theme::font(text::BODY))
                                    .color(pal.text),
                            );
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            if icons::button_sized(
                                ui,
                                Icon::ChevronUp,
                                &up_tip,
                                idx > 0,
                                false,
                                size::BUTTON_H_SM,
                            )
                            .clicked()
                            {
                                msgs.push(Msg::ReorderCameraInArea {
                                    area_id: summary.id.clone(),
                                    camera: cam_id.clone(),
                                    delta: -1,
                                });
                            }
                            if icons::button_sized(
                                ui,
                                Icon::ChevronDown,
                                &down_tip,
                                idx + 1 < count,
                                false,
                                size::BUTTON_H_SM,
                            )
                            .clicked()
                            {
                                msgs.push(Msg::ReorderCameraInArea {
                                    area_id: summary.id.clone(),
                                    camera: cam_id.clone(),
                                    delta: 1,
                                });
                            }
                            let remove_btn = icons::button_sized(
                                ui,
                                Icon::Close,
                                &remove_tip,
                                true,
                                false,
                                size::BUTTON_H_SM,
                            );
                            if panel.focus_target.as_ref()
                                == Some(&FocusTarget::CameraRemove {
                                    area_id: summary.id.clone(),
                                    camera: cam_id.clone(),
                                })
                            {
                                panel.focus_target = None;
                                remove_btn.request_focus();
                            }
                            if remove_btn.clicked() {
                                let next = summary.cameras.get(idx + 1).or_else(|| {
                                    idx.checked_sub(1).and_then(|p| summary.cameras.get(p))
                                });
                                panel.schedule_focus(
                                    ui.ctx(),
                                    match next {
                                        Some(other) => FocusTarget::CameraRemove {
                                            area_id: summary.id.clone(),
                                            camera: other.clone(),
                                        },
                                        None => FocusTarget::Assign(summary.id.clone()),
                                    },
                                );
                                msgs.push(Msg::AssignCameraToArea {
                                    camera: cam_id.clone(),
                                    area_id: None,
                                });
                            }
                        },
                    );
                });
            }
        }

        // Inline camera assignment tray (open when user clicks Assign on this area).
        if is_assigning {
            theme::settings_divider(ui);
            assign_tray(ui, state, summary, canonical, label_of, panel, msgs);
        }
    });
}

fn rename_header(
    ui: &mut egui::Ui,
    state: &AppState,
    summary: &AreaSummary,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let Some(mut ren) = panel.renaming.take() else {
        return;
    };
    let mut keep = true;
    ui.add_space(space::S6);
    let lbl = ui.label(
        RichText::new(i18n::areas_rename_a11y(&summary.name))
            .font(theme::font(text::BODY_SM))
            .color(pal.text_muted),
    );
    ui.add_space(space::XS);
    let edit = ui.add(
        egui::TextEdit::singleline(&mut ren.draft)
            .id_salt(("camdeck.areas.rename", &summary.id))
            .char_limit(MAX_AREA_NAME_CHARS)
            .desired_width(f32::INFINITY)
            .min_size(egui::vec2(120.0, size::INPUT_H)),
    );
    let edit = edit.labelled_by(lbl.id);
    if std::mem::take(&mut ren.focus_input) {
        edit.request_focus();
    }
    if edit.changed() {
        ren.error = None;
    }
    let submitted = theme::text_edit_enter(ui, &edit);

    if let Some(err) = ren.error {
        ui.add_space(space::XS);
        let err_resp = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::S6;
            icons::glyph(ui, Icon::Warning, 14.0, pal.danger);
            ui.label(
                RichText::new(name_error_text(err))
                    .font(theme::font(text::BODY_SM))
                    .color(pal.danger),
            )
        });
        live(ui, &err_resp.inner, Live::Assertive);
    }

    let validation = validate_area_name(state, &ren.draft, Some(&summary.id));
    let can_save = validation.is_ok();

    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        if cancel.clicked() {
            keep = false;
            panel.schedule_focus(ui.ctx(), FocusTarget::Rename(summary.id.clone()));
        }
        let save_kind = if can_save {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        let save = theme::add_button(ui, save_kind, i18n::t(Key::Save), can_save);
        let save = match validation {
            Err(err) => save.on_disabled_hover_text(name_error_text(err)),
            Ok(_) => save,
        };
        if save.clicked() || submitted {
            match validate_area_name(state, &ren.draft, Some(&summary.id)) {
                Ok(clean) => {
                    if clean != summary.name {
                        msgs.push(Msg::RenameArea {
                            id: summary.id.clone(),
                            name: clean,
                        });
                    }
                    keep = false;
                    panel.schedule_focus(ui.ctx(), FocusTarget::Rename(summary.id.clone()));
                }
                Err(err) => {
                    ren.error = Some(err);
                }
            }
        }
    });
    ui.add_space(space::S6);

    if keep {
        panel.renaming = Some(ren);
    }
}

fn delete_confirm_row(
    ui: &mut egui::Ui,
    summary: &AreaSummary,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let question = i18n::areas_delete_ask(&summary.name);
    let mut should_cancel = false;
    let mut should_delete = false;

    ui.add_space(space::S6);
    let q = ui.label(
        RichText::new(&question)
            .font(theme::font(text::BODY_SM))
            .color(pal.text),
    );
    live(ui, &q, Live::Polite);
    ui.add_space(space::SM);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        // Cancel is first in Tab order and focused on open so Enter is the safe answer (UI DNA §3.7).
        let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        set_a11y_description(ui, &cancel, &question);
        if let Some(del) = panel.confirm_delete.as_mut()
            && std::mem::take(&mut del.focus_cancel)
        {
            cancel.request_focus();
        }
        if cancel.clicked() {
            should_cancel = true;
        }

        let confirm = theme::add_button(
            ui,
            ButtonKind::DangerSolid,
            i18n::t(Key::AreasDeleteConfirm),
            true,
        );
        set_a11y_description(ui, &confirm, &question);
        if confirm.clicked() {
            should_delete = true;
        }
    });
    ui.add_space(space::S6);

    if should_cancel {
        panel.confirm_delete = None;
        panel.schedule_focus(ui.ctx(), FocusTarget::Delete(summary.id.clone()));
    } else if should_delete {
        panel.confirm_delete = None;
        panel.schedule_focus(ui.ctx(), FocusTarget::NewInput);
        msgs.push(Msg::DeleteArea {
            id: summary.id.clone(),
        });
    }
}

fn assign_tray(
    ui: &mut egui::Ui,
    state: &AppState,
    summary: &AreaSummary,
    canonical: &[DeviceId],
    label_of: &impl Fn(&DeviceId) -> String,
    panel: &mut AreaPanel,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    // Show unassigned cameras first (most common action), then cameras assigned to other areas,
    // preserving canonical list order within each group.
    let mut candidates: Vec<&DeviceId> = canonical
        .iter()
        .filter(|id| !summary.cameras.contains(id))
        .collect();
    candidates.sort_by_key(|id| state.area_of(id).is_some());

    row_with_actions(
        ui,
        92.0,
        |ui| {
            ui.label(
                RichText::new(i18n::areas_assign_title(&summary.name))
                    .font(theme::font_semibold(text::BODY_SM))
                    .color(pal.text_muted),
            );
        },
        |ui| {
            let done_btn =
                theme::add_button(ui, ButtonKind::Ghost, i18n::t(Key::AreasAssignDone), true);
            if panel.focus_target.as_ref() == Some(&FocusTarget::AssignDone(summary.id.clone())) {
                panel.focus_target = None;
                done_btn.request_focus();
            }
            if done_btn.clicked() {
                panel.assigning = None;
                panel.schedule_focus(ui.ctx(), FocusTarget::Assign(summary.id.clone()));
            }
        },
    );

    if candidates.is_empty() {
        ui.label(
            RichText::new(i18n::t(Key::AreasAssignAllIn))
                .font(theme::font(text::BODY_SM))
                .color(pal.text_muted),
        );
        ui.add_space(space::S6);
        return;
    }

    for (cand_idx, cam_id) in candidates.iter().enumerate() {
        let cam_name = label_of(cam_id);
        let current_area = state.area_of(cam_id);
        let subtitle = match current_area {
            Some(other) => i18n::areas_in_other(&other.name),
            None => i18n::t(Key::AreasUnassignedLabel).to_owned(),
        };
        let (btn_label, a11y_label) = match current_area {
            Some(_) => (
                i18n::t(Key::AreasAssignMoveHere),
                i18n::areas_assign_move_a11y(&cam_name, &summary.name),
            ),
            None => (
                i18n::t(Key::AreasAssignAdd),
                i18n::areas_assign_add_a11y(&cam_name, &summary.name),
            ),
        };
        ui.push_id(("assign", cam_id.as_str()), |ui| {
            row_with_actions(
                ui,
                104.0,
                |ui| {
                    ui.label(
                        RichText::new(&cam_name)
                            .font(theme::font(text::BODY))
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(&subtitle)
                            .font(theme::font(text::BODY_SM))
                            .color(pal.text_muted),
                    );
                },
                |ui| {
                    let btn = theme::add_button(ui, ButtonKind::Secondary, btn_label, true);
                    set_a11y_label(ui, &btn, &a11y_label);
                    if panel.focus_target.as_ref()
                        == Some(&FocusTarget::AssignCandidate {
                            area_id: summary.id.clone(),
                            camera: (*cam_id).clone(),
                        })
                    {
                        panel.focus_target = None;
                        btn.request_focus();
                    }
                    if btn.clicked() {
                        let next = candidates
                            .get(cand_idx + 1)
                            .or_else(|| cand_idx.checked_sub(1).and_then(|p| candidates.get(p)));
                        panel.schedule_focus(
                            ui.ctx(),
                            match next {
                                Some(other) => FocusTarget::AssignCandidate {
                                    area_id: summary.id.clone(),
                                    camera: (*other).clone(),
                                },
                                None => FocusTarget::AssignDone(summary.id.clone()),
                            },
                        );
                        msgs.push(Msg::AssignCameraToArea {
                            camera: (*cam_id).clone(),
                            area_id: Some(summary.id.clone()),
                        });
                    }
                },
            );
        });
    }
}

fn unassigned_card(
    ui: &mut egui::Ui,
    unassigned: &[DeviceId],
    label_of: &impl Fn(&DeviceId) -> String,
) {
    let pal = theme::palette();
    theme::section_heading(ui, i18n::t(Key::AreasUnassignedTitle));
    theme::settings_group(ui, |ui| {
        for (idx, cam_id) in unassigned.iter().enumerate() {
            if idx > 0 {
                theme::settings_divider(ui);
            }
            ui.add_space(space::S6);
            ui.label(
                RichText::new(label_of(cam_id))
                    .font(theme::font(text::BODY))
                    .color(pal.text),
            );
            ui.add_space(space::S6);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use std::path::Path;

    #[test]
    fn unconsumed_focus_target_is_cleared_after_one_frame() {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let state = AppState::new(&dir, &Config::default(), Layout::default());
        let mut panel = AreaPanel::default();
        panel.next_focus = Some(FocusTarget::AreaByNameAssign("Ghost".into()));

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show(ui, &state, &mut panel);
            });
        });
        out.textures_delta.clear();

        assert_eq!(
            panel.focus_target, None,
            "stale focus_target must not survive a frame without a matching widget"
        );
        assert_eq!(panel.next_focus, None);
    }
}
