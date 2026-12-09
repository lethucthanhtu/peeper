//! Settings > Notifications: general switches, Do Not Disturb, event kinds and cameras.

use eframe::egui::{self, RichText};

use camdeck_core::caps::EventKind;

use crate::camera_label::camera_labels_for;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, space, text};

/// The start and end time pickers of the Do Not Disturb row, inside the right-aligned control
/// slot of [`theme::settings_row`]. Returns true when a value changed. The slot lays widgets out
/// right to left, so they are added in reverse to read `HH:MM → HH:MM`.
pub(super) fn dnd_range_controls(
    ui: &mut egui::Ui,
    dnd: &mut camdeck_config::model::DndSchedule,
) -> bool {
    let mut changed = false;
    let p = theme::palette();
    let mut pick = |ui: &mut egui::Ui, v: &mut u8, max: u8| {
        changed |= ui
            .add(
                egui::DragValue::new(v)
                    .range(0..=max)
                    .custom_formatter(|n, _| format!("{:02}", n.round() as u8)),
            )
            .changed();
    };
    pick(ui, &mut dnd.end.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.end.0, 23);
    icons::glyph(ui, Icon::ArrowRight, 13.0, p.text_muted);
    pick(ui, &mut dnd.start.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.start.0, 23);
    changed
}

/// The event kinds of Settings > Notifications, in their groups (ui-dna §3.7: grouped rows).
/// Every [`EventKind::KNOWN`] kind and `Other` sits in exactly one group.
pub(crate) fn notification_kind_groups() -> [(Key, Vec<EventKind>); 4] {
    use EventKind as K;
    [
        (
            Key::SettingsNotificationsGroupPeople,
            vec![
                K::Motion,
                K::Person,
                K::Vehicle,
                K::Pet,
                K::Face,
                K::LineCrossing,
                K::Intrusion,
                K::Pir,
            ],
        ),
        (
            Key::SettingsNotificationsGroupSound,
            vec![K::Sound, K::BabyCry, K::Doorbell, K::DoorContact],
        ),
        (
            Key::SettingsNotificationsGroupSafety,
            vec![K::Emergency, K::Smoke, K::Gas, K::WaterLeak, K::Tamper],
        ),
        (
            Key::SettingsNotificationsGroupSystem,
            vec![
                K::SceneChange,
                K::VideoLoss,
                K::LowBattery,
                K::Storage,
                K::Offline,
                K::Online,
                K::Privacy,
                K::Defence,
                K::Other("".into()),
            ],
        ),
    ]
}

/// A muted one-line explanation under a section heading.
pub(super) fn section_hint(ui: &mut egui::Ui, hint: &str) {
    ui.label(
        RichText::new(hint)
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    );
    ui.add_space(space::XS);
}

/// Settings > Notifications: General (on/off, Do Not Disturb, At startup), one card per group
/// of event kinds, then the per-camera switches.
pub(super) fn notifications_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    use camdeck_config::model::StartupNotify;

    let mut notif_cfg = state.settings.notifications.clone();
    let mut notif_changed = false;

    theme::section_heading(ui, i18n::t(Key::SettingsNotificationsGeneral));
    theme::settings_group(ui, |ui| {
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsNotificationsEnabled),
            Some(i18n::t(Key::SettingsNotificationsEnabledHint)),
            &mut notif_cfg.enabled,
        )
        .changed()
        {
            notif_changed = true;
        }

        if notif_cfg.enabled {
            theme::settings_divider(ui);
            let mut dnd_enabled = notif_cfg.dnd.is_some();
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsNotificationsDnd),
                Some(i18n::t(Key::SettingsNotificationsDndHint)),
                &mut dnd_enabled,
            )
            .changed()
            {
                if dnd_enabled {
                    notif_cfg.dnd = Some(camdeck_config::model::DndSchedule {
                        start: (22, 0),
                        end: (7, 0),
                    });
                } else {
                    notif_cfg.dnd = None;
                }
                notif_changed = true;
            }

            if let Some(dnd) = &mut notif_cfg.dnd {
                theme::settings_divider(ui);
                theme::settings_row(
                    ui,
                    i18n::t(Key::SettingsNotificationsDndRange),
                    None,
                    |ui| {
                        if dnd_range_controls(ui, dnd) {
                            notif_changed = true;
                        }
                    },
                );
            }

            theme::settings_divider(ui);
            let summary = i18n::t(Key::SettingsNotificationsAtStartupSummary);
            let nothing = i18n::t(Key::SettingsNotificationsAtStartupNothing);
            let opts = [
                (StartupNotify::Summary, None, summary),
                (StartupNotify::Nothing, None, nothing),
            ];
            let w = theme::segmented_width(ui, &[(None, summary), (None, nothing)]);
            if let Some(mode) = theme::settings_row_fit(
                ui,
                i18n::t(Key::SettingsNotificationsAtStartup),
                Some(i18n::t(Key::SettingsNotificationsAtStartupHint)),
                w,
                |ui, _| {
                    theme::segmented_control_named(
                        ui,
                        "camdeck.settings.notif_startup",
                        i18n::t(Key::SettingsNotificationsAtStartup),
                        Some(notif_cfg.at_startup),
                        &opts,
                    )
                },
            ) && mode != notif_cfg.at_startup
            {
                notif_cfg.at_startup = mode;
                notif_changed = true;
            }
        }
    });

    if notif_cfg.enabled {
        ui.add_space(space::MD);
        theme::section_heading(ui, i18n::t(Key::SettingsNotificationsKinds));
        section_hint(ui, i18n::t(Key::SettingsNotificationsKindsHint));
        for (gi, (group, kinds)) in notification_kind_groups().iter().enumerate() {
            if gi > 0 {
                ui.add_space(space::SM);
            }
            ui.label(
                RichText::new(i18n::t(*group))
                    .font(theme::font(text::BODY_SM))
                    .color(theme::palette().text_muted)
                    .strong(),
            );
            ui.add_space(space::XS);
            theme::settings_group(ui, |ui| {
                for (i, kind) in kinds.iter().enumerate() {
                    if i > 0 {
                        theme::settings_divider(ui);
                    }
                    let key = kind.filter_key();
                    let mut enabled = notif_cfg.kind_enabled(key);
                    if theme::toggle_row(
                        ui,
                        i18n::event_kind_label(kind),
                        Some(i18n::event_kind_desc(kind)),
                        &mut enabled,
                    )
                    .changed()
                    {
                        notif_cfg.set_kind_enabled(key, enabled);
                        notif_changed = true;
                    }
                }
            });
        }

        if !state.cameras.is_empty() {
            ui.add_space(space::MD);
            theme::section_heading(ui, i18n::t(Key::SettingsNotificationsCameras));
            section_hint(ui, i18n::t(Key::SettingsNotificationsCamerasHint));
            // Two cameras may share a name; the shared helper tells them apart.
            let cam_ids: Vec<_> = state.cameras.iter().map(|c| c.id.clone()).collect();
            let cam_labels = camera_labels_for(state, &cam_ids);
            theme::settings_group(ui, |ui| {
                for (idx, (cam, name)) in state.cameras.iter().zip(&cam_labels).enumerate() {
                    if idx > 0 {
                        theme::settings_divider(ui);
                    }
                    let cam_id_str = cam.id.as_str();
                    let mut enabled = notif_cfg.cameras.get(cam_id_str).copied().unwrap_or(true);
                    if theme::toggle_row(ui, name, None, &mut enabled).changed() {
                        notif_cfg.cameras.insert(cam_id_str.to_string(), enabled);
                        notif_changed = true;
                    }
                }
            });
        }
    }

    if notif_changed {
        msgs.push(Msg::SetNotificationConfig(notif_cfg));
    }
}
