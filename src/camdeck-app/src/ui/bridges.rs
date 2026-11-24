//! Owner: T23. UI: bridges.
//!
//! One row per bridge manifest: enable switch, state, accounts and the login form. The bridge
//! list, live state and pending login steps come from [`BridgesServices`], installed once by the
//! composition root with [`install`]. Without it the dialog still lists the bridges saved in the
//! settings and shows a muted note instead of the live parts.
//!
//! Secrets typed in the login form live in dialog memory only until "Gửi" or "Huỷ", then they
//! are moved into the message (or dropped) and the buffers are emptied.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui;
use secrecy::SecretString;

use camdeck_bridge::host::manifest::discover;
use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_bridge::proto::methods::{FieldKind, LoginStep};
use camdeck_config::model::CameraConfig;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use super::theme::{color, radius, space};
use crate::i18n;
use crate::state::{AccountOp, AppState, Msg};
use crate::wiring::serials_match;

/// Looks up the live supervisor state of a bridge by id.
pub type StateLookup = Arc<dyn Fn(&str) -> Option<BridgeState> + Send + Sync>;

/// What the bridges dialog needs from the composition root.
pub struct BridgesServices {
    /// Folder holding `<id>\bridge.toml`.
    pub bridges_root: PathBuf,
    /// `<DataDir>\logs`.
    pub logs_dir: PathBuf,
    /// Live supervisor state of a bridge; `None` while it never ran.
    pub states: StateLookup,
    /// Login steps waiting for the user, by bridge id.
    pub login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
}

fn services_id() -> egui::Id {
    egui::Id::unique("camdeck.bridges.services")
}

/// Makes `services` available to [`show`]. Call once at startup.
pub fn install(ctx: &egui::Context, services: BridgesServices) {
    ctx.data_mut(|d| d.insert_temp(services_id(), Arc::new(services)));
}

/// Whether [`install`] ran for this context.
pub fn installed(ctx: &egui::Context) -> bool {
    services(ctx).is_some()
}

fn services(ctx: &egui::Context) -> Option<Arc<BridgesServices>> {
    ctx.data(|d| d.get_temp::<Arc<BridgesServices>>(services_id()))
}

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

fn cloud_id() -> egui::Id {
    egui::Id::unique("camdeck.bridges.cloud")
}

/// Hands the dialog the devices to list. `ui::draw` calls it every frame the dialog is open.
pub fn provide_cloud(ctx: &egui::Context, snapshot: CloudSnapshot) {
    ctx.data_mut(|d| d.insert_temp(cloud_id(), Arc::new(snapshot)));
}

fn cloud(ctx: &egui::Context) -> Arc<CloudSnapshot> {
    ctx.data(|d| d.get_temp::<Arc<CloudSnapshot>>(cloud_id()))
        .unwrap_or_default()
}

/// What a cloud device row offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudRowState {
    /// Not on the grid: offer "Thêm vào lưới".
    Addable,
    /// Already has a tile.
    InGrid,
    /// The same camera as this LAN camera: its video is the LAN one, so no add button.
    MatchesLan(String),
}

/// A device that is the same camera as a LAN camera (same serial) never gets its own tile;
/// else one that has a tile already is on the grid; else it can be added.
pub fn cloud_row_state(serial: Option<&str>, in_grid: bool, lan: &[LanCamera]) -> CloudRowState {
    let twin = serial.and_then(|s| {
        lan.iter()
            .find(|c| c.serial.as_deref().is_some_and(|l| serials_match(l, s)))
    });
    match twin {
        Some(c) => CloudRowState::MatchesLan(c.name.clone()),
        None if in_grid => CloudRowState::InGrid,
        None => CloudRowState::Addable,
    }
}

/// The camera that "Thêm vào lưới" adds: provider `bridge:<bridge>`, no host.
fn cloud_camera(d: &CloudDeviceView) -> CameraConfig {
    CameraConfig::new(
        d.id.clone(),
        d.name.clone(),
        ProviderId::new(format!("bridge:{}", d.bridge_id)),
        PresetKey::from("generic"),
        "",
    )
}

/// One text field of a login form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginFormField {
    pub name: String,
    pub label: String,
    pub secret: bool,
}

/// The fields and the previous error of a `UserInput` step; `None` for any other step.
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

/// The log file to point the user at when a bridge was disabled after repeated crashes.
fn log_path_if_disabled(logs: &Path, id: &str, s: Option<BridgeState>) -> Option<PathBuf> {
    (s == Some(BridgeState::Disabled)).then(|| logs.join(format!("bridge-{id}.log")))
}

fn state_label(s: Option<BridgeState>) -> String {
    match s {
        None => "Chưa chạy".to_owned(),
        Some(BridgeState::Starting) => "Đang khởi động".to_owned(),
        Some(BridgeState::Running) => "Đang chạy".to_owned(),
        Some(BridgeState::Incompatible) => "Không tương thích".to_owned(),
        Some(BridgeState::Crashed) => "Đã dừng do lỗi".to_owned(),
        Some(BridgeState::Backoff(d)) => format!("Thử lại sau {} s", d.as_secs()),
        Some(BridgeState::Disabled) => "Đã tắt".to_owned(),
    }
}

/// A bridge as listed in the dialog.
#[derive(Clone)]
struct Row {
    id: String,
    name: String,
    version: String,
}

fn scan(root: &Path) -> Vec<Row> {
    discover(root, &|_| true)
        .into_iter()
        .map(|m| Row {
            id: m.id,
            name: m.name,
            version: m.version,
        })
        .collect()
}

/// What the dialog remembers between frames.
#[derive(Default)]
struct BridgesMemory {
    /// Manifests found on disk; `None` until the first scan.
    rows: Option<Vec<Row>>,
    /// Login form buffers: bridge id, then field name.
    buffers: HashMap<String, HashMap<String, String>>,
}

type Shared = Arc<Mutex<BridgesMemory>>;

fn memory(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::unique("camdeck.bridges.memory"))
            .clone()
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Body of the Bridges dialog window.
pub fn show(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    let svc = services(&ctx);
    let shared = memory(&ctx);
    let mut guard = lock(&shared);
    let mem = &mut *guard;
    let mut msgs = Vec::new();

    let cloud = cloud(&ctx);
    let rows = match &svc {
        Some(s) => {
            if mem.rows.is_none() {
                mem.rows = Some(scan(&s.bridges_root));
            }
            if ui.button("Làm mới").clicked() {
                mem.rows = Some(scan(&s.bridges_root));
            }
            mem.rows.clone().unwrap_or_default()
        }
        None => {
            ui.weak("Chưa có dịch vụ cầu nối: chỉ hiện cấu hình đã lưu.");
            state
                .settings
                .bridges
                .keys()
                .map(|id| Row {
                    id: id.clone(),
                    name: id.clone(),
                    version: String::new(),
                })
                .collect()
        }
    };
    if rows.is_empty() {
        ui.weak("Không tìm thấy cầu nối nào.");
    }
    for row in &rows {
        ui.separator();
        bridge_row(
            ui,
            state,
            svc.as_deref(),
            &cloud,
            &mut mem.buffers,
            row,
            &mut msgs,
        );
    }
    msgs
}

fn bridge_row(
    ui: &mut egui::Ui,
    state: &AppState,
    svc: Option<&BridgesServices>,
    cloud: &CloudSnapshot,
    buffers: &mut HashMap<String, HashMap<String, String>>,
    row: &Row,
    msgs: &mut Vec<Msg>,
) {
    let cfg = state.settings.bridges.get(&row.id);
    let bridge_state = svc.and_then(|s| (s.states)(&row.id));
    ui.push_id(&row.id, |ui| {
        ui.horizontal(|ui| {
            let mut enabled = cfg.is_some_and(|c| c.enabled);
            let title = format!("{} {}", row.name, row.version);
            if ui.checkbox(&mut enabled, title.trim()).changed() {
                msgs.push(Msg::BridgeEnable(row.id.clone(), enabled));
            }
            ui.label(state_label(bridge_state));
        });

        if let Some(s) = svc
            && let Some(path) = log_path_if_disabled(&s.logs_dir, &row.id, bridge_state)
        {
            ui.horizontal(|ui| {
                ui.label(format!("Nhật ký: {}", path.display()));
                if ui.button("Thử lại").clicked() {
                    msgs.push(Msg::BridgeRetry(row.id.clone()));
                }
            });
        }

        for account in cfg.map(|c| c.accounts.as_slice()).unwrap_or_default() {
            ui.push_id(&account.account_id, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        account
                            .display_name
                            .as_deref()
                            .unwrap_or(&account.account_id),
                    );
                    for (label, op) in [
                        ("Kết nối", AccountOp::Connect),
                        ("Ngắt kết nối", AccountOp::Disconnect),
                        ("Đăng xuất", AccountOp::Logout),
                    ] {
                        if ui.button(label).clicked() {
                            msgs.push(Msg::BridgeAccount(
                                row.id.clone(),
                                account.account_id.clone(),
                                op,
                            ));
                        }
                    }
                });
            });
        }

        cloud_devices(ui, state, cloud, &row.id, msgs);

        match svc {
            Some(s) => {
                if ui.button("Đăng nhập").clicked() {
                    msgs.push(Msg::BridgeLoginStart(row.id.clone()));
                }
                login_form(ui, s, buffers, &row.id, msgs);
            }
            None => {
                ui.weak("Đăng nhập chưa khả dụng.");
            }
        }
    });
}

/// The devices of bridge `bridge_id`, each with what can be done with it.
fn cloud_devices(
    ui: &mut egui::Ui,
    state: &AppState,
    cloud: &CloudSnapshot,
    bridge_id: &str,
    msgs: &mut Vec<Msg>,
) {
    for d in cloud.devices.iter().filter(|d| d.bridge_id == bridge_id) {
        ui.push_id(d.id.as_str(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&d.name);
                if let Some(model) = &d.model {
                    ui.weak(model);
                }
                ui.label(i18n::cloud_online(d.online));
                if d.ptz {
                    ui.label(i18n::cloud_has_ptz());
                }
                let in_grid = state.camera(&d.id).is_some();
                match cloud_row_state(d.serial.as_deref(), in_grid, &cloud.lan) {
                    CloudRowState::Addable => {
                        if ui.button(i18n::cloud_add()).clicked() {
                            msgs.push(Msg::AddCamera(cloud_camera(d)));
                        }
                    }
                    CloudRowState::InGrid => {
                        ui.weak(i18n::cloud_in_grid());
                    }
                    CloudRowState::MatchesLan(name) => {
                        ui.weak(i18n::cloud_matches_lan(&name));
                    }
                }
            });
        });
    }
}

fn login_form(
    ui: &mut egui::Ui,
    svc: &BridgesServices,
    buffers: &mut HashMap<String, HashMap<String, String>>,
    id: &str,
    msgs: &mut Vec<Msg>,
) {
    let step = lock(&svc.login_steps).get(id).cloned();
    let Some((fields, error)) = step.as_ref().and_then(login_form_fields) else {
        return;
    };
    let bufs = buffers.entry(id.to_owned()).or_default();
    for f in &fields {
        ui.horizontal(|ui| {
            ui.label(&f.label);
            let buf = bufs.entry(f.name.clone()).or_default();
            ui.add(egui::TextEdit::singleline(buf).password(f.secret));
        });
    }
    if let Some(e) = error {
        egui::Frame::new()
            .fill(color::DANGER_BG)
            .stroke(egui::Stroke::new(1.0, color::DANGER))
            .corner_radius(radius::MD)
            .inner_margin(egui::Margin::same(space::SM as i8))
            .show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(e).color(color::TEXT)).wrap());
            });
    }
    ui.horizontal(|ui| {
        if ui.add(super::primary_button("Gửi")).clicked() {
            let values = take_login_values(&fields, bufs);
            msgs.push(Msg::BridgeLoginSubmit(id.to_owned(), values));
            lock(&svc.login_steps).remove(id);
        }
        if ui.button("Huỷ").clicked() {
            bufs.values_mut().for_each(String::clear);
            msgs.push(Msg::BridgeLoginCancel(id.to_owned()));
            lock(&svc.login_steps).remove(id);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use camdeck_bridge::proto::methods::LoginField;
    use secrecy::ExposeSecret;

    use super::*;

    fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
        LoginField {
            name: name.into(),
            label: label.into(),
            kind,
        }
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
                    secret: false
                },
                LoginFormField {
                    name: "password".into(),
                    label: "Mật khẩu".into(),
                    secret: true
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
            CloudRowState::MatchesLan("Sân sau".into())
        );
        // The LAN match wins even when the cloud device already has a tile.
        assert_eq!(
            cloud_row_state(Some("ABC123"), true, &cams),
            CloudRowState::MatchesLan("Sân sau".into())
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
    fn state_labels_are_vietnamese() {
        assert_eq!(state_label(None), "Chưa chạy");
        assert_eq!(
            state_label(Some(BridgeState::Backoff(Duration::from_secs(8)))),
            "Thử lại sau 8 s"
        );
        assert_eq!(state_label(Some(BridgeState::Disabled)), "Đã tắt");
    }
}
