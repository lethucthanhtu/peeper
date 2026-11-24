//! Owner: T23. UI: add_camera.
//!
//! The "Thêm camera" dialog: a WS-Discovery scan list, the manual form, a connection test,
//! and the list of existing LAN cameras with edit, delete and "change password".
//!
//! The secret is optional (a LAN camera may have no password). It lives only in the form
//! buffer. [`submit_new`] moves it into the `SecretStore` and clears the buffer; `AppState`
//! and the messages never carry it. Editing a camera never touches the stored secret unless
//! the user asks: [`change_secret`] replaces it, [`clear_secret`] deletes it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;

use camdeck_config::model::CameraConfig;
use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_core::sync::lock;
use camdeck_core::traits::{Device, DeviceSpec, DiscoveredDevice};
use camdeck_lan::device::LanDevice;
use camdeck_lan::presets::{preset, presets, suggest_preset};

use super::theme::{self, ButtonKind, DialogAction};
use super::{DialogContext, modal};
use crate::i18n::{self, Key};
use crate::state::{AppState, CameraView, Msg};

const SCAN_TIMEOUT: Duration = Duration::from_secs(3);

const GENERIC: &str = "generic";

// ---------------------------------------------------------------------------------------
// Pure form logic
// ---------------------------------------------------------------------------------------

/// The text buffers of the form. Ports are text so a half-typed value is not lost.
#[derive(Clone)]
pub struct CameraForm {
    pub name: String,
    pub host: String,
    pub rtsp_port: String,
    pub onvif_port: String,
    pub username: String,
    /// Preset key, a `camdeck_lan::presets` key such as `ezviz-h8c` or `generic`.
    pub preset: String,
    /// Only used with the `generic` preset.
    pub main_path: String,
    pub sub_path: String,
    /// Never leaves this buffer except into the `SecretStore`.
    pub secret: String,
}

impl std::fmt::Debug for CameraForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraForm")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("preset", &self.preset)
            .field("secret", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl Default for CameraForm {
    fn default() -> Self {
        CameraForm {
            name: String::new(),
            host: String::new(),
            rtsp_port: String::new(),
            onvif_port: String::new(),
            username: String::new(),
            preset: presets()
                .first()
                .map_or_else(|| GENERIC.to_owned(), |p| p.key.as_str().to_owned()),
            main_path: String::new(),
            sub_path: String::new(),
            secret: String::new(),
        }
    }
}

impl CameraForm {
    /// Loads a saved camera for editing. The secret field stays empty.
    pub fn from_view(v: &CameraView) -> Self {
        CameraForm {
            name: v.name.clone(),
            host: v.host.clone(),
            rtsp_port: v.rtsp_port.to_string(),
            onvif_port: v.onvif_port.to_string(),
            username: v.username.clone().unwrap_or_default(),
            preset: v.preset.as_str().to_owned(),
            main_path: v.main_path.clone().unwrap_or_default(),
            sub_path: v.sub_path.clone().unwrap_or_default(),
            secret: String::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FormError {
    MissingName,
    MissingHost,
    /// The host holds characters that would change the meaning of a URL.
    BadHost,
    BadPort,
    /// A change-password request with an empty buffer.
    EmptySecret,
    /// The secret store refused; the text never contains the secret.
    Store(String),
}

impl std::fmt::Display for FormError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormError::MissingName => f.write_str(i18n::t(Key::AddCamErrMissingName)),
            FormError::MissingHost => f.write_str(i18n::t(Key::AddCamErrMissingHost)),
            FormError::BadHost => f.write_str(i18n::t(Key::AddCamErrBadHost)),
            FormError::BadPort => f.write_str(i18n::t(Key::AddCamErrBadPort)),
            FormError::EmptySecret => f.write_str(i18n::t(Key::AddCamErrEmptySecret)),
            // The detail stays in the variant (Debug); the user gets one actionable sentence.
            FormError::Store(_) => f.write_str(i18n::t(Key::AddCamErrStore)),
        }
    }
}

fn store_error(e: impl std::fmt::Display) -> FormError {
    FormError::Store(e.to_string())
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// Empty means "use the default".
fn parse_port(s: &str) -> Result<Option<u16>, FormError> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    match s.parse::<u16>() {
        Ok(p) if p > 0 => Ok(Some(p)),
        _ => Err(FormError::BadPort),
    }
}

/// Validates the form and builds the config. `needs_secret` is `false`; callers set it.
fn build_config(
    form: &CameraForm,
    id: DeviceId,
    require_name: bool,
) -> Result<CameraConfig, FormError> {
    let name = form.name.trim();
    if require_name && name.is_empty() {
        return Err(FormError::MissingName);
    }
    let host = form.host.trim();
    if host.is_empty() {
        return Err(FormError::MissingHost);
    }
    if host.contains(['@', '/', '?', '#', '\\']) || host.contains(char::is_whitespace) {
        return Err(FormError::BadHost);
    }
    let key = form.preset.trim();
    let key = if key.is_empty() { GENERIC } else { key };
    let mut cfg = CameraConfig::new(id, name, ProviderId::new("lan"), PresetKey::from(key), host);
    if let Some(p) = parse_port(&form.rtsp_port)? {
        cfg.rtsp_port = p;
    }
    if let Some(p) = parse_port(&form.onvif_port)? {
        cfg.onvif_port = p;
    }
    cfg.username = non_empty(&form.username);
    if key == GENERIC {
        cfg.main_path = non_empty(&form.main_path);
        cfg.sub_path = non_empty(&form.sub_path);
    }
    Ok(cfg)
}

/// Validates the form, stores the secret under a fresh `CredentialRef::lan(uuid)` (only when
/// it is not empty) and returns `Msg::AddCamera` with the id `lan:<uuid>`.
///
/// The password is optional: with an empty field nothing is stored and `needs_secret` stays
/// `false`. A camera that does need one reports an auth failure from the stream, and the tile
/// then asks for it. The secret buffer is cleared on success; on any error it is left alone so
/// the user can retry. Nothing is stored on a validation error.
pub fn submit_new(form: &mut CameraForm, store: &dyn SecretStore) -> Result<Msg, FormError> {
    let uuid = uuid::Uuid::new_v4().to_string();
    let cfg = build_config(form, DeviceId::lan(&uuid), true)?;
    if !form.secret.is_empty() {
        store
            .set(
                &CredentialRef::lan(&uuid),
                &SecretString::from(form.secret.as_str()),
            )
            .map_err(store_error)?;
    }
    form.secret.clear();
    Ok(Msg::AddCamera(cfg))
}

/// Builds `Msg::EditCamera` from the edited form. The id, provider and `needs_secret` of
/// `original` stay, so a host change (DHCP) keeps the layout slot and the stored secret.
pub fn submit_edit(form: &CameraForm, original: &CameraView) -> Result<Msg, FormError> {
    let mut cfg = build_config(form, original.id.clone(), true)?;
    cfg.provider = original.provider.clone();
    cfg.needs_secret = original.needs_secret;
    Ok(Msg::EditCamera(cfg))
}

/// Stores a new secret for an existing LAN camera and clears the buffer on success.
pub fn change_secret(
    id: &DeviceId,
    buffer: &mut String,
    store: &dyn SecretStore,
) -> Result<(), FormError> {
    let uuid = id
        .as_str()
        .strip_prefix("lan:")
        .ok_or_else(|| FormError::Store("not a LAN camera".into()))?;
    if buffer.is_empty() {
        return Err(FormError::EmptySecret);
    }
    store
        .set(
            &CredentialRef::lan(uuid),
            &SecretString::from(buffer.as_str()),
        )
        .map_err(store_error)?;
    buffer.clear();
    Ok(())
}

/// Deletes the stored secret of an existing LAN camera. A missing secret is not an error.
pub fn clear_secret(id: &DeviceId, store: &dyn SecretStore) -> Result<(), FormError> {
    let uuid = id
        .as_str()
        .strip_prefix("lan:")
        .ok_or_else(|| FormError::Store("not a LAN camera".into()))?;
    match store.delete(&CredentialRef::lan(uuid)) {
        Ok(()) | Err(SecretError::NotFound) => Ok(()),
        Err(e) => Err(store_error(e)),
    }
}

/// Messages after a successful [`change_secret`] or [`clear_secret`]: leave the "needs a
/// secret" state, then retry the tile.
fn secret_changed_msgs(original: &CameraView) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if original.needs_secret {
        let mut cfg = CameraConfig::from(original);
        cfg.needs_secret = false;
        msgs.push(Msg::EditCamera(cfg));
    }
    msgs.push(Msg::Retry(original.id.clone()));
    msgs
}

fn apply_discovered(form: &mut CameraForm, d: &DiscoveredDevice) {
    if let Some(host) = d.endpoint.host_str() {
        host.clone_into(&mut form.host);
    }
    form.onvif_port = d.endpoint.port().map(|p| p.to_string()).unwrap_or_default();
    if let Some(key) = suggested(d) {
        key.as_str().clone_into(&mut form.preset);
    }
    let name = d
        .name
        .as_deref()
        .or(d.model.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(name) = name {
        name.clone_into(&mut form.name);
    }
}

fn suggested(d: &DiscoveredDevice) -> Option<PresetKey> {
    d.suggested_preset
        .clone()
        .or_else(|| d.manufacturer.as_deref().and_then(suggest_preset))
}

/// Pre-fills the username from the preset when the preset just changed and the field is empty.
fn sync_preset_user(form: &mut CameraForm, prev: &mut String) {
    if *prev == form.preset {
        return;
    }
    prev.clone_from(&form.preset);
    if form.username.trim().is_empty()
        && let Some(user) =
            preset(&PresetKey::from(form.preset.as_str())).and_then(|p| p.default_user.as_deref())
    {
        user.clone_into(&mut form.username);
    }
}

pub fn capabilities_summary(c: &Capabilities) -> String {
    let mut parts = Vec::new();
    if let Some(live) = &c.live {
        let streams: Vec<String> = live
            .streams
            .iter()
            .map(|s| {
                let mut t = s.id.as_str().to_owned();
                if let (Some(w), Some(h)) = (s.width, s.height) {
                    t += &format!(" {w}x{h}");
                }
                if let Some(codec) = s.codec {
                    t += &format!(" {codec:?}");
                }
                t
            })
            .collect();
        parts.push(if streams.is_empty() {
            i18n::t(Key::CapLive).to_owned()
        } else {
            i18n::cap_live_streams(&streams.join(", "))
        });
    }
    if c.ptz.is_some() {
        parts.push("PTZ".to_owned());
    }
    if c.snapshot.is_some() {
        parts.push(i18n::t(Key::CapSnapshot).to_owned());
    }
    if c.audio.is_some_and(|a| a.listen) {
        parts.push(i18n::t(Key::CapAudio).to_owned());
    }
    if parts.is_empty() {
        i18n::t(Key::CapNone).to_owned()
    } else {
        parts.join(" · ")
    }
}

fn spec_of(cfg: &CameraConfig) -> DeviceSpec {
    DeviceSpec {
        name: cfg.name.clone(),
        host: cfg.host.clone(),
        rtsp_port: cfg.rtsp_port,
        onvif_port: cfg.onvif_port,
        username: cfg.username.clone(),
        preset: cfg.preset.clone(),
        main_path: cfg.main_path.clone(),
        sub_path: cfg.sub_path.clone(),
        secret: None,
    }
}

// ---------------------------------------------------------------------------------------
// Background work: scan and test
// ---------------------------------------------------------------------------------------

type Slot<T> = Arc<Mutex<T>>;

#[derive(Clone, Default)]
enum ScanState {
    #[default]
    Idle,
    Running,
    Done(Result<Vec<DiscoveredDevice>, String>),
}

/// The result text never holds the secret.
#[derive(Clone, Default)]
enum TestState {
    #[default]
    Idle,
    Running,
    Done(Result<String, String>),
}

/// Starts one scan on the runtime. A later scan replaces the slot, so an older one that
/// finishes late writes into a slot nobody reads.
fn start_scan(ctx: &egui::Context, dialogs: &DialogContext<'_>, mem: &mut AddCameraState) {
    let Some(discovery) = dialogs.discovery.cloned() else {
        return;
    };
    let slot: Slot<ScanState> = Arc::new(Mutex::new(ScanState::Running));
    mem.scan = slot.clone();
    let ctx = ctx.clone();
    let task = dialogs.runtime_handle.spawn(async move {
        let result = discovery
            .scan(SCAN_TIMEOUT)
            .await
            .map_err(|e| e.to_string());
        *lock(&slot) = ScanState::Done(result);
        ctx.request_repaint();
    });
    drop(task);
}

/// Probes the camera of the form. For a new camera the secret goes into a temporary
/// credential that is deleted when the probe ends; for an existing camera the stored secret
/// is used and nothing is written.
fn start_test(
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    form: &CameraForm,
    existing: Option<&DeviceId>,
) -> Result<Slot<TestState>, FormError> {
    let cfg = build_config(form, DeviceId::lan("test"), false)?;
    let (uuid, temporary) = match existing {
        Some(id) => (
            id.as_str()
                .strip_prefix("lan:")
                .unwrap_or(id.as_str())
                .to_owned(),
            false,
        ),
        None => (uuid::Uuid::new_v4().to_string(), true),
    };
    let cred = CredentialRef::lan(&uuid);
    if temporary && !form.secret.is_empty() {
        dialogs
            .store
            .set(&cred, &SecretString::from(form.secret.as_str()))
            .map_err(store_error)?;
    }
    let spec = spec_of(&cfg);
    let store = dialogs.store.clone();
    let slot: Slot<TestState> = Arc::new(Mutex::new(TestState::Running));
    let out = slot.clone();
    let ctx = ctx.clone();
    let task = dialogs.runtime_handle.spawn(async move {
        let result = match LanDevice::new(&uuid, spec, store.clone()) {
            Ok(device) => device
                .probe()
                .await
                .map(|c| capabilities_summary(&c))
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        if temporary {
            // Blocking keyring call; the result does not matter (NotFound when no secret).
            let _ = tokio::task::spawn_blocking(move || store.delete(&cred)).await;
        }
        *lock(&out) = TestState::Done(result);
        ctx.request_repaint();
    });
    drop(task);
    Ok(slot)
}

// ---------------------------------------------------------------------------------------
// Dialog memory and drawing
// ---------------------------------------------------------------------------------------

struct Status {
    ok: bool,
    text: String,
}

impl Status {
    fn ok(text: &str) -> Self {
        Status {
            ok: true,
            text: text.to_owned(),
        }
    }

    fn err(e: &FormError) -> Self {
        Status {
            ok: false,
            text: e.to_string(),
        }
    }
}

#[derive(Default)]
pub struct AddCameraState {
    scan_started: bool,
    scan: Slot<ScanState>,
    test: Slot<TestState>,
    form: CameraForm,
    prev_preset: String,
    /// The camera being edited; `None` adds a new one.
    editing: Option<DeviceId>,
    /// Buffer of the "new password" field in the collapsed password section.
    new_secret: String,
    confirm_delete: Option<DeviceId>,
    status: Option<Status>,
    focus_first: bool,
}

impl std::fmt::Debug for AddCameraState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddCameraState")
            .field("scan_started", &self.scan_started)
            .field("form", &self.form)
            .field("editing", &self.editing)
            .field("new_secret", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl AddCameraState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
    }

    #[cfg(test)]
    pub(crate) fn set_typed_name_for_test(&mut self, name: &str) {
        self.form.name = name.to_owned();
    }

    #[cfg(test)]
    pub(crate) fn typed_name_for_test(&self) -> &str {
        &self.form.name
    }
}

/// Back to an empty "add" form. The scan result stays.
fn reset_form(mem: &mut AddCameraState) {
    mem.form = CameraForm::default();
    mem.prev_preset.clear();
    mem.editing = None;
    mem.new_secret.clear();
    mem.confirm_delete = None;
    mem.status = None;
    mem.test = Slot::default();
}

fn begin_edit(mem: &mut AddCameraState, cam: &CameraView) {
    reset_form(mem);
    mem.form = CameraForm::from_view(cam);
    mem.prev_preset.clone_from(&mem.form.preset);
    mem.editing = Some(cam.id.clone());
    mem.focus_first = true;
}

/// Output of [`show_body`] passed into [`show_footer`].
pub struct AddCameraBody {
    msgs: Vec<Msg>,
    field_enter: bool,
    popup_was_open: bool,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) -> Vec<Msg> {
    modal::show_inline(
        ui,
        "camdeck.add_camera.inline",
        mem,
        |ui, mem| show_body(ui, state, dialogs, mem),
        |ui, mem, body| show_footer(ui, state, dialogs, mem, body),
    )
}

pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) -> AddCameraBody {
    let ctx = ui.ctx().clone();
    let popup_was_open = egui::Popup::is_any_open(&ctx);
    let mut msgs = Vec::new();

    if !mem.scan_started && dialogs.discovery.is_some() {
        mem.scan_started = true;
        start_scan(&ctx, dialogs, mem);
    }
    if mem
        .editing
        .as_ref()
        .is_some_and(|id| state.camera(id).is_none())
    {
        reset_form(mem);
    }

    camera_list(ui, state, mem, &mut msgs);
    if mem.editing.is_none() {
        scan_section(ui, &ctx, dialogs, mem);
    }
    let field_enter = form_section(ui, mem);
    if let Some(original) = mem.editing.as_ref().and_then(|id| state.camera(id)) {
        secret_section(ui, dialogs, original, mem, &mut msgs);
    }
    AddCameraBody {
        msgs,
        field_enter,
        popup_was_open,
    }
}

pub fn show_footer(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
    mut body: AddCameraBody,
) -> Vec<Msg> {
    result_lines(ui, mem);
    actions(
        ui,
        state,
        dialogs,
        mem,
        body.field_enter,
        body.popup_was_open,
        &mut body.msgs,
    );
    body.msgs
}

/// Existing LAN cameras with "Edit" and "Delete" (the second click confirms).
fn camera_list(ui: &mut egui::Ui, state: &AppState, mem: &mut AddCameraState, msgs: &mut Vec<Msg>) {
    let cams: Vec<&CameraView> = state
        .cameras
        .iter()
        .filter(|c| c.provider.as_str() == "lan")
        .collect();
    if cams.is_empty() {
        return;
    }
    ui.strong(i18n::t(Key::AddCamSavedHeading));
    egui::ScrollArea::vertical()
        .id_salt("camdeck.add_camera.list")
        .max_height(120.0)
        .show(ui, |ui| {
            for cam in cams {
                ui.horizontal(|ui| {
                    ui.label(&cam.name);
                    ui.weak(&cam.host);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let confirming = mem.confirm_delete.as_ref() == Some(&cam.id);
                        let (kind, label) = if confirming {
                            (ButtonKind::Danger, i18n::t(Key::Confirm))
                        } else {
                            (ButtonKind::Secondary, i18n::t(Key::Delete))
                        };
                        if theme::add_button(ui, kind, label, true).clicked() {
                            if confirming {
                                msgs.push(Msg::RemoveCamera(cam.id.clone()));
                                if mem.editing.as_ref() == Some(&cam.id) {
                                    reset_form(mem);
                                }
                                mem.confirm_delete = None;
                            } else {
                                mem.confirm_delete = Some(cam.id.clone());
                            }
                        }
                        if theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Edit), true)
                            .clicked()
                        {
                            begin_edit(mem, cam);
                        }
                    });
                });
            }
        });
    ui.separator();
}

fn scan_section(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) {
    if dialogs.discovery.is_none() {
        return;
    }
    let scan = lock(&mem.scan).clone();
    let running = matches!(scan, ScanState::Running);
    ui.horizontal(|ui| {
        ui.strong(i18n::t(Key::AddCamScanHeading));
        if theme::add_button(
            ui,
            ButtonKind::Secondary,
            i18n::t(Key::AddCamRescan),
            !running,
        )
        .clicked()
        {
            start_scan(ctx, dialogs, mem);
        }
    });
    let mut picked = None;
    match &scan {
        ScanState::Idle => {}
        ScanState::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(i18n::t(Key::AddCamScanning));
            });
        }
        ScanState::Done(Err(e)) => {
            ui.colored_label(theme::palette().danger, i18n::add_cam_scan_failed(e));
        }
        ScanState::Done(Ok(list)) if list.is_empty() => {
            ui.weak(i18n::t(Key::AddCamScanEmpty));
        }
        ScanState::Done(Ok(list)) => {
            egui::ScrollArea::vertical()
                .id_salt("camdeck.add_camera.scan")
                .max_height(140.0)
                .show(ui, |ui| {
                    egui::Grid::new("camdeck.add_camera.scan_grid")
                        .num_columns(5)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            for (i, d) in list.iter().enumerate() {
                                ui.label(d.manufacturer.as_deref().unwrap_or("?"));
                                ui.label(d.model.as_deref().unwrap_or("?"));
                                ui.label(d.endpoint.host_str().unwrap_or("?"));
                                match suggested(d) {
                                    Some(k) => ui.label(k.as_str()),
                                    None => ui.weak("-"),
                                };
                                if theme::add_button(
                                    ui,
                                    ButtonKind::Secondary,
                                    i18n::t(Key::AddCamUse),
                                    true,
                                )
                                .clicked()
                                {
                                    picked = Some(i);
                                }
                                ui.end_row();
                            }
                        });
                });
        }
    }
    if let (Some(i), ScanState::Done(Ok(list))) = (picked, &scan)
        && let Some(d) = list.get(i)
    {
        apply_discovered(&mut mem.form, d);
    }
    ui.separator();
}

/// One labelled single-line field in a two-column grid. The label is tied to the field for
/// screen readers.
fn text_row(ui: &mut egui::Ui, label: &str, buf: &mut String, width: f32) -> egui::Response {
    let label = ui.label(label);
    let resp = ui
        .add(egui::TextEdit::singleline(buf).desired_width(width))
        .labelled_by(label.id);
    ui.end_row();
    resp
}

fn form_section(ui: &mut egui::Ui, mem: &mut AddCameraState) -> bool {
    let editing = mem.editing.is_some();
    let focus_first = std::mem::take(&mut mem.focus_first);
    ui.strong(if editing {
        i18n::t(Key::AddCamEditHeading)
    } else {
        i18n::t(Key::AddCamDetailsHeading)
    });
    let form = &mut mem.form;
    let mut field_enter = false;
    // How to find the password for this brand lives in a tooltip, not in a paragraph.
    let brand_hint = i18n::preset_hint(&form.preset);
    egui::Grid::new("camdeck.add_camera.form")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            let name_resp = text_row(ui, i18n::t(Key::AddCamName), &mut form.name, 240.0);
            theme::focus_if(ui, &name_resp, focus_first);
            field_enter |= theme::text_edit_enter(ui, &name_resp);
            let resp = text_row(ui, i18n::t(Key::AddCamIp), &mut form.host, 240.0);
            field_enter |= theme::text_edit_enter(ui, &resp);
            let brand_label = ui.label(i18n::t(Key::AddCamBrand));
            let combo = egui::ComboBox::from_id_salt("camdeck.add_camera.preset")
                .selected_text(form.preset.as_str())
                .show_ui(ui, |ui| {
                    for p in presets() {
                        ui.selectable_value(
                            &mut form.preset,
                            p.key.as_str().to_owned(),
                            p.key.as_str(),
                        );
                    }
                });
            let combo = combo.response.labelled_by(brand_label.id);
            if let Some(hint) = brand_hint {
                combo.on_hover_text(hint);
            }
            ui.end_row();
            if !editing {
                let label = ui.label(i18n::t(Key::AddCamPassword));
                let secret_resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut form.secret)
                            .password(true)
                            .hint_text(i18n::t(Key::AddCamPasswordOptional))
                            .desired_width(240.0),
                    )
                    .labelled_by(label.id);
                field_enter |= theme::text_edit_enter(ui, &secret_resp);
                if let Some(hint) = brand_hint {
                    secret_resp.on_hover_text(hint);
                }
                ui.end_row();
            }
        });
    // Rarely used fields. Open by default only for the generic preset, which needs the RTSP
    // paths; the salt differs per case so each keeps its own open state.
    let generic = form.preset == GENERIC;
    let advanced_salt = if generic {
        "camdeck.add_camera.advanced_generic"
    } else {
        "camdeck.add_camera.advanced"
    };
    let advanced = egui::CollapsingHeader::new(i18n::t(Key::AddCamAdvanced))
        .id_salt(advanced_salt)
        .default_open(generic)
        .show(ui, |ui| {
            let mut enter = false;
            egui::Grid::new("camdeck.add_camera.advanced_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    let resp =
                        text_row(ui, i18n::t(Key::AddCamUsername), &mut form.username, 160.0);
                    enter |= theme::text_edit_enter(ui, &resp);
                    let resp =
                        text_row(ui, i18n::t(Key::AddCamRtspPort), &mut form.rtsp_port, 80.0);
                    enter |= theme::text_edit_enter(ui, &resp);
                    let resp = text_row(
                        ui,
                        i18n::t(Key::AddCamOnvifPort),
                        &mut form.onvif_port,
                        80.0,
                    );
                    enter |= theme::text_edit_enter(ui, &resp);
                    if generic {
                        let resp =
                            text_row(ui, i18n::t(Key::AddCamMainPath), &mut form.main_path, 240.0);
                        enter |= theme::text_edit_enter(ui, &resp);
                        let resp =
                            text_row(ui, i18n::t(Key::AddCamSubPath), &mut form.sub_path, 240.0);
                        enter |= theme::text_edit_enter(ui, &resp);
                    }
                });
            enter
        });
    field_enter |= advanced.body_returned.unwrap_or(false);
    sync_preset_user(&mut mem.form, &mut mem.prev_preset);
    field_enter
}

fn actions(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
    field_enter: bool,
    popup_was_open: bool,
    msgs: &mut Vec<Msg>,
) {
    let original = mem.editing.as_ref().and_then(|id| state.camera(id));
    let testing = matches!(*lock(&mem.test), TestState::Running);
    ui.add_space(theme::space::XS);
    match original {
        Some(original) => {
            let clicked = theme::dialog_actions(
                ui,
                &[
                    DialogAction::secondary(i18n::t(Key::AddCamTest)).enabled(!testing),
                    DialogAction::secondary(i18n::t(Key::Cancel)),
                    DialogAction::primary(i18n::t(Key::Save)),
                ],
            );
            if clicked == Some(0) {
                match start_test(ui.ctx(), dialogs, &mem.form, mem.editing.as_ref()) {
                    Ok(slot) => {
                        mem.test = slot;
                        mem.status = None;
                    }
                    Err(e) => mem.status = Some(Status::err(&e)),
                }
            } else if clicked == Some(1) {
                reset_form(mem);
            } else if clicked == Some(2) || theme::dialog_enter(ui, field_enter, popup_was_open) {
                match submit_edit(&mem.form, original) {
                    Ok(msg) => {
                        msgs.push(msg);
                        msgs.push(Msg::CloseDialog);
                        reset_form(mem);
                    }
                    Err(e) => mem.status = Some(Status::err(&e)),
                }
            }
        }
        None => {
            let clicked = theme::dialog_actions(
                ui,
                &[
                    DialogAction::secondary(i18n::t(Key::AddCamTest)).enabled(!testing),
                    DialogAction::secondary(i18n::t(Key::Cancel)),
                    DialogAction::primary(i18n::t(Key::AddCamAdd)),
                ],
            );
            if clicked == Some(0) {
                match start_test(ui.ctx(), dialogs, &mem.form, mem.editing.as_ref()) {
                    Ok(slot) => {
                        mem.test = slot;
                        mem.status = None;
                    }
                    Err(e) => mem.status = Some(Status::err(&e)),
                }
            } else if clicked == Some(1) {
                reset_form(mem);
                msgs.push(Msg::CloseDialog);
            } else if clicked == Some(2) || theme::dialog_enter(ui, field_enter, popup_was_open) {
                match submit_new(&mut mem.form, dialogs.store.as_ref()) {
                    Ok(msg) => {
                        msgs.push(msg);
                        msgs.push(Msg::CloseDialog);
                        reset_form(mem);
                    }
                    Err(e) => mem.status = Some(Status::err(&e)),
                }
            }
        }
    }
}

fn secret_section(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    original: &CameraView,
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) {
    ui.separator();
    egui::CollapsingHeader::new(i18n::t(Key::AddCamPasswordSection))
        .id_salt("camdeck.add_camera.password")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut mem.new_secret)
                        .password(true)
                        .hint_text(i18n::t(Key::AddCamNewPasswordHint))
                        .desired_width(200.0),
                );
                let secret_enter = theme::text_edit_enter(ui, &edit);
                let can_change = !mem.new_secret.is_empty();
                if theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Save), can_change)
                    .clicked()
                    || (secret_enter && can_change)
                {
                    match change_secret(&original.id, &mut mem.new_secret, dialogs.store.as_ref()) {
                        Ok(()) => {
                            msgs.extend(secret_changed_msgs(original));
                            mem.status = Some(Status::ok(i18n::t(Key::AddCamPasswordSaved)));
                        }
                        Err(e) => mem.status = Some(Status::err(&e)),
                    }
                }
                if theme::add_button(
                    ui,
                    ButtonKind::Danger,
                    i18n::t(Key::AddCamClearPassword),
                    true,
                )
                .clicked()
                {
                    match clear_secret(&original.id, dialogs.store.as_ref()) {
                        Ok(()) => {
                            msgs.extend(secret_changed_msgs(original));
                            mem.status = Some(Status::ok(i18n::t(Key::AddCamPasswordCleared)));
                        }
                        Err(e) => mem.status = Some(Status::err(&e)),
                    }
                }
            });
        });
}

fn result_lines(ui: &mut egui::Ui, mem: &AddCameraState) {
    match lock(&mem.test).clone() {
        TestState::Idle => {}
        TestState::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(i18n::t(Key::AddCamTesting));
            });
        }
        TestState::Done(Ok(summary)) => {
            ui.colored_label(theme::palette().online, i18n::add_cam_test_ok(&summary));
        }
        TestState::Done(Err(e)) => {
            ui.colored_label(theme::palette().danger, i18n::add_cam_test_failed(&e));
        }
    }
    if let Some(s) = &mem.status {
        ui.colored_label(
            if s.ok {
                theme::palette().online
            } else {
                theme::palette().danger
            },
            &s.text,
        );
    }
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::{Codec, LiveCaps, PtzCaps, StreamId, StreamInfo};
    use camdeck_core::secret::InMemorySecretStore;
    use secrecy::ExposeSecret;

    use super::*;
    use crate::state::update;

    const FAKE: &str = "FAKE-CODE-123";

    fn form(secret: &str) -> CameraForm {
        CameraForm {
            name: "Cổng trước".into(),
            host: "192.0.2.10".into(),
            username: "admin".into(),
            secret: secret.into(),
            ..CameraForm::default()
        }
    }

    fn view() -> CameraView {
        CameraView {
            id: DeviceId::lan("6f1c"),
            name: "Cổng".into(),
            provider: ProviderId::new("lan"),
            preset: PresetKey::from("ezviz-h8c"),
            host: "192.0.2.10".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: Some("admin".into()),
            main_path: None,
            sub_path: None,
            needs_secret: true,
        }
    }

    fn config_of(msg: Msg) -> CameraConfig {
        match msg {
            Msg::AddCamera(c) | Msg::EditCamera(c) => c,
            other => panic!("expected AddCamera or EditCamera, got {other:?}"),
        }
    }

    #[test]
    fn form_never_keeps_secret_in_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(tmp.path().as_os_str().to_owned()), tmp.path());
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        let store = InMemorySecretStore::new();
        let mut form = form(FAKE);

        let msg = submit_new(&mut form, &store).expect("valid form");
        assert!(
            !format!("{msg:?}").contains(FAKE),
            "message carries no secret"
        );
        let cfg = config_of(msg);
        let id = cfg.id.clone();
        assert!(!cfg.needs_secret, "a secret was given");
        let _effects = update(&mut state, Msg::AddCamera(cfg));

        assert!(
            !format!("{state:?}").contains(FAKE),
            "state carries no secret"
        );
        assert!(form.secret.is_empty(), "buffer cleared");
        let uuid = id.as_str().strip_prefix("lan:").expect("lan id");
        let stored = store.get(&CredentialRef::lan(uuid)).expect("stored");
        assert_eq!(stored.expose_secret(), FAKE);
        assert!(state.camera(&id).is_some());
    }

    #[test]
    fn submit_new_with_empty_code_stores_no_secret() {
        let store = InMemorySecretStore::new();
        let msg = submit_new(&mut form(""), &store).expect("valid");
        assert!(matches!(msg, Msg::AddCamera(_)));
        let cfg = config_of(msg);
        assert!(!cfg.needs_secret, "the password is optional");
        let uuid = cfg.id.as_str().strip_prefix("lan:").expect("lan id");
        assert_eq!(
            store.get(&CredentialRef::lan(uuid)).err(),
            Some(SecretError::NotFound)
        );
    }

    #[test]
    fn submit_new_rejects_missing_name_and_host() {
        let store = InMemorySecretStore::new();
        let mut f = form(FAKE);
        f.host = "  ".into();
        assert_eq!(
            submit_new(&mut f, &store).err(),
            Some(FormError::MissingHost)
        );
        assert_eq!(f.secret, FAKE, "buffer kept for a retry");

        let mut f = form(FAKE);
        f.name.clear();
        assert_eq!(
            submit_new(&mut f, &store).err(),
            Some(FormError::MissingName)
        );
    }

    #[test]
    fn submit_new_rejects_bad_ports_and_hosts() {
        let store = InMemorySecretStore::new();
        for port in ["abc", "0", "70000", "-1"] {
            let mut f = form("");
            f.rtsp_port = port.into();
            assert_eq!(
                submit_new(&mut f, &store).err(),
                Some(FormError::BadPort),
                "{port}"
            );
        }
        let mut f = form("");
        f.host = "http://192.0.2.10".into();
        assert_eq!(submit_new(&mut f, &store).err(), Some(FormError::BadHost));
    }

    #[test]
    fn submit_new_keeps_buffer_when_store_fails() {
        let store = InMemorySecretStore::new();
        store.set_unavailable(true);
        let mut f = form(FAKE);
        assert!(matches!(
            submit_new(&mut f, &store),
            Err(FormError::Store(_))
        ));
        assert_eq!(f.secret, FAKE);
    }

    #[test]
    fn submit_new_defaults_ports_and_paths_only_for_generic() {
        let store = InMemorySecretStore::new();
        let mut f = form("");
        f.main_path = "/ignored".into();
        let cfg = config_of(submit_new(&mut f, &store).expect("valid"));
        assert_eq!(cfg.rtsp_port, 554);
        assert_eq!(cfg.onvif_port, 80);
        assert_eq!(cfg.provider.as_str(), "lan");
        assert!(cfg.main_path.is_none(), "paths only apply to generic");

        let mut f = form("");
        f.preset = "generic".into();
        f.rtsp_port = " 8554 ".into();
        f.main_path = "/live/main".into();
        f.sub_path = "  ".into();
        f.username.clear();
        let cfg = config_of(submit_new(&mut f, &store).expect("valid"));
        assert_eq!(cfg.rtsp_port, 8554);
        assert_eq!(cfg.main_path.as_deref(), Some("/live/main"));
        assert!(cfg.sub_path.is_none());
        assert!(cfg.username.is_none());
    }

    #[test]
    fn submit_edit_keeps_id_and_changes_host() {
        let original = view();
        let mut f = CameraForm::from_view(&original);
        assert!(f.secret.is_empty(), "edit form has no secret");
        f.host = "192.0.2.77".into();
        let cfg = config_of(submit_edit(&f, &original).expect("valid"));
        assert_eq!(cfg.id, original.id);
        assert_eq!(cfg.provider, original.provider);
        assert_eq!(cfg.host, "192.0.2.77");
        assert!(cfg.needs_secret, "needs_secret stays as it was");
    }

    #[test]
    fn change_secret_stores_and_clears_buffer() {
        let store = InMemorySecretStore::new();
        let id = DeviceId::lan("6f1c");
        let mut buf = FAKE.to_owned();
        change_secret(&id, &mut buf, &store).expect("stored");
        assert!(buf.is_empty());
        let stored = store.get(&CredentialRef::lan("6f1c")).expect("stored");
        assert_eq!(stored.expose_secret(), FAKE);
    }

    #[test]
    fn change_secret_rejects_empty_and_foreign_ids() {
        let store = InMemorySecretStore::new();
        let mut empty = String::new();
        assert_eq!(
            change_secret(&DeviceId::lan("6f1c"), &mut empty, &store),
            Err(FormError::EmptySecret)
        );
        let mut buf = FAKE.to_owned();
        let bridge = DeviceId::bridge("fake", "CAM-1");
        assert!(matches!(
            change_secret(&bridge, &mut buf, &store),
            Err(FormError::Store(_))
        ));
        assert_eq!(buf, FAKE, "buffer kept on error");
    }

    #[test]
    fn clear_secret_deletes_and_tolerates_missing() {
        let store = InMemorySecretStore::new();
        let id = DeviceId::lan("6f1c");
        store
            .set(&CredentialRef::lan("6f1c"), &SecretString::from(FAKE))
            .expect("set");
        clear_secret(&id, &store).expect("cleared");
        assert_eq!(
            store.get(&CredentialRef::lan("6f1c")).err(),
            Some(SecretError::NotFound)
        );
        clear_secret(&id, &store).expect("clearing a missing secret is fine");
    }

    #[test]
    fn clear_secret_rejects_foreign_ids() {
        let store = InMemorySecretStore::new();
        let bridge = DeviceId::bridge("fake", "CAM-1");
        assert!(matches!(
            clear_secret(&bridge, &store),
            Err(FormError::Store(_))
        ));
    }

    #[test]
    fn secret_changed_edits_only_when_needed() {
        let needing = view();
        let msgs = secret_changed_msgs(&needing);
        assert_eq!(msgs.len(), 2);
        assert!(matches!(&msgs[0], Msg::EditCamera(c) if !c.needs_secret && c.id == needing.id));
        assert!(matches!(&msgs[1], Msg::Retry(id) if id == &needing.id));

        let ready = CameraView {
            needs_secret: false,
            ..view()
        };
        let msgs = secret_changed_msgs(&ready);
        assert_eq!(msgs.len(), 1);
        assert!(matches!(&msgs[0], Msg::Retry(_)));
    }

    #[test]
    fn username_prefills_from_preset_only_when_empty() {
        let mut f = CameraForm::default();
        let mut prev = String::new();
        sync_preset_user(&mut f, &mut prev);
        assert_eq!(f.username, "admin", "first frame fills the default user");

        f.username.clear();
        f.preset = "generic".into();
        sync_preset_user(&mut f, &mut prev);
        assert!(f.username.is_empty(), "generic has no default user");

        f.preset = "dahua-imou".into();
        sync_preset_user(&mut f, &mut prev);
        assert_eq!(f.username, "admin");

        f.username = "root".into();
        f.preset = "ezviz-h8c".into();
        sync_preset_user(&mut f, &mut prev);
        assert_eq!(f.username, "root", "a typed user is kept");
    }

    #[test]
    fn picking_a_scan_result_fills_the_form() {
        let d = DiscoveredDevice {
            endpoint: "http://192.0.2.5:8000/onvif/device_service"
                .parse()
                .expect("url"),
            manufacturer: Some("EZVIZ".into()),
            model: Some("CS-H8c".into()),
            name: None,
            serial: None,
            suggested_preset: None,
        };
        let mut f = CameraForm::default();
        apply_discovered(&mut f, &d);
        assert_eq!(f.host, "192.0.2.5");
        assert_eq!(f.onvif_port, "8000");
        assert_eq!(f.preset, "ezviz-h8c", "preset from the manufacturer");
        assert_eq!(f.name, "CS-H8c", "name falls back to the model");
    }

    #[test]
    fn summary_lists_what_the_probe_found() {
        let caps = Capabilities {
            live: Some(LiveCaps {
                streams: vec![StreamInfo {
                    id: StreamId::Main,
                    codec: Some(Codec::H264),
                    width: Some(1920),
                    height: Some(1080),
                }],
            }),
            ptz: Some(PtzCaps::default()),
            ..Capabilities::default()
        };
        let s = capabilities_summary(&caps);
        assert!(s.contains("main 1920x1080 H264"), "{s}");
        assert!(s.contains("PTZ"), "{s}");
        assert!(!s.contains(i18n::t(Key::CapAudio)), "{s}");
        assert_eq!(
            capabilities_summary(&Capabilities::default()),
            i18n::t(Key::CapNone)
        );
    }

    #[test]
    fn debug_of_form_hides_the_secret() {
        assert!(!format!("{:?}", form(FAKE)).contains(FAKE));
    }

    #[test]
    fn add_camera_state_redacts_secrets_and_resets() {
        let mut st = AddCameraState {
            form: form(FAKE),
            new_secret: "FAKE-NEW-PASS".into(),
            editing: Some(DeviceId::lan("cam-1")),
            ..AddCameraState::default()
        };
        let dbg = format!("{st:?}");
        assert!(!dbg.contains(FAKE));
        assert!(!dbg.contains("FAKE-NEW-PASS"));

        st.reset();
        assert!(st.form.secret.is_empty());
        assert!(st.new_secret.is_empty());
        assert!(st.editing.is_none());
        assert!(!st.scan_started);
    }

    #[test]
    fn request_focus_focuses_first_field_and_enter_submits_valid_form() {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: crate::ui::bridges::StateLookup = Arc::new(|_| None);
        let login_steps = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let bridges_root = home.path().join("bridges");
        let dialogs = DialogContext {
            data_dir: &data_dir,
            store: &store,
            discovery: None,
            runtime_handle: tokio.handle(),
            bridges_root: &bridges_root,
            bridge_states: &states,
            login_steps: &login_steps,
        };

        let mut mem = AddCameraState {
            form: form(FAKE),
            ..AddCameraState::default()
        };
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: dialog requests focus on the first form field ("Tên").
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs, &mut mem);
            assert!(msgs.is_empty());
        });
        assert!(!mem.focus_first, "focus request should be consumed");

        // Frame 2: focus takes effect on the first form TextEdit.
        let mut focused_after_open = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs, &mut mem);
            assert!(msgs.is_empty());
            focused_after_open = ui.memory(|m| m.focused().is_some());
        });
        assert!(
            focused_after_open,
            "first form field should gain focus after request_focus()"
        );

        // Frame 3: pressing Enter in the focused form field submits AddCamera + CloseDialog.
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
            sent = show(ui, &state, &dialogs, &mut mem);
        });
        assert_eq!(
            sent.len(),
            2,
            "expected AddCamera and CloseDialog: {sent:?}"
        );
        assert!(matches!(
            &sent[0],
            Msg::AddCamera(cfg) if cfg.name == "Cổng trước" && cfg.host == "192.0.2.10"
        ));
        assert!(matches!(&sent[1], Msg::CloseDialog));
        assert!(mem.form.secret.is_empty());
    }
}
