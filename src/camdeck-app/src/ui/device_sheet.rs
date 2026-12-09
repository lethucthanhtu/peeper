//! UI: the per-camera Device sheet — model, firmware, masked serial, Wi-Fi signal, storage
//! cards (read-only) and Restart with a confirm step.
//!
//! Brand-agnostic: shows only what the device reports and offers. Colours come from
//! `ui/theme.rs`, labels from `i18n`.

use eframe::egui::{self, RichText};

use camdeck_core::caps::{StorageCard, StorageState};

use super::TileSource;
use super::modal::{self, ModalSpec};
use super::theme::{self, space, text};
use crate::i18n::{self, Key};
use crate::maintenance::{MaintMsg, StorageView, mask_serial};
use crate::state::{AppState, Msg};

/// What the sheet shows about one tile's device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceSheetInfo {
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// Shown masked; never logged.
    pub serial: Option<String>,
    pub wifi_signal: Option<u8>,
    pub reboot: bool,
    pub storage: bool,
}

/// The label / value rows of the info part.
pub fn info_rows(info: &DeviceSheetInfo) -> Vec<(&'static str, String)> {
    let unknown = || i18n::t(Key::DeviceUnknown).to_owned();
    vec![
        (
            i18n::t(Key::DeviceModel),
            info.model.clone().unwrap_or_else(unknown),
        ),
        (
            i18n::t(Key::DeviceFirmware),
            info.firmware.clone().unwrap_or_else(unknown),
        ),
        (
            i18n::t(Key::DeviceSerial),
            info.serial.as_deref().map_or_else(unknown, mask_serial),
        ),
        (
            i18n::t(Key::DeviceWifi),
            info.wifi_signal
                .map_or_else(unknown, |p| format!("{}%", p.min(100))),
        ),
    ]
}

/// A byte count as GB/MB with one decimal (decimal units, as on the card label).
pub fn format_bytes(n: u64) -> String {
    const GB: f64 = 1e9;
    const MB: f64 = 1e6;
    #[allow(clippy::cast_precision_loss)]
    let f = n as f64;
    if f >= GB {
        format!("{} GB", i18n::number(f / GB, 1))
    } else {
        format!("{:.0} MB", f / MB)
    }
}

/// The name and status line of one storage card.
pub fn card_lines(card: &StorageCard) -> (String, String) {
    let name = card
        .name
        .clone()
        .unwrap_or_else(|| i18n::storage_card_n(card.index + 1));
    let status = match card.state {
        StorageState::Normal => match (card.free_bytes, card.total_bytes) {
            (Some(free), Some(total)) => {
                i18n::storage_free(&format_bytes(free), &format_bytes(total))
            }
            _ => i18n::t(Key::StorageNormal).to_owned(),
        },
        StorageState::Unformatted => i18n::t(Key::StorageUnformatted).to_owned(),
        StorageState::Formatting => match card.format_progress {
            Some(p) => format!("{} {p}%", i18n::t(Key::StorageFormatting)),
            None => i18n::t(Key::StorageFormatting).to_owned(),
        },
        StorageState::Absent => i18n::t(Key::StorageNoCard).to_owned(),
        StorageState::Error => i18n::t(Key::StorageError).to_owned(),
    };
    (name, status)
}

/// The storage part as `(name, status)` lines; one line for loading, failure or no card.
pub fn storage_lines(view: &StorageView) -> Vec<(String, String)> {
    let one = |k: Key| vec![(String::new(), i18n::t(k).to_owned())];
    match view {
        StorageView::Loading => one(Key::StorageLoading),
        StorageView::Failed => one(Key::StorageReadFailed),
        StorageView::Loaded(cards) if cards.is_empty() => one(Key::StorageNoCard),
        StorageView::Loaded(cards) => cards.iter().map(card_lines).collect(),
    }
}

fn row(ui: &mut egui::Ui, label: &str, value: &str) {
    let p = theme::palette();
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(text::BODY).color(p.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(text::BODY).color(p.text));
        });
    });
}

fn body(ui: &mut egui::Ui, state: &AppState, info: &DeviceSheetInfo) {
    let p = theme::palette();
    ui.spacing_mut().item_spacing.y = space::XS;
    theme::settings_group(ui, |ui| {
        let rows = info_rows(info);
        for (idx, (label, value)) in rows.iter().enumerate() {
            if idx > 0 {
                theme::settings_divider(ui);
            }
            ui.add_space(space::XS);
            row(ui, label, value);
            ui.add_space(space::XS);
        }
    });
    if info.storage {
        ui.add_space(space::MD);
        theme::section_heading(ui, i18n::t(Key::StorageTitle));
        theme::settings_group(ui, |ui| {
            let lines = storage_lines(&state.maint.storage);
            for (idx, (name, status)) in lines.iter().enumerate() {
                if idx > 0 {
                    theme::settings_divider(ui);
                }
                ui.add_space(space::XS);
                if name.is_empty() {
                    ui.label(RichText::new(status).size(text::BODY).color(p.text_muted));
                } else {
                    row(ui, name, status);
                }
                ui.add_space(space::XS);
            }
        });
    }
}

/// The footer: Restart, or its confirm step.
pub fn footer(ui: &mut egui::Ui, state: &AppState, info: &DeviceSheetInfo) -> Vec<Msg> {
    let mut out = Vec::new();
    if !info.reboot {
        if theme::dialog_actions(ui, &[theme::DialogAction::secondary(i18n::t(Key::Close))])
            == Some(0)
        {
            out.push(Msg::Maint(MaintMsg::Close));
        }
        return out;
    }
    let p = theme::palette();
    if state.maint.confirm_reboot {
        ui.label(RichText::new(i18n::t(Key::RebootConfirm)).color(p.text));
        ui.add_space(space::XS);
        let actions = [
            theme::DialogAction::ghost(i18n::cancel()),
            theme::DialogAction::danger(i18n::t(Key::RebootButton)),
        ];
        match theme::dialog_actions(ui, &actions) {
            Some(0) => out.push(Msg::Maint(MaintMsg::CancelReboot)),
            Some(1) => out.push(Msg::Maint(MaintMsg::ConfirmReboot)),
            _ => {}
        }
    } else {
        let busy = state
            .maint
            .open
            .as_ref()
            .is_some_and(|id| state.maint.restarting(id));
        let actions = [
            theme::DialogAction::secondary(i18n::t(Key::RebootButton)).enabled(!busy),
            theme::DialogAction::ghost(i18n::t(Key::Close)),
        ];
        match theme::dialog_actions(ui, &actions) {
            Some(0) => out.push(Msg::Maint(MaintMsg::AskReboot)),
            Some(1) => out.push(Msg::Maint(MaintMsg::Close)),
            _ => {}
        }
    }
    out
}

/// Draws the open Device sheet, if any.
pub fn show(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    popups: &mut modal::PopupManager,
) -> Vec<Msg> {
    let Some(id) = state.maint.open.clone() else {
        return Vec::new();
    };
    let Some(info) = tiles.device_sheet(&id) else {
        return vec![Msg::Maint(MaintMsg::Close)];
    };
    let title = format!(
        "{} · {}",
        i18n::t(Key::DeviceSheet),
        state.display_name(&id)
    );
    let spec = ModalSpec::new(
        egui::Id::unique(("camdeck.dialog", "device_sheet")),
        "device_sheet",
        &title,
    )
    .widths(340.0, 440.0)
    .default_size(400.0, 360.0)
    .min_size(340.0, 260.0)
    .resizable(true);
    let outcome = modal::show_window(
        ctx,
        popups,
        spec,
        &mut (),
        |ui, ()| body(ui, state, &info),
        |ui, (), ()| footer(ui, state, &info),
    );
    let mut msgs = outcome.value.unwrap_or_default();
    if outcome.closed {
        msgs.push(Msg::Maint(MaintMsg::Close));
    }
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(state: StorageState) -> StorageCard {
        StorageCard {
            index: 0,
            name: None,
            state,
            total_bytes: None,
            free_bytes: None,
            format_progress: None,
        }
    }

    #[test]
    fn the_serial_row_is_masked_and_gaps_say_unknown() {
        let info = DeviceSheetInfo {
            model: Some("C6N".into()),
            serial: Some("BD9876543".into()),
            wifi_signal: Some(78),
            ..DeviceSheetInfo::default()
        };
        let rows = info_rows(&info);
        assert_eq!(rows[0].1, "C6N");
        assert_eq!(rows[1].1, i18n::t(Key::DeviceUnknown));
        assert_eq!(rows[2].1, "•••••6543");
        assert!(rows.iter().all(|(_, v)| !v.contains("BD98")));
        assert_eq!(rows[3].1, "78%");
    }

    #[test]
    fn storage_lines_cover_every_state() {
        assert_eq!(
            storage_lines(&StorageView::Loading)[0].1,
            i18n::t(Key::StorageLoading)
        );
        assert_eq!(
            storage_lines(&StorageView::Failed)[0].1,
            i18n::t(Key::StorageReadFailed)
        );
        assert_eq!(
            storage_lines(&StorageView::Loaded(Vec::new()))[0].1,
            i18n::t(Key::StorageNoCard)
        );
        let mut normal = card(StorageState::Normal);
        normal.total_bytes = Some(31_254_904_832);
        normal.free_bytes = Some(3_701_145_600);
        let lines = storage_lines(&StorageView::Loaded(vec![
            normal,
            card(StorageState::Unformatted),
            card(StorageState::Absent),
            card(StorageState::Error),
        ]));
        assert_eq!(lines[0].0, i18n::storage_card_n(1));
        assert_eq!(lines[0].1, i18n::storage_free("3,7 GB", "31,3 GB"));
        assert_eq!(lines[1].1, i18n::t(Key::StorageUnformatted));
        assert_eq!(lines[2].1, i18n::t(Key::StorageNoCard));
        assert_eq!(lines[3].1, i18n::t(Key::StorageError));
    }

    #[test]
    fn a_listed_card_is_never_shown_as_no_card() {
        let mut listed = card(StorageState::Normal);
        listed.total_bytes = Some(29_808 * 1024 * 1024);
        let lines = storage_lines(&StorageView::Loaded(vec![listed]));
        assert_eq!(lines.len(), 1);
        assert_ne!(lines[0].1, i18n::t(Key::StorageNoCard));
        assert_eq!(lines[0].0, i18n::storage_card_n(1));
    }

    #[test]
    fn sizes_format_in_gb_or_mb() {
        assert_eq!(format_bytes(31_254_904_832), "31,3 GB");
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(format_bytes(31_254_904_832), "31.3 GB");
        assert_eq!(format_bytes(512_000_000), "512 MB");
        assert_eq!(format_bytes(0), "0 MB");
    }
}
