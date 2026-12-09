//! Rendering of the bridges dialog: rows, accounts and cloud cameras.

use super::*;

pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    cloud: &CloudSnapshot,
    mem: &mut BridgesState,
) -> Vec<Msg> {
    modal::show_inline(
        ui,
        "camdeck.bridges.inline",
        mem,
        |ui, mem| show_body(ui, state, dialogs, cloud, mem),
        |ui, _mem, mut msgs| {
            msgs.extend(show_footer(ui));
            msgs
        },
    )
}

pub fn show_footer(ui: &mut egui::Ui) -> Vec<Msg> {
    let clicked = theme::dialog_actions(ui, &[DialogAction::secondary(i18n::t(i18n::Key::Close))]);
    if clicked == Some(0) {
        vec![Msg::CloseDialog]
    } else {
        Vec::new()
    }
}

/// How a bridge's supervisor state reads at a glance: green when running, amber while it comes
/// up or backs off, red when it failed, grey when it is off.
pub(super) fn bridge_tone(s: Option<BridgeState>) -> StatusTone {
    match s {
        Some(BridgeState::Running) => StatusTone::Good,
        Some(BridgeState::Starting | BridgeState::Backoff(_)) => StatusTone::Warn,
        Some(BridgeState::Crashed | BridgeState::Incompatible) => StatusTone::Bad,
        Some(BridgeState::Disabled) | None => StatusTone::Idle,
    }
}

/// A wrapped line of muted body text, the dialog's helper voice.
pub(super) fn muted(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme::font(theme::text::BODY_SM))
                .color(theme::palette().text_muted),
        )
        .wrap(),
    )
}

/// One row of a card: `left` takes the width the `right` controls leave over (so its text wraps
/// instead of running under them), `right` sits flush with the right edge. Controls in `right`
/// are added from the outside in.
pub(super) fn split_row<R>(
    ui: &mut egui::Ui,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let out = right(ui);
            let width = ui.available_width().max(0.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(width);
                left(ui);
            });
            out
        })
        .inner
    })
    .inner
}

pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    cloud: &CloudSnapshot,
    mem: &mut BridgesState,
) -> Vec<Msg> {
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    let mut msgs = Vec::new();

    if mem.rows.is_none() {
        mem.rows = Some(scan(dialogs.bridges_root));
    }
    muted(ui, i18n::t(i18n::Key::BridgesHelper));
    ui.add_space(space::SM);
    let refresh = theme::icon_text_button(
        ui,
        ButtonKind::Secondary,
        Some(Icon::Refresh),
        i18n::t(i18n::Key::Refresh),
        true,
        true,
    );
    if refresh.clicked() {
        mem.rows = Some(scan(dialogs.bridges_root));
    }
    let rows = mem.rows.clone().unwrap_or_default();
    if rows.is_empty() {
        theme::focus_if(ui, &refresh, std::mem::take(&mut mem.focus_first));
        ui.add_space(space::SM);
        muted(ui, i18n::t(i18n::Key::BridgesNone));
    }
    for row in &rows {
        ui.add_space(space::MD);
        let more = theme::settings_group(ui, |ui| {
            bridge_row(ui, state, dialogs, cloud, mem, row, popup_was_open)
        });
        msgs.extend(more);
    }
    msgs
}

/// One bridge as a card: its name, state and switch, then the disabled hint, the accounts, the
/// cloud cameras and the sign-in entry.
pub(super) fn bridge_row(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    cloud: &CloudSnapshot,
    mem: &mut BridgesState,
    row: &Row,
    popup_was_open: bool,
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let cfg = state.settings.bridges.get(&row.id);
    let bridge_state = (dialogs.bridge_states)(&row.id);
    ui.push_id(&row.id, |ui| {
        ui.add_space(space::SM);
        let mut enabled = cfg.is_some_and(|c| c.enabled);
        let title = format!("{} {}", row.name, row.version);
        split_row(
            ui,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(&row.name)
                            .font(theme::font(theme::text::BODY))
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(&row.version)
                            .font(theme::font(theme::text::CAPTION))
                            .color(p.text_faint),
                    );
                });
            },
            |ui| {
                let switch = theme::toggle_switch(ui, &mut enabled, title.trim());
                // A sidebar bridge row opens the dialog on its own card; an unknown id falls
                // back to the first card.
                let target = state.dialogs.bridge_focus.as_deref().filter(|f| {
                    mem.rows
                        .as_ref()
                        .is_some_and(|rows| rows.iter().any(|r| r.id == *f))
                });
                let focus_here = mem.focus_first && target.is_none_or(|t| t == row.id);
                if focus_here {
                    mem.focus_first = false;
                    switch.scroll_to_me(Some(egui::Align::Center));
                }
                theme::focus_if(ui, &switch, focus_here);
                if switch.changed() {
                    msgs.push(Msg::BridgeEnable(row.id.clone(), enabled));
                }
                theme::status_chip(ui, bridge_tone(bridge_state), &state_label(bridge_state));
            },
        );

        if let Some(path) = log_path_if_disabled(&dialogs.data_dir.logs(), &row.id, bridge_state) {
            ui.add_space(space::XS);
            split_row(
                ui,
                |ui| {
                    muted(ui, i18n::t(i18n::Key::BridgeDisabledHint))
                        .on_hover_text(i18n::bridge_log_tooltip(&path));
                },
                |ui| {
                    if theme::icon_text_button(
                        ui,
                        ButtonKind::Secondary,
                        Some(Icon::Refresh),
                        i18n::retry(),
                        true,
                        true,
                    )
                    .clicked()
                    {
                        msgs.push(Msg::BridgeRetry(row.id.clone()));
                    }
                },
            );
        }

        let accounts = cfg.map(|c| c.accounts.as_slice()).unwrap_or_default();
        let link = account_link(
            bridge_state,
            cloud.devices.iter().any(|d| d.bridge_id == row.id),
        );
        if !accounts.is_empty() {
            theme::settings_divider(ui);
            ui.add_space(space::SM);
            theme::section_heading(ui, i18n::t(i18n::Key::BridgesAccountsHeading));
            for (i, account) in accounts.iter().enumerate() {
                if i > 0 {
                    theme::settings_divider(ui);
                }
                ui.push_id(&account.account_id, |ui| {
                    ui.add_space(space::XS);
                    ui.label(
                        RichText::new(
                            account
                                .display_name
                                .as_deref()
                                .unwrap_or(&account.account_id),
                        )
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text),
                    );
                    ui.add_space(space::XS);
                    ui.horizontal_wrapped(|ui| {
                        for op in account_actions(link) {
                            let (kind, label) = match op {
                                AccountOp::Connect => {
                                    (ButtonKind::Secondary, i18n::t(i18n::Key::BridgeConnect))
                                }
                                AccountOp::Disconnect => {
                                    (ButtonKind::Secondary, i18n::t(i18n::Key::BridgeDisconnect))
                                }
                                AccountOp::Logout => {
                                    (ButtonKind::Danger, i18n::t(i18n::Key::BridgeSignOut))
                                }
                            };
                            if theme::add_button(ui, kind, label, true).clicked() {
                                msgs.push(Msg::BridgeAccount(
                                    row.id.clone(),
                                    account.account_id.clone(),
                                    op,
                                ));
                            }
                        }
                    });
                    ui.add_space(space::XS);
                });
            }
        }

        if row.login.has_accounts() {
            theme::settings_divider(ui);
            ui.add_space(space::SM);
            // With accounts listed this adds another one, so it is not a second "Connect".
            let label = if accounts.is_empty() {
                i18n::t(i18n::Key::BridgeSignIn)
            } else {
                i18n::t(i18n::Key::BridgeAddAccount)
            };
            if theme::icon_text_button(
                ui,
                ButtonKind::Secondary,
                Some(Icon::Plus),
                label,
                true,
                true,
            )
            .clicked()
            {
                msgs.push(Msg::BridgeLoginStart(row.id.clone()));
            }
            login_form(
                ui,
                dialogs,
                mem,
                &row.id,
                row.login,
                popup_was_open,
                &mut msgs,
            );
        }

        cloud_devices(ui, state, cloud, &row.id, &mut msgs);
        ui.add_space(space::SM);
    });
    msgs
}

/// The cameras a bridge lists, one row each: a dot for online or not, the name with its model
/// and abilities, and what can be done with it on the right.
pub(super) fn cloud_devices(
    ui: &mut egui::Ui,
    state: &AppState,
    cloud: &CloudSnapshot,
    bridge_id: &str,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    let devices: Vec<&CloudDeviceView> = cloud
        .devices
        .iter()
        .filter(|d| d.bridge_id == bridge_id)
        .collect();
    if devices.is_empty() {
        return;
    }
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    theme::section_heading(ui, i18n::t(i18n::Key::BridgesCloudHeading));
    for (i, d) in devices.into_iter().enumerate() {
        if i > 0 {
            theme::settings_divider(ui);
        }
        ui.push_id(i, |ui| {
            ui.add_space(space::XS);
            split_row(
                ui,
                |ui| {
                    ui.horizontal(|ui| {
                        let tone = if d.online {
                            StatusTone::Good
                        } else {
                            StatusTone::Idle
                        };
                        theme::status_dot(ui, tone).on_hover_text(i18n::cloud_online(d.online));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(state.display_name(&d.id))
                                    .font(theme::font(theme::text::BODY_SM))
                                    .color(p.text),
                            );
                            let mut facts = vec![i18n::cloud_online(d.online).to_owned()];
                            facts.extend(d.model.clone());
                            if d.ptz {
                                facts.push(i18n::cloud_has_ptz().to_owned());
                            }
                            ui.label(
                                RichText::new(facts.join(" \u{b7} "))
                                    .font(theme::font(theme::text::CAPTION))
                                    .color(p.text_muted),
                            );
                        });
                    });
                },
                |ui| {
                    let in_grid = state.camera(&d.id).is_some();
                    match cloud_row_state(d.serial.as_deref(), in_grid, &cloud.lan) {
                        CloudRowState::Addable => {
                            if theme::icon_text_button(
                                ui,
                                ButtonKind::Secondary,
                                Some(Icon::Plus),
                                i18n::cloud_add(),
                                true,
                                true,
                            )
                            .on_hover_text(i18n::cloud_add_tooltip())
                            .clicked()
                            {
                                msgs.push(Msg::AddCamera(cloud_camera(d)));
                            }
                        }
                        CloudRowState::InGrid => {
                            ui.label(
                                RichText::new(i18n::cloud_in_grid())
                                    .font(theme::font(theme::text::CAPTION))
                                    .color(p.text_muted),
                            );
                        }
                        CloudRowState::MatchesLan(lan_id) => {
                            ui.label(
                                RichText::new(i18n::cloud_matches_lan(
                                    &state.display_name(&lan_id),
                                ))
                                .font(theme::font(theme::text::CAPTION))
                                .color(p.text_muted),
                            )
                            .on_hover_text(i18n::cloud_matches_lan_tooltip());
                        }
                    }
                },
            );
            ui.add_space(space::XS);
        });
    }
}
