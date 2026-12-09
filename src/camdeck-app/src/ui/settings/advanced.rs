//! Settings > Advanced: Eco mode, decoding, sharper zoom, talk mute, log level, data folder.

use eframe::egui::{self, RichText};

use camdeck_config::model::SharperZoom;
use camdeck_core::caps::DecodeMode;
use camdeck_media::path::{GpuAdapter, resolve_adapter};

use crate::decode_status;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::DialogContext;
use crate::ui::theme::{self, text};

/// The Decoding row's segmented control (`Auto | GPU | CPU`), a radio group named like the row.
pub(super) fn decode_controls(ui: &mut egui::Ui, current: DecodeMode, msgs: &mut Vec<Msg>) {
    let opts = [
        (DecodeMode::Auto, None, i18n::t(Key::SettingsDecodeAuto)),
        (DecodeMode::Gpu, None, i18n::t(Key::SettingsDecodeGpu)),
        (DecodeMode::Cpu, None, i18n::t(Key::SettingsDecodeCpu)),
    ];
    if let Some(mode) = theme::segmented_control_named(
        ui,
        "camdeck.settings.decode",
        i18n::t(Key::SettingsDecode),
        Some(current),
        &opts,
    ) {
        msgs.push(Msg::SetDecodeMode(mode));
    }
}

/// The Decoding rows: the `Auto | GPU | CPU` choice, the GPU picker (only with two or more GPUs
/// and not in CPU mode) and, under them, the live status line of what decodes now.
pub(super) fn decoding_rows(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let mode = state.settings.decode;
    let saved = state.settings.decode_adapter.as_deref();
    let adapters = &state.gpu_adapters;
    let decode_w = theme::segmented_width(
        ui,
        &[
            (None, i18n::t(Key::SettingsDecodeAuto)),
            (None, i18n::t(Key::SettingsDecodeGpu)),
            (None, i18n::t(Key::SettingsDecodeCpu)),
        ],
    );
    theme::settings_row_fit(
        ui,
        i18n::t(Key::SettingsDecode),
        Some(i18n::t(Key::SettingsDecodeTooltip)),
        decode_w,
        |ui, _rev| decode_controls(ui, mode, msgs),
    );
    let labels = decode_status::adapter_labels(adapters);
    // The saved GPU is gone: decoding uses the default one, and the user is told so.
    let missing_note = (mode != DecodeMode::Cpu
        && decode_status::chosen_adapter_missing(adapters, saved))
    .then(|| {
        let default = resolve_adapter(adapters, None).map_or(0, |(i, _)| i);
        decode_status::adapter_missing_in(i18n::current(), &labels[default])
    });
    let picker = adapters.len() >= 2 && mode != DecodeMode::Cpu;
    if picker {
        theme::settings_divider(ui);
        decode_adapter_row(ui, adapters, &labels, saved, missing_note.as_deref(), msgs);
    }
    let infos = {
        let mut tiles: Vec<_> = state
            .tiles
            .iter()
            .filter_map(|(id, tile)| Some((id.as_str(), tile.decoder.as_ref()?)))
            .collect();
        tiles.sort_by_key(|(id, _)| *id);
        tiles
    };
    let summary = decode_status::summarize(infos.iter().map(|(_, info)| *info), mode);
    decode_status_line(ui, &decode_status::status_line(&summary), summary.warning);
    if let Some(note) = missing_note.filter(|_| !picker) {
        decode_status_line(ui, &note, true);
    }
}

/// The GPU picker row: "System default" first, then every hardware GPU by name.
pub(super) fn decode_adapter_row(
    ui: &mut egui::Ui,
    adapters: &[GpuAdapter],
    labels: &[String],
    saved: Option<&str>,
    missing_note: Option<&str>,
    msgs: &mut Vec<Msg>,
) {
    let row = i18n::t(Key::SettingsDecodeAdapter);
    theme::settings_row(ui, row, missing_note, |ui| {
        let found = adapters.iter().position(|a| Some(a.id.as_str()) == saved);
        // A saved GPU that is gone decodes on the system default, so "System default" is the
        // shown and highlighted choice; the row's note says the chosen GPU was not found.
        let on_default = found.is_none();
        let shown = match found {
            Some(i) => labels[i].clone(),
            None => i18n::t(Key::SettingsDecodeAdapterDefault).to_owned(),
        };
        let combo = egui::ComboBox::from_id_salt("camdeck.settings.decode_adapter")
            .selected_text(shown.as_str())
            .width(220.0)
            .show_ui(ui, |ui| {
                let default = i18n::t(Key::SettingsDecodeAdapterDefault);
                // Clicking it while a missing GPU is saved clears that stale id.
                if ui.selectable_label(on_default, default).clicked() && saved.is_some() {
                    msgs.push(Msg::SetDecodeAdapter(None));
                }
                for (adapter, label) in adapters.iter().zip(labels) {
                    let picked = found.is_some() && saved == Some(adapter.id.as_str());
                    if ui.selectable_label(picked, label).clicked() && !picked {
                        msgs.push(Msg::SetDecodeAdapter(Some(adapter.id.clone())));
                    }
                }
            });
        // Named like the row, with the choice as its value and the "not found" note as its
        // description, for a screen reader.
        ui.ctx().accesskit_node_builder(combo.response.id, |node| {
            node.set_label(row);
            node.set_value(shown.as_str());
            if let Some(note) = missing_note {
                node.set_description(note);
            }
        });
    });
}

/// A small muted line under the Decoding rows. A warning (the GPU was asked for and a camera
/// fell back) takes the warning colour; the text says it too. Announced politely when it changes.
pub(super) fn decode_status_line(ui: &mut egui::Ui, text: &str, warning: bool) {
    let p = theme::palette();
    let color = if warning { p.warning } else { p.text_muted };
    let resp = ui.label(
        RichText::new(text)
            .font(theme::font(text::CAPTION))
            .color(color),
    );
    ui.add_space(theme::SETTINGS_ROW_PAD);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(text.to_owned());
        node.set_live(egui::accesskit::Live::Polite);
    });
}

/// The Sharper zoom row's segmented control (`Auto | Off`, ADR-0053).
pub(super) fn sharper_zoom_controls(ui: &mut egui::Ui, current: SharperZoom, msgs: &mut Vec<Msg>) {
    let opts = [
        (
            SharperZoom::Auto,
            None,
            i18n::t(Key::SettingsSharperZoomAuto),
        ),
        (SharperZoom::Off, None, i18n::t(Key::SettingsSharperZoomOff)),
    ];
    if let Some(mode) =
        theme::segmented_control(ui, "camdeck.settings.sharper_zoom", Some(current), &opts)
    {
        msgs.push(Msg::SetSharperZoom(mode));
    }
}

pub(super) const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// The rows of the Advanced section: Eco mode (first), decode mode, log level and data folder.
pub(super) fn advanced_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    theme::settings_group(ui, |ui| {
        let mut eco = state.settings.eco;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsEco),
            Some(i18n::t(Key::SettingsEcoHint)),
            &mut eco,
        )
        .changed()
        {
            msgs.push(Msg::SetEco(eco));
        }
        theme::settings_divider(ui);
        decoding_rows(ui, state, msgs);
        theme::settings_divider(ui);
        let sharp_w = theme::segmented_width(
            ui,
            &[
                (None, i18n::t(Key::SettingsSharperZoomAuto)),
                (None, i18n::t(Key::SettingsSharperZoomOff)),
            ],
        );
        theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsSharperZoom),
            Some(i18n::t(Key::SettingsSharperZoomTooltip)),
            sharp_w,
            |ui, _rev| {
                sharper_zoom_controls(ui, state.settings.sharper_zoom, msgs);
            },
        );
        theme::settings_divider(ui);
        let mut mute_talk = state.settings.mute_live_while_talking;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMuteWhileTalking),
            Some(i18n::t(Key::SettingsMuteWhileTalkingHint)),
            &mut mute_talk,
        )
        .changed()
        {
            msgs.push(Msg::SetMuteLiveWhileTalking(mute_talk));
        }
        theme::settings_divider(ui);

        let current = state.settings.log_level.as_deref();
        theme::settings_row(
            ui,
            i18n::t(Key::SettingsLogLevel),
            Some(i18n::t(Key::SettingsLogRestartTip)),
            |ui| {
                let shown = current.unwrap_or(i18n::t(Key::SettingsLogDefault));
                let combo = egui::ComboBox::from_id_salt("camdeck.settings.log_level")
                    .selected_text(shown)
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        let default_picked = ui
                            .selectable_label(current.is_none(), i18n::t(Key::SettingsLogDefault))
                            .clicked();
                        if default_picked && current.is_some() {
                            msgs.push(Msg::SetLogLevel(None));
                        }
                        for level in LOG_LEVELS {
                            if ui.selectable_label(current == Some(level), level).clicked()
                                && current != Some(level)
                            {
                                msgs.push(Msg::SetLogLevel(Some(level.to_owned())));
                            }
                        }
                    });
                // Named like the row, with the choice as its value, for a screen reader.
                ui.ctx().accesskit_node_builder(combo.response.id, |node| {
                    node.set_label(i18n::t(Key::SettingsLogLevel));
                    node.set_value(shown);
                    node.set_description(i18n::t(Key::SettingsLogRestartTip));
                });
            },
        );
        theme::settings_divider(ui);

        // A path has no fixed length, so it goes under its label and wraps instead of pushing the
        // label out of the row.
        theme::settings_row_stacked(ui, i18n::t(Key::SettingsDataDir), None, |ui| {
            ui.label(
                RichText::new(dialogs.data_dir.root().display().to_string())
                    .font(egui::FontId::new(
                        text::CAPTION,
                        egui::FontFamily::Monospace,
                    ))
                    .color(pal.text_muted),
            );
        });
    });
}
