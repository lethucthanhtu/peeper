//! The panorama scan on a PTZ tile (ADR-0046 sections 2 and 7): the entry in the Presets popup
//! and the banner with Stop that shows on the tile while the camera is being scanned.
//!
//! The banner is drawn whether or not the PTZ chrome is visible, so a scan never runs unseen.
//! The dialog that sets a scan up is [`super::scan_dialog`]; only it sends `Approve`.
//! `Start` comes from the dialog or the 2D map; no agent or MCP tool can send either.

use eframe::egui::{self, Align2, Rect, RichText, Stroke};

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;

use crate::i18n::scan as words;
use crate::state::scan::{ScanEvent, ScanStatus, can_scan};
use crate::state::{AppState, Msg};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, ButtonKind, radius, space, text};
use crate::ui::{confirm, menu};

/// Widest the banner grows, in points.
const BANNER_W: f32 = 340.0;

/// How the "Scan panorama…" entry of the Presets popup shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// The camera can be scanned now.
    Ready,
    /// The camera can be scanned, but another camera is being scanned.
    Busy,
}

/// The entry for camera `id`, or `None` when it is not offered: the camera cannot be scanned
/// ([`can_scan`]) or it is the one being scanned already.
pub(super) fn entry(
    state: &AppState,
    id: &DeviceId,
    caps: Option<&Capabilities>,
    preset_count: usize,
) -> Option<Entry> {
    let ptz = caps?.ptz.as_ref()?;
    if !can_scan(ptz, preset_count) || state.scan.is_scanning(id) {
        return None;
    }
    Some(if state.scan.controller.is_active() {
        Entry::Busy
    } else {
        Entry::Ready
    })
}

/// Draws the entry row; `true` when it was clicked. A busy entry is dimmed and does nothing.
pub(super) fn menu_item(ui: &mut egui::Ui, entry: Option<Entry>) -> bool {
    let Some(entry) = entry else {
        return false;
    };
    let ready = entry == Entry::Ready;
    ui.add_enabled_ui(ready, |ui| {
        let row = menu::action(ui, Icon::Camera, words::scan_entry());
        if ready {
            row.clicked()
        } else {
            row.on_disabled_hover_text(words::scan_entry_busy());
            false
        }
    })
    .inner
}

/// The message that opens the scan dialog for `id`.
pub(super) fn open(id: &DeviceId) -> Msg {
    Msg::Scan(ScanEvent::OpenDialog(id.clone()))
}

/// The one line under the banner text: what the scan is doing and how far it is.
fn progress_line(status: &ScanStatus) -> String {
    let phase = words::scan_phase(status.phase);
    let counts = match status.stitch {
        Some((done, total)) => words::scan_stitch(done, total),
        None => words::scan_progress(status.moves, status.frames),
    };
    format!("{phase} · {counts}")
}

/// Draws the running banner on the tile when `id` is being scanned, and returns the Stop
/// message once the button is pressed. It sits at the top middle of the tile and is a polite
/// live region, so a screen reader hears that manual controls will cancel the scan.
pub(super) fn banner(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, tile: Rect) -> Vec<Msg> {
    if !state.scan.is_scanning(id) {
        return Vec::new();
    }
    let Some(status) = state.scan.controller.status() else {
        return Vec::new();
    };
    let p = theme::palette();
    let width = BANNER_W.min(tile.width() - 2.0 * space::SM).max(0.0);
    let mut stop = false;
    egui::Area::new(egui::Id::unique(("camdeck.ptz.scan.banner", id)))
        .fixed_pos(egui::pos2(tile.center().x, tile.min.y + space::SM))
        .pivot(Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                .show(ui, |ui| {
                    ui.set_width(width);
                    let head = ui.label(
                        RichText::new(words::scan_banner())
                            .font(theme::font(text::BODY_SM))
                            .strong()
                            .color(p.text),
                    );
                    confirm::polite(ui, &head);
                    ui.label(
                        RichText::new(progress_line(&status))
                            .font(theme::font(text::CAPTION))
                            .color(p.text_muted),
                    );
                    ui.add_space(space::XS);
                    stop = theme::add_button(ui, ButtonKind::Secondary, words::scan_stop(), true)
                        .clicked();
                });
        });
    if stop {
        vec![Msg::Scan(ScanEvent::Stop)]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scan::ScanPhase;

    fn status(phase: ScanPhase, stitch: Option<(u32, u32)>) -> ScanStatus {
        ScanStatus {
            device: DeviceId::lan("cam-1"),
            phase,
            moves: 4,
            frames: 3,
            stitch,
        }
    }

    #[test]
    fn the_progress_line_names_the_phase_and_the_counts() {
        let moving = progress_line(&status(ScanPhase::Moving, None));
        assert!(
            moving.starts_with(words::scan_phase(ScanPhase::Moving)),
            "{moving}"
        );
        assert!(moving.contains(&words::scan_progress(4, 3)));
        let joining = progress_line(&status(ScanPhase::Stitching, Some((2, 5))));
        assert!(joining.contains(&words::scan_stitch(2, 5)), "{joining}");
    }
}
