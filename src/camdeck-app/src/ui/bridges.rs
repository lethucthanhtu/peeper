//! UI: bridges.
//!
//! One row per bridge manifest: enable switch, state, accounts and the login form.
//!
//! Secrets typed in the login form live in dialog memory only until Submit or Cancel, then they
//! are moved into the message (or dropped) and the buffers are emptied.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, RichText};
use secrecy::SecretString;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_bridge::host::manifest::{LoginKind, discover};
use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_bridge::host::{FieldKind, LoginImage, LoginStep};
use camdeck_config::model::CameraConfig;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::sync::lock;

use super::icons::Icon;
use super::theme::{self, ButtonKind, DialogAction, StatusTone, space};
use super::{DialogContext, modal};
use crate::i18n;
use crate::state::{AccountOp, AppState, Msg};
use crate::wiring::serials_match;

/// Looks up the live supervisor state of a bridge by id.
pub type StateLookup = Arc<dyn Fn(&str) -> Option<BridgeState> + Send + Sync>;

/// A device a bridge lists, as the dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDeviceView {
    pub bridge_id: String,
    /// `bridge:<bridge>:<vendor id>`.
    pub id: DeviceId,
    pub name: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub online: bool,
    pub ptz: bool,
}

/// A running LAN camera, for matching cloud devices against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanCamera {
    pub id: DeviceId,
    pub name: String,
    pub serial: Option<String>,
}

/// What the bridges dialog shows besides the bridge rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudSnapshot {
    pub devices: Vec<CloudDeviceView>,
    pub lan: Vec<LanCamera>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudRowState {
    Addable,
    InGrid,
    /// Matched to an existing LAN camera by serial, so its video stays on the LAN tile.
    MatchesLan(DeviceId),
}

/// A device that is the same camera as a LAN camera (same serial) never gets its own tile;
/// else one that has a tile already is on the grid; else it can be added.
pub fn cloud_row_state(serial: Option<&str>, in_grid: bool, lan: &[LanCamera]) -> CloudRowState {
    let twin = serial.and_then(|s| {
        lan.iter()
            .find(|c| c.serial.as_deref().is_some_and(|l| serials_match(l, s)))
    });
    match twin {
        Some(c) => CloudRowState::MatchesLan(c.id.clone()),
        None if in_grid => CloudRowState::InGrid,
        None => CloudRowState::Addable,
    }
}

/// What the dialog can tell about an account's link to its bridge. There is no per-account flag
/// in the UI state, so it comes from the bridge's state and whether the bridge lists cameras.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountLink {
    /// The bridge is not running, so it cannot connect or disconnect anything.
    BridgeDown,
    /// The bridge runs and lists cameras: the account is connected.
    Connected,
    /// The bridge runs and lists none: the account is not connected (or has no cameras yet).
    NotConnected,
}

pub fn account_link(bridge: Option<BridgeState>, lists_cameras: bool) -> AccountLink {
    match bridge {
        Some(BridgeState::Running) if lists_cameras => AccountLink::Connected,
        Some(BridgeState::Running) => AccountLink::NotConnected,
        _ => AccountLink::BridgeDown,
    }
}

/// The actions an account offers, in button order: only the ones that make sense now. "Connect"
/// is hidden for a connected account and "Disconnect" for one that is not; with the bridge down
/// neither can work. "Sign out" is always there so an account can be removed.
pub fn account_actions(link: AccountLink) -> Vec<AccountOp> {
    match link {
        AccountLink::BridgeDown => vec![AccountOp::Logout],
        AccountLink::Connected => vec![AccountOp::Disconnect, AccountOp::Logout],
        AccountLink::NotConnected => vec![AccountOp::Connect, AccountOp::Logout],
    }
}

/// The camera that the cloud "Add" button adds: provider `bridge:<bridge>`, no host.
fn cloud_camera(d: &CloudDeviceView) -> CameraConfig {
    CameraConfig::new(
        d.id.clone(),
        d.name.clone(),
        ProviderId::bridge(&d.bridge_id),
        PresetKey::from("generic"),
        "",
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginFormField {
    pub name: String,
    pub label: String,
    pub secret: bool,
    /// The CAPTCHA picture shown above the field.
    pub image: Option<LoginImage>,
}

pub fn login_form_fields(step: &LoginStep) -> Option<(Vec<LoginFormField>, Option<String>)> {
    let LoginStep::UserInput { fields, error, .. } = step else {
        return None;
    };
    let fields = fields
        .iter()
        .map(|f| LoginFormField {
            name: f.name.clone(),
            label: f.label.clone(),
            secret: f.kind == FieldKind::Secret,
            image: (f.kind == FieldKind::Captcha)
                .then(|| f.image.clone())
                .flatten(),
        })
        .collect();
    Some((fields, error.clone()))
}

/// Moves every field's buffer into a secret value, leaving the buffers empty.
pub fn take_login_values(
    fields: &[LoginFormField],
    buffers: &mut HashMap<String, String>,
) -> BTreeMap<String, SecretString> {
    fields
        .iter()
        .map(|f| {
            let value = buffers
                .get_mut(&f.name)
                .map(std::mem::take)
                .unwrap_or_default();
            (f.name.clone(), SecretString::from(value))
        })
        .collect()
}

/// Empties the CAPTCHA answers, so the bridge sends a new picture instead of checking one.
pub fn take_refresh_values(
    fields: &[LoginFormField],
    buffers: &mut HashMap<String, String>,
) -> BTreeMap<String, SecretString> {
    for f in fields.iter().filter(|f| f.image.is_some()) {
        if let Some(buf) = buffers.get_mut(&f.name) {
            buf.clear();
        }
    }
    take_login_values(fields, buffers)
}

const CAPTCHA_MAX_SIDE: u32 = 1024;

/// Decodes a CAPTCHA picture; `None` when it is not a small PNG or JPEG.
pub fn decode_login_image(image: &LoginImage) -> Option<egui::ColorImage> {
    let bytes = B64.decode(&image.data).ok()?;
    crate::picture_cache::decode_color_image(&bytes, &image.mime, CAPTCHA_MAX_SIDE)
}

/// The decoded CAPTCHA of one bridge's sign-in. A new picture only arrives in answer to a
/// submit, and every submit drops this entry, so the login id is enough to tell pictures
/// apart without hashing the image each frame.
struct CaptchaTexture {
    login_id: String,
    texture: Option<egui::TextureHandle>,
}

fn captcha_texture(
    ctx: &egui::Context,
    cache: &mut HashMap<String, CaptchaTexture>,
    bridge_id: &str,
    login_id: &str,
    image: &LoginImage,
) -> Option<egui::TextureHandle> {
    if cache.get(bridge_id).is_none_or(|c| c.login_id != login_id) {
        let texture = decode_login_image(image).map(|img| {
            ctx.load_texture(
                format!("captcha-{bridge_id}"),
                img,
                egui::TextureOptions::LINEAR,
            )
        });
        cache.insert(
            bridge_id.to_owned(),
            CaptchaTexture {
                login_id: login_id.to_owned(),
                texture,
            },
        );
    }
    cache.get(bridge_id).and_then(|c| c.texture.clone())
}

/// The log file to point the user at when a bridge was disabled after repeated crashes.
fn log_path_if_disabled(logs: &Path, id: &str, s: Option<BridgeState>) -> Option<PathBuf> {
    (s == Some(BridgeState::Disabled)).then(|| logs.join(format!("bridge-{id}.log")))
}

fn state_label(s: Option<BridgeState>) -> String {
    use i18n::Key;
    match s {
        None => i18n::t(Key::BridgeStateNotRunning).to_owned(),
        Some(BridgeState::Starting) => i18n::t(Key::BridgeStateStarting).to_owned(),
        Some(BridgeState::Running) => i18n::t(Key::BridgeStateRunning).to_owned(),
        Some(BridgeState::Incompatible) => i18n::t(Key::BridgeStateIncompatible).to_owned(),
        Some(BridgeState::Crashed) => i18n::t(Key::BridgeStateCrashed).to_owned(),
        Some(BridgeState::Backoff(d)) => i18n::bridge_backoff(d.as_secs()),
        Some(BridgeState::Disabled) => i18n::t(Key::BridgeStateDisabled).to_owned(),
    }
}

#[derive(Clone)]
struct Row {
    id: String,
    /// The manifest's `display_name`.
    name: String,
    version: String,
    login: LoginKind,
}

/// The label of the main sign-in entry: the bridge's name when exactly one installed bridge
/// has accounts, a generic label otherwise.
fn sign_in_label(rows: &[Row]) -> String {
    let mut with_accounts = rows.iter().filter(|r| r.login.has_accounts());
    match (with_accounts.next(), with_accounts.next()) {
        (Some(only), None) => i18n::sign_in_to(&only.name),
        _ => i18n::sign_in_cloud().to_owned(),
    }
}

fn scan(root: &Path) -> Vec<Row> {
    discover(root, &|_| true)
        .into_iter()
        .map(|m| Row {
            id: m.id,
            name: m.display_name,
            version: m.version,
            login: m.login,
        })
        .collect()
}

#[derive(Default)]
pub struct BridgesState {
    rows: Option<Vec<Row>>,
    buffers: HashMap<String, HashMap<String, String>>,
    focus_first: bool,
    focused_login: HashMap<String, String>,
    captcha: HashMap<String, CaptchaTexture>,
}

impl std::fmt::Debug for BridgesState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgesState")
            .field("rows", &self.rows.as_ref().map(Vec::len))
            .field("buffers", &"<redacted>")
            .finish()
    }
}

impl BridgesState {
    /// The label of the empty-state sign-in button; scans `root` once, like the dialog.
    pub fn sign_in_label(&mut self, root: &Path) -> String {
        sign_in_label(self.rows.get_or_insert_with(|| scan(root)))
    }

    /// The installed bridges for the sidebar: id, name and whether they sign in to an account.
    pub fn infos(&mut self, root: &Path) -> Vec<super::side_bridges::BridgeInfo> {
        self.rows
            .get_or_insert_with(|| scan(root))
            .iter()
            .map(|r| super::side_bridges::BridgeInfo {
                id: r.id.clone(),
                name: r.name.clone(),
                needs_account: r.login.has_accounts(),
            })
            .collect()
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
    }

    fn forget_login(&mut self, bridge_id: &str) {
        self.focused_login.remove(bridge_id);
        self.captcha.remove(bridge_id);
    }

    pub fn clear_buffers(&mut self) {
        for fields in self.buffers.values_mut() {
            for value in fields.values_mut() {
                value.clear();
            }
        }
        self.buffers.clear();
        self.focused_login.clear();
        self.captcha.clear();
    }
}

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
fn bridge_tone(s: Option<BridgeState>) -> StatusTone {
    match s {
        Some(BridgeState::Running) => StatusTone::Good,
        Some(BridgeState::Starting | BridgeState::Backoff(_)) => StatusTone::Warn,
        Some(BridgeState::Crashed | BridgeState::Incompatible) => StatusTone::Bad,
        Some(BridgeState::Disabled) | None => StatusTone::Idle,
    }
}

/// A wrapped line of muted body text, the dialog's helper voice.
fn muted(ui: &mut egui::Ui, text: &str) -> egui::Response {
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
fn split_row<R>(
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
fn bridge_row(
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
fn cloud_devices(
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

fn login_form(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    mem: &mut BridgesState,
    id: &str,
    login: LoginKind,
    popup_was_open: bool,
    msgs: &mut Vec<Msg>,
) {
    let Some(step) = lock(dialogs.login_steps).get(id).cloned() else {
        mem.forget_login(id);
        return;
    };
    let LoginStep::UserInput { login_id, .. } = &step else {
        mem.forget_login(id);
        return;
    };
    let Some((fields, error)) = login_form_fields(&step) else {
        mem.forget_login(id);
        return;
    };
    let should_focus_login =
        mem.focused_login.get(id).map(String::as_str) != Some(login_id.as_str());
    if should_focus_login {
        mem.focused_login.insert(id.to_owned(), login_id.clone());
    }
    let pictures: Vec<Option<Option<egui::TextureHandle>>> = fields
        .iter()
        .map(|f| {
            f.image
                .as_ref()
                .filter(|_| login.shows_captcha())
                .map(|image| captcha_texture(ui.ctx(), &mut mem.captcha, id, login_id, image))
        })
        .collect();
    let bufs = mem.buffers.entry(id.to_owned()).or_default();
    let mut field_enter = false;
    let mut refresh = false;
    ui.add_space(space::SM);
    egui::Grid::new(("camdeck.bridges.login", id))
        .num_columns(2)
        .spacing([space::SM, space::SM])
        .show(ui, |ui| {
            for (i, (f, picture)) in fields.iter().zip(pictures).enumerate() {
                if let Some(texture) = picture {
                    ui.label("");
                    ui.horizontal(|ui| {
                        match texture {
                            Some(t) => {
                                ui.add(
                                    egui::Image::new(&t)
                                        .fit_to_original_size(1.5)
                                        .alt_text(i18n::captcha_alt()),
                                );
                            }
                            None => {
                                muted(ui, i18n::captcha_unreadable());
                            }
                        }
                        refresh |= theme::icon_text_button(
                            ui,
                            ButtonKind::Secondary,
                            Some(Icon::Refresh),
                            i18n::captcha_refresh(),
                            true,
                            true,
                        )
                        .clicked();
                    });
                    ui.end_row();
                }
                ui.label(
                    RichText::new(&f.label)
                        .font(theme::font(theme::text::BODY_SM))
                        .color(theme::palette().text_muted),
                );
                let buf = bufs.entry(f.name.clone()).or_default();
                let edit = ui.add(egui::TextEdit::singleline(buf).password(f.secret));
                if i == 0 {
                    theme::focus_if(ui, &edit, should_focus_login);
                }
                field_enter |= theme::text_edit_enter(ui, &edit);
                ui.end_row();
            }
        });
    if let Some(e) = error {
        ui.add_space(space::SM);
        theme::error_notice(ui, &e);
    }
    ui.add_space(space::SM);
    let actions = [
        DialogAction::secondary(i18n::cancel()),
        DialogAction::primary(i18n::t(i18n::Key::Submit)),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    if clicked == Some(0) {
        bufs.values_mut().for_each(String::clear);
        msgs.push(Msg::BridgeLoginCancel(id.to_owned()));
        lock(dialogs.login_steps).remove(id);
        mem.forget_login(id);
    } else if refresh {
        let values = take_refresh_values(&fields, bufs);
        msgs.push(Msg::BridgeLoginSubmit(id.to_owned(), values));
        lock(dialogs.login_steps).remove(id);
        mem.captcha.remove(id);
    } else if clicked == Some(1) || theme::dialog_enter(ui, field_enter, popup_was_open) {
        let values = take_login_values(&fields, bufs);
        msgs.push(Msg::BridgeLoginSubmit(id.to_owned(), values));
        lock(dialogs.login_steps).remove(id);
        mem.forget_login(id);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Duration;

    use camdeck_bridge::host::LoginField;
    use secrecy::ExposeSecret;

    use super::*;

    fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
        LoginField {
            name: name.into(),
            label: label.into(),
            kind,
            image: None,
        }
    }

    #[test]
    fn an_account_offers_only_the_actions_that_apply() {
        use AccountOp::{Connect, Disconnect, Logout};
        let up = Some(BridgeState::Running);
        assert_eq!(account_link(up, true), AccountLink::Connected);
        assert_eq!(account_link(up, false), AccountLink::NotConnected);
        for down in [
            None,
            Some(BridgeState::Starting),
            Some(BridgeState::Crashed),
            Some(BridgeState::Incompatible),
            Some(BridgeState::Disabled),
            Some(BridgeState::Backoff(Duration::from_secs(4))),
        ] {
            // Cameras listed earlier do not make a dead bridge connected.
            assert_eq!(account_link(down, true), AccountLink::BridgeDown);
        }
        assert_eq!(
            account_actions(AccountLink::Connected),
            [Disconnect, Logout]
        );
        assert_eq!(
            account_actions(AccountLink::NotConnected),
            [Connect, Logout]
        );
        assert_eq!(account_actions(AccountLink::BridgeDown), [Logout]);
        for link in [
            AccountLink::Connected,
            AccountLink::NotConnected,
            AccountLink::BridgeDown,
        ] {
            let ops = account_actions(link);
            assert_eq!(ops.last(), Some(&Logout), "sign out is always last");
            assert!(
                !(ops.contains(&Connect) && ops.contains(&Disconnect)),
                "never both Connect and Disconnect"
            );
        }
    }

    #[test]
    fn sign_in_label_names_the_only_bridge_with_accounts() {
        let row = |id: &str, name: &str, login| Row {
            id: id.into(),
            name: name.into(),
            version: "1.0".into(),
            login,
        };
        crate::i18n::set_lang(crate::i18n::Lang::Vi);
        let one = [
            row("a", "Alpha", LoginKind::CaptchaSms),
            row("n", "Nolog", LoginKind::None),
        ];
        assert_eq!(sign_in_label(&one), "Đăng nhập Alpha");
        let two = [
            row("a", "Alpha", LoginKind::CaptchaSms),
            row("b", "Beta", LoginKind::Password),
        ];
        assert_eq!(sign_in_label(&two), "Đăng nhập tài khoản đám mây");
        assert_eq!(sign_in_label(&[]), "Đăng nhập tài khoản đám mây");
    }

    #[test]
    fn login_form_fields_from_step() {
        let step = LoginStep::UserInput {
            login_id: "l1".into(),
            fields: vec![
                field("username", "Tên đăng nhập", FieldKind::Text),
                field("password", "Mật khẩu", FieldKind::Secret),
            ],
            error: Some("Sai mật khẩu".into()),
        };
        let (fields, error) = login_form_fields(&step).unwrap();
        assert_eq!(
            fields,
            vec![
                LoginFormField {
                    name: "username".into(),
                    label: "Tên đăng nhập".into(),
                    secret: false,
                    image: None
                },
                LoginFormField {
                    name: "password".into(),
                    label: "Mật khẩu".into(),
                    secret: true,
                    image: None
                },
            ]
        );
        assert_eq!(error.as_deref(), Some("Sai mật khẩu"));

        let done = LoginStep::Complete {
            login_id: "l1".into(),
            account_id: "a1".into(),
            display_name: None,
            credentials: BTreeMap::new(),
        };
        assert_eq!(login_form_fields(&done), None);

        let mut buffers = HashMap::from([
            ("username".to_owned(), "someone".to_owned()),
            ("password".to_owned(), "FAKE-TOKEN".to_owned()),
        ]);
        let values = take_login_values(&fields, &mut buffers);
        assert_eq!(values["username"].expose_secret(), "someone");
        assert_eq!(values["password"].expose_secret(), "FAKE-TOKEN");
        assert!(buffers.values().all(String::is_empty));
    }

    #[test]
    fn take_login_values_fills_missing_buffers_with_empty() {
        let fields = vec![LoginFormField {
            name: "code".into(),
            label: "Mã".into(),
            secret: true,
            image: None,
        }];
        let values = take_login_values(&fields, &mut HashMap::new());
        assert_eq!(values["code"].expose_secret(), "");
    }

    #[test]
    fn log_path_only_when_disabled() {
        let logs = Path::new("logs");
        assert_eq!(
            log_path_if_disabled(logs, "demo", Some(BridgeState::Disabled)),
            Some(logs.join("bridge-demo.log"))
        );
        for s in [None, Some(BridgeState::Running), Some(BridgeState::Crashed)] {
            assert_eq!(log_path_if_disabled(logs, "demo", s), None);
        }
    }

    fn lan(name: &str, serial: Option<&str>) -> LanCamera {
        LanCamera {
            id: DeviceId::lan(name),
            name: name.into(),
            serial: serial.map(Into::into),
        }
    }

    #[test]
    fn cloud_device_matching_lan_is_not_addable() {
        let cams = [lan("Sân sau", Some("ABC123")), lan("Cổng", None)];
        assert_eq!(
            cloud_row_state(Some(" abc123 "), false, &cams),
            CloudRowState::MatchesLan(DeviceId::lan("Sân sau"))
        );
        // The LAN match wins even when the cloud device already has a tile.
        assert_eq!(
            cloud_row_state(Some("ABC123"), true, &cams),
            CloudRowState::MatchesLan(DeviceId::lan("Sân sau"))
        );
        assert_eq!(
            cloud_row_state(Some("OTHER"), false, &cams),
            CloudRowState::Addable
        );
        assert_eq!(cloud_row_state(None, false, &cams), CloudRowState::Addable);
        assert_eq!(
            cloud_row_state(Some("OTHER"), true, &cams),
            CloudRowState::InGrid
        );
        assert_eq!(
            cloud_row_state(Some("ABC123"), false, &[]),
            CloudRowState::Addable
        );
    }

    #[test]
    fn added_cloud_camera_uses_the_bridge_provider_and_vendor_id() {
        let d = CloudDeviceView {
            bridge_id: "ezviz".into(),
            id: DeviceId::bridge("ezviz", "FAKE-DEV-1"),
            name: "Phòng khách".into(),
            model: None,
            serial: None,
            online: true,
            ptz: true,
        };
        let c = cloud_camera(&d);
        assert_eq!(c.id.as_str(), "bridge:ezviz:FAKE-DEV-1");
        assert_eq!(c.provider.as_str(), "bridge:ezviz");
        assert_eq!(c.name, "Phòng khách");
    }

    #[test]
    fn state_labels_come_from_the_catalogue() {
        use i18n::Key;
        assert_eq!(state_label(None), i18n::t(Key::BridgeStateNotRunning));
        assert_eq!(
            state_label(Some(BridgeState::Running)),
            i18n::t(Key::BridgeStateRunning)
        );
        assert_eq!(
            state_label(Some(BridgeState::Backoff(Duration::from_secs(8)))),
            i18n::bridge_backoff(8)
        );
        assert!(i18n::bridge_backoff(8).contains('8'));
        assert_eq!(
            state_label(Some(BridgeState::Disabled)),
            i18n::t(Key::BridgeStateDisabled)
        );
    }

    #[test]
    fn bridges_state_redacts_and_clears_login_buffers() {
        let mut st = BridgesState::default();
        st.buffers
            .entry("ezviz".into())
            .or_default()
            .insert("password".into(), "FAKE-LOGIN-SECRET".into());
        st.focused_login.insert("ezviz".into(), "login-1".into());
        assert!(!format!("{st:?}").contains("FAKE-LOGIN-SECRET"));

        st.clear_buffers();
        assert!(st.buffers.is_empty());
        assert!(st.focused_login.is_empty());
    }

    /// Opens the dialog with `focus` as the sidebar's target and presses Space on whatever got
    /// the focus; returns what the dialog sent.
    fn space_on_the_focused_card(focus: Option<&str>) -> Vec<Msg> {
        use std::sync::Mutex;

        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        state.dialogs.bridge_focus = focus.map(str::to_owned);
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: StateLookup = Arc::new(|_| None);
        let login_steps = Arc::new(Mutex::new(HashMap::new()));
        let bridges_root = home.path().join("bridges");
        let dialogs_ctx = DialogContext {
            data_dir: &data_dir,
            store: &store,
            discovery: None,
            runtime_handle: tokio.handle(),
            bridges_root: &bridges_root,
            bridge_states: &states,
            login_steps: &login_steps,
        };
        let cloud = CloudSnapshot::default();
        let row = |id: &str, name: &str| Row {
            id: id.into(),
            name: name.into(),
            version: "1.0".into(),
            login: LoginKind::CaptchaSms,
        };
        let mut mem = BridgesState {
            rows: Some(vec![row("ezviz", "EZVIZ"), row("imou", "Imou")]),
            ..BridgesState::default()
        };
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);
        for _ in 0..3 {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            });
        }
        let mut sent = Vec::new();
        for pressed in [true, false] {
            let input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                sent.extend(show(ui, &state, &dialogs_ctx, &cloud, &mut mem));
            });
        }
        sent
    }

    #[test]
    fn a_sidebar_bridge_focuses_the_switch_of_its_own_card() {
        let enabled = |sent: &[Msg]| {
            sent.iter()
                .find_map(|m| match m {
                    Msg::BridgeEnable(id, true) => Some(id.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no switch toggled: {sent:?}"))
        };
        assert_eq!(enabled(&space_on_the_focused_card(Some("imou"))), "imou");
        // No target, or one that is not installed: the first card.
        assert_eq!(enabled(&space_on_the_focused_card(None)), "ezviz");
        assert_eq!(enabled(&space_on_the_focused_card(Some("gone"))), "ezviz");
    }

    #[test]
    fn login_form_focuses_first_field_when_user_input_appears() {
        use std::sync::Mutex;

        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: StateLookup = Arc::new(|_| None);
        let login_steps = Arc::new(Mutex::new(HashMap::new()));
        let bridges_root = home.path().join("bridges");
        let dialogs_ctx = DialogContext {
            data_dir: &data_dir,
            store: &store,
            discovery: None,
            runtime_handle: tokio.handle(),
            bridges_root: &bridges_root,
            bridge_states: &states,
            login_steps: &login_steps,
        };
        let cloud = CloudSnapshot::default();
        let mut mem = BridgesState {
            rows: Some(vec![Row {
                id: "ezviz".into(),
                name: "EZVIZ".into(),
                version: "1.0".into(),
                login: LoginKind::CaptchaSms,
            }]),
            ..BridgesState::default()
        };

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: no login step yet, nothing focused.
        let mut focused_before = true;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            assert!(msgs.is_empty());
            focused_before = ui.memory(|m| m.focused().is_some());
        });
        assert!(!focused_before);

        // LoginStep::UserInput appears for ezviz.
        lock(&login_steps).insert(
            "ezviz".into(),
            LoginStep::UserInput {
                login_id: "login-1".into(),
                fields: vec![
                    field("username", "Tên đăng nhập", FieldKind::Text),
                    field("password", "Mật khẩu", FieldKind::Secret),
                ],
                error: None,
            },
        );

        // Frame 2: login form requests focus on its first field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            assert!(msgs.is_empty());
        });

        // Frame 3: focus takes effect on the first field; typing goes into "username".
        let type_input = egui::RawInput {
            events: vec![egui::Event::Text("alice".into())],
            ..egui::RawInput::default()
        };
        let mut focused_after = false;
        theme::run_headless(&ctx, type_input, |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            assert!(msgs.is_empty());
            focused_after = ui.memory(|m| m.focused().is_some());
        });
        assert!(
            focused_after,
            "first login field should hold focus on the next frame"
        );
        assert_eq!(
            mem.buffers["ezviz"]["username"], "alice",
            "typed text should land in the first login field"
        );
        assert!(
            mem.buffers["ezviz"]["password"].is_empty(),
            "second login field should remain untouched"
        );
    }

    #[test]
    fn login_form_enter_submits_and_clears_buffers() {
        use std::sync::Mutex;

        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: StateLookup = Arc::new(|_| None);
        let login_steps = Arc::new(Mutex::new(HashMap::from([(
            "ezviz".to_owned(),
            LoginStep::UserInput {
                login_id: "login-1".into(),
                fields: vec![
                    field("username", "Tên đăng nhập", FieldKind::Text),
                    field("password", "Mật khẩu", FieldKind::Secret),
                ],
                error: None,
            },
        )])));
        let bridges_root = home.path().join("bridges");
        let dialogs_ctx = DialogContext {
            data_dir: &data_dir,
            store: &store,
            discovery: None,
            runtime_handle: tokio.handle(),
            bridges_root: &bridges_root,
            bridge_states: &states,
            login_steps: &login_steps,
        };
        let cloud = CloudSnapshot::default();
        let mut mem = BridgesState {
            rows: Some(vec![Row {
                id: "ezviz".into(),
                name: "EZVIZ".into(),
                version: "1.0".into(),
                login: LoginKind::CaptchaSms,
            }]),
            buffers: HashMap::from([(
                "ezviz".to_owned(),
                HashMap::from([
                    ("username".to_owned(), "fake-user".to_owned()),
                    ("password".to_owned(), "FAKE-PASS".to_owned()),
                ]),
            )]),
            ..BridgesState::default()
        };

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: login form requests focus on the first field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            assert!(msgs.is_empty());
        });
        // Frame 2: focus lands on the first field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
            assert!(msgs.is_empty());
        });

        // Frame 3: pressing Enter submits Msg::BridgeLoginSubmit and empties the buffers.
        let enter_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut sent = Vec::new();
        theme::run_headless(&ctx, enter_input, |ui| {
            sent = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        });
        assert_eq!(sent.len(), 1);
        match &sent[0] {
            Msg::BridgeLoginSubmit(id, values) => {
                assert_eq!(id, "ezviz");
                assert_eq!(values["username"].expose_secret(), "fake-user");
                assert_eq!(values["password"].expose_secret(), "FAKE-PASS");
            }
            other => panic!("expected BridgeLoginSubmit, got {other:?}"),
        }
        assert!(
            mem.buffers["ezviz"].values().all(String::is_empty),
            "buffers must be emptied after submit"
        );
        assert!(lock(&login_steps).get("ezviz").is_none());
        assert!(!mem.focused_login.contains_key("ezviz"));
    }

    fn png_base64(width: u32, height: u32) -> String {
        let mut png = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        B64.encode(png)
    }

    fn captcha_step(image: Option<LoginImage>) -> LoginStep {
        LoginStep::UserInput {
            login_id: "l1".into(),
            fields: vec![LoginField {
                image,
                ..field("imageCode", "Nhập mã trong ảnh", FieldKind::Captcha)
            }],
            error: None,
        }
    }

    #[test]
    fn captcha_field_is_plain_text_with_its_picture() {
        let picture = LoginImage {
            mime: "image/png".into(),
            data: png_base64(4, 2),
        };
        let (fields, _) = login_form_fields(&captcha_step(Some(picture.clone()))).unwrap();
        assert!(!fields[0].secret);
        assert_eq!(fields[0].image, Some(picture));

        let (plain, _) = login_form_fields(&LoginStep::UserInput {
            login_id: "l1".into(),
            fields: vec![LoginField {
                image: Some(LoginImage {
                    mime: "image/png".into(),
                    data: png_base64(1, 1),
                }),
                ..field("smsCode", "Mã", FieldKind::Secret)
            }],
            error: None,
        })
        .unwrap();
        assert_eq!(plain[0].image, None);
    }

    #[test]
    fn refresh_sends_an_empty_captcha_answer() {
        let (fields, _) = login_form_fields(&captcha_step(Some(LoginImage {
            mime: "image/png".into(),
            data: png_base64(4, 2),
        })))
        .unwrap();
        let mut buffers = HashMap::from([("imageCode".to_owned(), "7K4P".to_owned())]);
        let values = take_refresh_values(&fields, &mut buffers);
        assert_eq!(values["imageCode"].expose_secret(), "");
        assert!(buffers.values().all(String::is_empty));
    }

    #[test]
    fn decode_login_image_accepts_small_png_only() {
        let decoded = decode_login_image(&LoginImage {
            mime: "image/png".into(),
            data: png_base64(4, 2),
        })
        .unwrap();
        assert_eq!(decoded.size, [4, 2]);

        for bad in [
            LoginImage {
                mime: "image/gif".into(),
                data: png_base64(4, 2),
            },
            LoginImage {
                mime: "image/png".into(),
                data: "not base64!".into(),
            },
            LoginImage {
                mime: "image/jpeg".into(),
                data: png_base64(4, 2),
            },
            LoginImage {
                mime: "image/png".into(),
                data: png_base64(CAPTCHA_MAX_SIDE + 1, 1),
            },
        ] {
            assert!(decode_login_image(&bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn captcha_texture_is_reused_until_the_login_or_a_submit_changes_it() {
        let ctx = egui::Context::default();
        let mut cache = HashMap::new();
        let first = LoginImage {
            mime: "image/png".into(),
            data: png_base64(4, 2),
        };
        let a = captcha_texture(&ctx, &mut cache, "ezviz", "l1", &first).unwrap();
        let b = captcha_texture(&ctx, &mut cache, "ezviz", "l1", &first).unwrap();
        assert_eq!(a.id(), b.id());

        let second = LoginImage {
            mime: "image/png".into(),
            data: png_base64(5, 2),
        };
        let c = captcha_texture(&ctx, &mut cache, "ezviz", "l2", &second).unwrap();
        assert_ne!(a.id(), c.id());
        assert_eq!(c.size(), [5, 2]);

        // A submit drops the entry, so the next picture of the same login is decoded.
        cache.remove("ezviz");
        let d = captcha_texture(&ctx, &mut cache, "ezviz", "l2", &first).unwrap();
        assert_eq!(d.size(), [4, 2]);
    }

    #[test]
    fn cancelling_a_captcha_login_drops_its_picture() {
        let ctx = egui::Context::default();
        let mut mem = BridgesState::default();
        let image = LoginImage {
            mime: "image/png".into(),
            data: png_base64(4, 2),
        };
        mem.focused_login.insert("ezviz".into(), "l1".into());
        assert!(captcha_texture(&ctx, &mut mem.captcha, "ezviz", "l1", &image).is_some());
        mem.forget_login("ezviz");
        assert!(mem.captcha.is_empty());
        assert!(mem.focused_login.is_empty());
    }

    #[test]
    fn bridge_tone_reads_the_supervisor_state() {
        assert_eq!(bridge_tone(Some(BridgeState::Running)), StatusTone::Good);
        for s in [
            BridgeState::Starting,
            BridgeState::Backoff(Duration::from_secs(5)),
        ] {
            assert_eq!(bridge_tone(Some(s)), StatusTone::Warn);
        }
        for s in [BridgeState::Crashed, BridgeState::Incompatible] {
            assert_eq!(bridge_tone(Some(s)), StatusTone::Bad);
        }
        assert_eq!(bridge_tone(Some(BridgeState::Disabled)), StatusTone::Idle);
        assert_eq!(bridge_tone(None), StatusTone::Idle);
    }

    /// Puts the process-wide language back when the test ends, also when an assertion panics.
    struct RestoreLang(i18n::Lang);

    impl Drop for RestoreLang {
        fn drop(&mut self) {
            i18n::set_lang(self.0);
        }
    }

    #[test]
    fn the_dialog_renders_in_both_languages_and_widths_for_every_state() {
        use std::sync::Mutex;

        use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let _restore = RestoreLang(i18n::current());
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        state.settings.bridges.insert(
            "ezviz".into(),
            BridgeConfig {
                enabled: true,
                accounts: vec![AccountMeta {
                    account_id: "account-one".into(),
                    display_name: Some("A fairly long account display name".into()),
                    credential_refs: Vec::new(),
                }],
            },
        );
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let login_steps = Arc::new(Mutex::new(HashMap::new()));
        lock(&login_steps).insert(
            "ezviz".to_owned(),
            LoginStep::UserInput {
                login_id: "login-1".into(),
                fields: vec![
                    field("username", "Tên đăng nhập", FieldKind::Text),
                    field("password", "Mật khẩu", FieldKind::Secret),
                ],
                error: Some("A reasonably long error message from the bridge".into()),
            },
        );
        let bridges_root = home.path().join("bridges");
        let device = |n: u8, online: bool, ptz: bool, serial: &str| CloudDeviceView {
            bridge_id: "ezviz".into(),
            id: DeviceId::new(format!("bridge:ezviz:FAKEDEV{n}")),
            name: format!("Cloud camera {n}"),
            model: Some("CS-FAKE".into()),
            serial: Some(serial.into()),
            online,
            ptz,
        };
        let cloud = CloudSnapshot {
            devices: vec![
                device(1, true, true, "FAKESN0001"),
                device(2, false, false, "FAKESN0002"),
                device(3, true, false, "FAKESN0003"),
            ],
            lan: vec![lan("Gate", Some("FAKESN0003"))],
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);

        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            for (w, h) in [(380.0_f32, 700.0_f32), (540.0, 700.0)] {
                for bridge_state in [
                    None,
                    Some(BridgeState::Running),
                    Some(BridgeState::Backoff(Duration::from_secs(30))),
                    Some(BridgeState::Crashed),
                    Some(BridgeState::Disabled),
                ] {
                    let states: StateLookup = Arc::new(move |_| bridge_state);
                    let dialogs_ctx = DialogContext {
                        data_dir: &data_dir,
                        store: &store,
                        discovery: None,
                        runtime_handle: tokio.handle(),
                        bridges_root: &bridges_root,
                        bridge_states: &states,
                        login_steps: &login_steps,
                    };
                    let mut mem = BridgesState {
                        rows: Some(vec![Row {
                            id: "ezviz".into(),
                            name: "EZVIZ".into(),
                            version: "1.0".into(),
                            login: LoginKind::CaptchaSms,
                        }]),
                        ..BridgesState::default()
                    };
                    let mut used = 0.0_f32;
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w + 40.0, h + 40.0),
                        )),
                        ..Default::default()
                    };
                    let mut msgs = Vec::new();
                    theme::run_headless(&ctx, input, |ui| {
                        let body = ui.scope(|ui| {
                            ui.set_max_size(egui::vec2(w, h));
                            show_body(ui, &state, &dialogs_ctx, &cloud, &mut mem)
                        });
                        used = body.response.rect.width();
                        msgs = body.inner;
                    });
                    assert!(
                        used <= w + 0.5,
                        "{lang:?} {w} {bridge_state:?}: body is {used} px wide"
                    );
                    assert!(msgs.is_empty(), "drawing alone sends nothing");
                }
            }
        }
    }
}
