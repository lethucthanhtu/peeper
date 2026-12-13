//! The device list of a signed-in account: pending devices, the ones that sync, the recovery code.

use eframe::egui::{self, RichText};

use super::super::icons::Icon;
use super::super::theme::{self, space, text};
use super::form::SyncForm;
use super::widgets::{confirm, describe, hint, polite};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::sync_flow::{DeviceNotice, KeyAction, KeyView, SyncFlow};

/// The devices on the account: new ones to approve, the ones that sync, and the recovery code.
pub(super) fn devices(
    ui: &mut egui::Ui,
    sync: &SyncFlow,
    view: &KeyView,
    form: &mut SyncForm,
    msgs: &mut Vec<Msg>,
) {
    let idle = !sync.key_busy;
    if let Some(notice) = &sync.device_notice {
        device_notice(ui, notice, msgs);
    }
    for pending in &view.pending {
        theme::settings_divider(ui);
        let title = i18n::sync_pending_title(&pending.name);
        // Approving needs the code: until the new device shows it, there is nothing to match.
        let words = match &pending.code {
            Some(code) => i18n::sync_pending_hint(code),
            None => i18n::t(Key::SyncPendingWaiting).to_owned(),
        };
        theme::settings_row(ui, &title, Some(&words), |ui| {
            // Right to left: Approve sits rightmost and is placed first.
            let approve = theme::add_button(
                ui,
                theme::ButtonKind::Primary,
                i18n::t(Key::SyncApprove),
                idle && pending.code.is_some(),
            );
            describe(ui, &approve, &format!("{title}. {words}"));
            if approve.clicked() {
                form.close_questions();
                msgs.push(Msg::SyncKeyAction(KeyAction::Approve(pending.id.clone())));
            }
            if pending.code.is_none() {
                let check = theme::add_button(
                    ui,
                    theme::ButtonKind::Secondary,
                    i18n::t(Key::SyncApprovalCheck),
                    idle,
                );
                describe(ui, &check, &title);
                if check.clicked() {
                    form.close_questions();
                    msgs.push(Msg::SyncRefreshDevices);
                }
            }
            let deny = theme::add_button(
                ui,
                theme::ButtonKind::Secondary,
                i18n::t(Key::SyncDeny),
                idle,
            );
            describe(ui, &deny, &title);
            if deny.clicked() {
                form.ask_deny(&pending.id);
            }
        });
        if form.confirm_deny.as_deref() == Some(pending.id.as_str()) {
            match confirm(
                ui,
                &mut form.focus_cancel,
                i18n::t(Key::SyncDenyAsk),
                i18n::t(Key::SyncDeny),
                |_| {},
            ) {
                Some(true) => {
                    form.confirm_deny = None;
                    msgs.push(Msg::SyncKeyAction(KeyAction::Deny(pending.id.clone())));
                }
                Some(false) => form.confirm_deny = None,
                None => {}
            }
        }
    }
    theme::settings_divider(ui);
    theme::settings_row(
        ui,
        i18n::t(Key::SyncDevicesTitle),
        Some(i18n::t(Key::SyncDevicesHint)),
        |_| {},
    );
    // Removing a device is not only a removal: the others get a new recovery code.
    hint(ui, i18n::t(Key::SyncDevicesRemoveNote));
    for device in &view.devices {
        if device.this_device {
            theme::settings_row(ui, &i18n::sync_this_device(&device.name), None, |_| {});
            continue;
        }
        theme::settings_row(ui, &device.name, None, |ui| {
            let remove = theme::icon_text_button(
                ui,
                theme::ButtonKind::Ghost,
                Some(Icon::Trash),
                i18n::t(Key::SyncRemoveDevice),
                true,
                idle,
            );
            describe(ui, &remove, &device.name);
            if remove.clicked() {
                form.ask_remove(&device.id);
            }
        });
        if form.confirm_remove.as_deref() == Some(device.id.as_str()) {
            match confirm(
                ui,
                &mut form.focus_cancel,
                &i18n::sync_remove_ask(&device.name),
                i18n::t(Key::SyncRemoveDevice),
                |_| {},
            ) {
                Some(true) => {
                    form.confirm_remove = None;
                    msgs.push(Msg::SyncKeyAction(KeyAction::Remove(device.id.clone())));
                }
                Some(false) => form.confirm_remove = None,
                None => {}
            }
        }
    }
    theme::settings_divider(ui);
    theme::settings_row(
        ui,
        i18n::t(Key::SyncRecoverField),
        Some(i18n::t(Key::SyncRegenerateHint)),
        |ui| {
            if theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                Some(Icon::Refresh),
                i18n::t(Key::SyncRegenerate),
                true,
                idle,
            )
            .clicked()
            {
                form.ask_regenerate();
            }
        },
    );
    if form.confirm_regenerate {
        match confirm(
            ui,
            &mut form.focus_cancel,
            i18n::t(Key::SyncRegenerateAsk),
            i18n::t(Key::SyncRegenerateConfirm),
            |_| {},
        ) {
            Some(true) => {
                form.confirm_regenerate = false;
                msgs.push(Msg::SyncKeyAction(KeyAction::RegenerateRecovery));
            }
            Some(false) => form.confirm_regenerate = false,
            None => {}
        }
    }
}

/// "Devices changed": a device left or joined since this PC last looked. A removal nobody here
/// made may mean a key fork (ADR-0051), so it stays until the user dismisses it.
pub(super) fn device_notice(ui: &mut egui::Ui, notice: &DeviceNotice, msgs: &mut Vec<Msg>) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let mut lines = Vec::new();
    if !notice.removed.is_empty() {
        lines.push(i18n::sync_devices_removed(&notice.removed.join(", ")));
    }
    if !notice.added.is_empty() {
        lines.push(i18n::sync_mode::new_device_signed_in(
            &notice.added.join(", "),
        ));
    }
    let words = lines.join(" ");
    let p = theme::palette();
    let label = ui.add(
        egui::Label::new(
            RichText::new(&words)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    polite(ui, &label);
    ui.add_space(space::XS);
    let seen = theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        None,
        i18n::t(Key::SyncNoticeSeen),
        true,
        true,
    );
    describe(
        ui,
        &seen,
        &format!("{}. {words}", i18n::t(Key::SyncNoticeSeen)),
    );
    if seen.clicked() {
        msgs.push(Msg::SyncDeviceNoticeSeen);
    }
    ui.add_space(space::SM);
}
