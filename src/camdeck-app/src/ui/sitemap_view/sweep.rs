//! "Sweep PTZ cameras first" on the Map screen (ADR-0064 P1).
//!
//! The option sits under the Build map buttons. It shows only when at least one PTZ camera can be
//! scanned, and it starts unticked every session. Ticked, it shows what a scan does to the camera;
//! pressing Build map then counts as the session's approval and sends the scan plans. The map
//! never moves a camera itself: the scans run through the scan feature, as its approved `Start`.
//! While the sweep runs the screen shows which camera is being scanned, with Cancel.

use eframe::egui::{self, RichText};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::model::PanReach;

use super::markers::Ctx;
use super::panels::{button, note};
use super::{ViewState, words};
use crate::i18n::scan as text;
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::scan::{ScanEvent, ScanPlan, can_scan};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::ptz::{scan_dialog, scan_draft};
use crate::ui::theme::{self, ButtonKind, space};

/// The PTZ cameras that can be swept right now, each with the plan the scan dialog starts with.
#[derive(Clone, Debug, Default)]
pub(super) struct Offer {
    /// One entry per scannable PTZ camera.
    pub(super) plans: Vec<(DeviceId, ScanPlan)>,
}

impl Offer {
    /// No camera can be swept.
    pub(super) fn is_empty(&self) -> bool {
        self.plans.is_empty()
    }
}

/// The cameras the sweep could scan: PTZ cameras with saved positions that pass
/// [`can_scan`], none of them being scanned already.
pub(super) fn offer(state: &AppState, tiles: &dyn TileSource) -> Offer {
    let plans = state
        .canonical_cameras()
        .into_iter()
        .filter(|id| !state.scan.is_scanning(id))
        .filter_map(|id| {
            let caps = tiles.capabilities(&id)?;
            let ptz = caps.ptz.as_ref()?;
            let list = state.presets.get(&id).map_or(&[][..], Vec::as_slice);
            if !can_scan(ptz, list.len()) {
                return None;
            }
            let plan = scan_draft::default_plan(&id, list, ptz)?;
            Some((id, plan))
        })
        .collect();
    Offer { plans }
}

/// The checkbox, what a scan does when it is ticked, and why Build map is the approval.
/// Draws nothing when no camera can be swept.
pub(super) fn option(ui: &mut egui::Ui, mem: &mut ViewState, state: &AppState) {
    if mem.offer.is_empty() || state.sitemap.read_only {
        return;
    }
    ui.add_space(space::XS);
    let label = text::sweep_option();
    ui.checkbox(&mut mem.sweep_first, label);
    note(ui, text::sweep_hint());
    if !mem.sweep_first {
        return;
    }
    if state.scan.approved {
        note(ui, text::scan_approved());
    } else {
        scan_dialog::approval_text(ui);
        note(ui, text::sweep_consent());
    }
}

/// What pressing Build map sends: the plain build, or (option ticked, a camera to sweep) the
/// session approval and then the sweep.
pub(super) fn start(mem: &ViewState, state: &AppState, msgs: &mut Vec<Msg>) {
    if mem.sweep_first && !mem.offer.is_empty() {
        if !state.scan.approved {
            msgs.push(Msg::Scan(ScanEvent::Approve));
        }
        msgs.push(Msg::Sitemap(SitemapMsg::SweepThenBuild(
            mem.offer.plans.clone(),
        )));
    } else {
        msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
    }
}

/// The sweep is running: which camera of how many, and Cancel.
pub(super) fn progress(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let line = state
        .sitemap
        .sweep
        .position()
        .map(|(k, n)| text::sweep_progress(k, n))
        .unwrap_or_default();
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        ui.label(RichText::new(text::sweep_title()).font(theme::font_semibold(theme::text::TITLE)));
        ui.add_space(space::SM);
        note(ui, &line);
        ui.add_space(space::MD);
        if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
            msgs.push(Msg::Sitemap(SitemapMsg::CancelBuild));
        }
    });
}

/// Why the last sweep fell back to pictures only, when it did.
pub(super) fn fallback_note(ui: &mut egui::Ui, state: &AppState) {
    if let Some(why) = state.sitemap.sweep.note() {
        note(ui, &text::sweep_fallback(why));
    }
}

/// One line per swept camera: how far it can pan, rounded, with a confidence word.
pub(super) fn reach_lines(ui: &mut egui::Ui, cx: &Ctx) {
    for (camera, reach) in &cx.site.reach {
        note(ui, &reach_line(&cx.name(camera), reach));
    }
}

/// "Gate can pan about 180° (fair)."
fn reach_line(name: &str, reach: &PanReach) -> String {
    let span = (reach.span_deg() / 10.0).round().clamp(0.0, 36.0) as u32 * 10;
    text::sweep_reach(name, span, words::word(reach.label()))
}
