//! The dialog that sets up a panorama scan (ADR-0046 sections 2 and 7).
//!
//! It is open while `state.scan.dialog` names a camera. The choices stay in a [`Draft`]; the
//! dialog turns them into a plan and shows what the plan will do. A scan set up here starts
//! only from the Start button, and only after the session's approval. The 2D map can start one
//! without it (ADR-0078 section 4); no agent or MCP tool can start one.

use eframe::egui::{self, RichText};

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Preset;
use camdeck_pano::manifest::Outcome;

use super::resolve_preset_name;
use super::scan_draft::{Draft, Mode};
use crate::i18n::{self, scan as words};
use crate::state::scan::{
    MAX_ROWS, MAX_STOPS, PlanError, ScanEvent, ScanOrigin, ScanPlan, ScanReport,
};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::modal::{self, ModalSpec};
use crate::ui::status_line::{Severity, status_line};
use crate::ui::theme::{self, ButtonKind, DialogAction, space, text};

/// What the body hands to the footer.
struct BodyOut {
    /// The plan of the current choices, or why there is none.
    plan: Result<ScanPlan, PlanError>,
    /// The approve button was pressed.
    approve: bool,
}

/// Draws the scan dialog when it is open and returns the messages of this frame.
pub fn show(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    popups: &mut modal::PopupManager,
) -> Vec<Msg> {
    let Some(id) = state.scan.dialog.clone() else {
        Draft::clear(ctx);
        return Vec::new();
    };
    let Some(ptz) = tiles.capabilities(&id).and_then(|c| c.ptz) else {
        return vec![Msg::Scan(ScanEvent::CloseDialog)];
    };
    let list = state.presets.get(&id).map_or(&[][..], Vec::as_slice);
    let mut draft = Draft::load(ctx, &id, list, &ptz);
    let spec = ModalSpec::new(
        egui::Id::unique(("camdeck.dialog", "ptz_scan")),
        "ptz_scan",
        words::scan_title(),
    )
    .widths(380.0, 520.0)
    .default_size(460.0, 560.0)
    .min_size(380.0, 360.0)
    .resizable(false);
    let outcome = modal::show_window(
        ctx,
        popups,
        spec,
        &mut draft,
        |ui, draft| body(ui, state, &id, list, &ptz, draft),
        |ui, _, out| footer(ui, state, &id, out),
    );
    draft.store(ctx);
    let mut msgs = outcome.value.unwrap_or_default();
    if outcome.closed {
        msgs.push(Msg::Scan(ScanEvent::CloseDialog));
    }
    msgs
}

/// The choices and the live summary.
fn body(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    list: &[Preset],
    ptz: &PtzCaps,
    draft: &mut Draft,
) -> BodyOut {
    last_result(ui, state.scan.last_report.as_ref(), id);
    modes(ui, list.len() >= 2, ptz.continuous, draft);
    ui.add_space(space::SM);
    match draft.mode {
        Mode::Presets => stops(ui, state, id, list, draft),
        Mode::Sweep => sweep(ui, draft),
    }
    ui.add_space(space::SM);
    home(ui, state, id, list, draft);
    ui.add_space(space::MD);
    let plan = draft.plan(ptz, list);
    summary(ui, &plan);
    if let Some(why) = &state.scan.rejected {
        status_line(ui, Severity::Error, words::scan_start_error(why));
    }
    ui.add_space(space::MD);
    let approve = approval(ui, state.scan.approved);
    BodyOut { plan, approve }
}

/// A line about the scan that ended last on this camera.
fn last_result(ui: &mut egui::Ui, report: Option<&ScanReport>, id: &DeviceId) {
    let Some(report) = report.filter(|r| &r.device == id) else {
        return;
    };
    let line = match report.outcome {
        Outcome::Done => words::scan_last_done(),
        Outcome::Aborted => words::scan_last_stopped(),
        Outcome::Failed => words::scan_last_failed(),
    };
    ui.label(
        RichText::new(line)
            .font(theme::font(text::CAPTION))
            .color(theme::palette().text_muted),
    );
    // `None` after an answered command: no picture proved the return, which is not a failure.
    if report.parked == Some(false) {
        status_line(ui, Severity::Warning, words::scan_park_failed());
    } else if report.parked.is_none() && report.home_answered {
        status_line(ui, Severity::Warning, words::scan_park_unchecked());
    }
    ui.add_space(space::SM);
}

/// The choice between the two modes; only the modes the camera can do are offered.
fn modes(ui: &mut egui::Ui, presets: bool, sweep: bool, draft: &mut Draft) {
    if !(presets && sweep) {
        draft.mode = if presets { Mode::Presets } else { Mode::Sweep };
        return;
    }
    ui.label(RichText::new(words::scan_mode()).strong());
    ui.radio_value(&mut draft.mode, Mode::Presets, words::scan_mode_presets());
    ui.radio_value(&mut draft.mode, Mode::Sweep, words::scan_mode_sweep());
}

/// The name a position goes by in lists.
fn preset_name(state: &AppState, id: &DeviceId, list: &[Preset], at: usize) -> String {
    resolve_preset_name(at, &list[at], state.preset_names_for(id))
}

/// The positions to tick, at most [`MAX_STOPS`].
fn stops(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, list: &[Preset], draft: &mut Draft) {
    ui.label(RichText::new(words::scan_stops(MAX_STOPS)).strong());
    for (at, preset) in list.iter().enumerate() {
        let mut on = draft.ticked.contains(&preset.id);
        let full = !on && draft.ticked.len() >= MAX_STOPS;
        let name = preset_name(state, id, list, at);
        let changed = ui
            .add_enabled(!full, egui::Checkbox::new(&mut on, name))
            .changed();
        if changed {
            draft.set_ticked(&preset.id, on);
        }
    }
}

/// The rows of a sweep and the steps to leave out.
fn sweep(ui: &mut egui::Ui, draft: &mut Draft) {
    ui.label(RichText::new(words::scan_rows()).strong());
    ui.horizontal(|ui| {
        for rows in 1..=MAX_ROWS {
            ui.radio_value(&mut draft.rows, rows, words::scan_rows_option(rows));
        }
    });
    let caption = ui.label(words::scan_skip());
    ui.add(egui::TextEdit::singleline(&mut draft.skip).desired_width(f32::INFINITY))
        .labelled_by(caption.id);
}

/// The position the scan starts from and the camera parks at.
fn home(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, list: &[Preset], draft: &mut Draft) {
    let caption = ui.label(RichText::new(words::scan_home()).strong());
    let current = list
        .iter()
        .position(|p| Some(&p.id) == draft.home.as_ref())
        .map_or_else(String::new, |at| preset_name(state, id, list, at));
    let combo = egui::ComboBox::from_id_salt("camdeck.ptz.scan.home")
        .selected_text(current)
        .width(240.0)
        .show_ui(ui, |ui| {
            for (at, preset) in list.iter().enumerate() {
                let name = preset_name(state, id, list, at);
                let on = draft.home.as_ref() == Some(&preset.id);
                if ui.selectable_label(on, name).clicked() {
                    draft.home = Some(preset.id.clone());
                }
            }
        });
    let _ = combo.response.labelled_by(caption.id);
}

/// The live summary of the plan, or the reason there is none.
fn summary(ui: &mut egui::Ui, plan: &Result<ScanPlan, PlanError>) {
    match plan {
        Ok(plan) => {
            let cost = plan.summary();
            ui.label(
                RichText::new(words::scan_summary(cost.moves, cost.secs, plan.home.number))
                    .font(theme::font(text::BODY_SM))
                    .color(theme::palette().text),
            );
            if plan.truncated {
                status_line(ui, Severity::Warning, &words::scan_truncated(MAX_STOPS));
            }
        }
        Err(why) => status_line(ui, Severity::Warning, words::scan_plan_error(why)),
    }
}

/// The approval title and its three points: what a scan does to the camera.
pub(in crate::ui) fn approval_text(ui: &mut egui::Ui) {
    let muted = theme::palette().text_muted;
    ui.label(RichText::new(words::scan_approval_title()).strong());
    for line in [
        words::scan_approval_moves(),
        words::scan_approval_vendor(),
        words::scan_approval_manual(),
    ] {
        ui.label(
            RichText::new(format!("• {line}"))
                .font(theme::font(text::BODY_SM))
                .color(muted),
        );
    }
}

/// The approval text, until the session approved. Returns `true` on the frame it is accepted.
fn approval(ui: &mut egui::Ui, approved: bool) -> bool {
    let muted = theme::palette().text_muted;
    if approved {
        ui.label(
            RichText::new(words::scan_approved())
                .font(theme::font(text::CAPTION))
                .color(muted),
        );
        return false;
    }
    approval_text(ui);
    ui.add_space(space::XS);
    theme::add_button(ui, ButtonKind::Secondary, words::scan_approve(), true).clicked()
}

/// Cancel, and Start once the session approved and the plan is good.
fn footer(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, out: BodyOut) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if out.approve {
        msgs.push(Msg::Scan(ScanEvent::Approve));
    }
    let ready = state.scan.approved && out.plan.is_ok();
    let cancel = DialogAction::ghost(i18n::cancel());
    let start = DialogAction::primary(words::scan_start()).enabled(ready);
    match (theme::dialog_actions(ui, &[cancel, start]), out.plan) {
        (Some(0), _) => msgs.push(Msg::Scan(ScanEvent::CloseDialog)),
        (Some(_), Ok(plan)) => msgs.push(Msg::Scan(ScanEvent::Start {
            device: id.clone(),
            plan,
            origin: ScanOrigin::Dialog,
        })),
        _ => {}
    }
    msgs
}
