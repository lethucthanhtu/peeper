//! UI: add_camera.
//!
//! Hearth 3-step "Add camera" wizard:
//! 1. Choose method (2×2 big cards: Scan local network [recommended], Manual IP/RTSP,
//!    Vendor bridge, Import from EZVIZ Studio) + collapsible manager for saved LAN cameras.
//! 2. Connect (WS-Discovery found-camera picker or manual 2-column form, password eye
//!    toggle, preset hints, and inline connection test).
//! 3. Finish (connection summary banner + camera name + Add camera).
//!
//! Existing LAN cameras can still be edited or deleted in place, including changing or
//! clearing their stored password.
//!
//! The secret is optional (a LAN camera may have no password). It lives only in the form
//! buffer. [`submit_new`] moves it into the `SecretStore` and clears the buffer; `AppState`
//! and the messages never carry it. Editing a camera never touches the stored secret unless
//! the user asks: [`change_secret`] replaces it, [`clear_secret`] deletes it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, CornerRadius, FontFamily, FontId, Margin, RichText, Sense, Stroke};

use camdeck_config::model::CameraConfig;
use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_core::sync::lock;
use camdeck_core::traits::{Device, DeviceSpec, DiscoveredDevice};
use camdeck_lan::device::LanDevice;
use camdeck_lan::presets::{preset, presets, suggest_preset};

use super::icons::{self, Icon};
use super::theme::{self, ButtonKind, DialogAction};
use super::{DialogContext, modal};
use crate::i18n::{self, Key};
use crate::state::{AppState, CameraView, Msg};

const SCAN_TIMEOUT: Duration = Duration::from_secs(3);

const GENERIC: &str = "generic";

/// Wizard step for adding a new camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddStep {
    #[default]
    Choose,
    Connect,
    Finish,
}

impl AddStep {
    fn number(self) -> usize {
        match self {
            AddStep::Choose => 1,
            AddStep::Connect => 2,
            AddStep::Finish => 3,
        }
    }
}

/// Method card selected on Step 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddMethod {
    #[default]
    Scan,
    Manual,
    Bridge,
    Import,
}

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
    let mut cfg = CameraConfig::new(id, name, ProviderId::lan(), PresetKey::from(key), host);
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
    mem.selected_scan = None;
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

/// The device the Test button probes. `locked` (the camera asks for a new password) keeps
/// the stored password out of the probe, so it is never sent to a changed host.
fn test_device(
    uuid: &str,
    spec: DeviceSpec,
    store: Arc<dyn SecretStore>,
    locked: bool,
) -> Result<LanDevice, camdeck_core::error::Error> {
    let device = LanDevice::new(uuid, spec, store)?;
    device.set_needs_secret(locked);
    Ok(device)
}

/// Probes the camera of the form. For a new camera the secret goes into a temporary
/// credential that is deleted when the probe ends; for an existing camera the stored secret
/// is used (unless `locked`) and nothing is written.
fn start_test(
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    form: &CameraForm,
    existing: Option<&DeviceId>,
    locked: bool,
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
        let result = match test_device(&uuid, spec, store.clone(), locked) {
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
    pub step: AddStep,
    pub method: AddMethod,
    scan_started: bool,
    scan: Slot<ScanState>,
    selected_scan: Option<usize>,
    test: Slot<TestState>,
    pub form: CameraForm,
    prev_preset: String,
    show_secret: bool,
    /// The camera being edited; `None` adds a new one.
    editing: Option<DeviceId>,
    /// The edited camera asks for a new password. Read from the state every frame, so a
    /// change synced while the dialog is open locks the Test probe too.
    editing_locked: bool,
    /// Buffer of the "new password" field in the collapsed password section.
    new_secret: String,
    confirm_delete: Option<DeviceId>,
    status: Option<Status>,
    focus_first: bool,
}

impl std::fmt::Debug for AddCameraState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddCameraState")
            .field("step", &self.step)
            .field("method", &self.method)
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

/// Back to an empty wizard. The scan result stays.
fn reset_form(mem: &mut AddCameraState) {
    mem.step = AddStep::Choose;
    mem.method = AddMethod::Scan;
    mem.form = CameraForm::default();
    mem.prev_preset.clear();
    mem.show_secret = false;
    mem.selected_scan = None;
    mem.editing = None;
    mem.editing_locked = false;
    mem.new_secret.clear();
    mem.confirm_delete = None;
    mem.status = None;
    mem.test = Slot::default();
}

/// Takes the "asks for a new password" flag of the edited camera from the state.
fn refresh_lock(state: &AppState, mem: &mut AddCameraState) {
    mem.editing_locked = mem
        .editing
        .as_ref()
        .and_then(|id| state.camera(id))
        .is_some_and(|c| c.needs_secret);
}

fn begin_edit(mem: &mut AddCameraState, cam: &CameraView) {
    reset_form(mem);
    mem.form = CameraForm::from_view(cam);
    mem.prev_preset.clone_from(&mem.form.preset);
    mem.editing = Some(cam.id.clone());
    mem.editing_locked = cam.needs_secret;
    mem.focus_first = true;
}

/// Output of [`show_body`] passed into [`show_footer`].
pub struct AddCameraBody {
    msgs: Vec<Msg>,
    field_enter: bool,
    advance_now: bool,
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
    let mut field_enter = false;
    let mut advance_now = false;

    if mem
        .editing
        .as_ref()
        .is_some_and(|id| state.camera(id).is_none())
    {
        reset_form(mem);
    }
    refresh_lock(state, mem);

    if mem.editing.is_none() {
        stepper_bar(ui, mem);
    }

    egui::Frame::new()
        .inner_margin(Margin::symmetric(24, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(original) = mem.editing.as_ref().and_then(|id| state.camera(id)) {
                field_enter |= edit_section(ui, dialogs, original, mem, &mut msgs);
            } else {
                match mem.step {
                    AddStep::Choose => {
                        advance_now = step_choose(ui, state, mem, &mut msgs);
                    }
                    AddStep::Connect => {
                        if mem.method == AddMethod::Scan
                            && !mem.scan_started
                            && dialogs.discovery.is_some()
                        {
                            mem.scan_started = true;
                            start_scan(&ctx, dialogs, mem);
                        }
                        field_enter |= step_connect(ui, &ctx, dialogs, mem);
                    }
                    AddStep::Finish => {
                        field_enter |= step_finish(ui, &ctx, dialogs, mem);
                    }
                }
            }
        });

    sync_preset_user(&mut mem.form, &mut mem.prev_preset);

    AddCameraBody {
        msgs,
        field_enter,
        advance_now,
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
    refresh_lock(state, mem);
    if let Some(s) = &mem.status {
        ui.label(
            RichText::new(&s.text)
                .font(theme::font(theme::text::BODY_SM))
                .color(if s.ok {
                    theme::palette().online
                } else {
                    theme::palette().danger
                }),
        );
        ui.add_space(theme::space::XS);
    }

    let original = mem.editing.as_ref().and_then(|id| state.camera(id));
    let testing = matches!(*lock(&mem.test), TestState::Running);
    let enter = theme::dialog_enter(ui, body.field_enter, body.popup_was_open);
    let p = theme::palette();

    match original {
        Some(original) => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::t(Key::AddCamEditHeading))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text_muted),
                );
                let clicked = theme::dialog_actions(
                    ui,
                    &[
                        DialogAction::secondary(i18n::t(Key::AddCamTest)).enabled(!testing),
                        DialogAction::secondary(i18n::t(Key::Cancel)),
                        DialogAction::primary(i18n::t(Key::Save)),
                    ],
                );
                if clicked == Some(0) {
                    trigger_test(ui.ctx(), dialogs, mem);
                } else if clicked == Some(1) {
                    reset_form(mem);
                } else if clicked == Some(2) || enter {
                    match submit_edit(&mem.form, original) {
                        Ok(msg) => {
                            body.msgs.push(msg);
                            body.msgs.push(Msg::CloseDialog);
                            reset_form(mem);
                        }
                        Err(e) => mem.status = Some(Status::err(&e)),
                    }
                }
            });
        }
        None => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::add_cam_step_of(mem.step.number()))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text_muted),
                );
                match mem.step {
                    AddStep::Choose => {
                        let clicked = theme::dialog_actions(
                            ui,
                            &[
                                DialogAction::secondary(i18n::t(Key::Cancel)),
                                DialogAction::primary(i18n::t(Key::AddCamContinue)),
                            ],
                        );
                        if clicked == Some(0) {
                            reset_form(mem);
                            body.msgs.push(Msg::CloseDialog);
                        } else if clicked == Some(1) || body.advance_now || enter {
                            advance_from_choose(ui.ctx(), dialogs, mem, &mut body.msgs);
                        }
                    }
                    AddStep::Connect => {
                        let clicked = theme::dialog_actions(
                            ui,
                            &[
                                DialogAction::secondary(i18n::t(Key::AddCamBack)),
                                DialogAction::primary(i18n::t(Key::AddCamContinue)),
                            ],
                        );
                        if clicked == Some(0) {
                            mem.step = AddStep::Choose;
                            mem.status = None;
                        } else if clicked == Some(1) || enter {
                            match build_config(&mem.form, DeviceId::lan("check"), false) {
                                Ok(_) => {
                                    mem.step = AddStep::Finish;
                                    mem.status = None;
                                    mem.focus_first = true;
                                }
                                Err(e) => mem.status = Some(Status::err(&e)),
                            }
                        }
                    }
                    AddStep::Finish => {
                        let clicked = theme::dialog_actions(
                            ui,
                            &[
                                DialogAction::secondary(i18n::t(Key::AddCamBack)),
                                DialogAction::primary(i18n::t(Key::AddCamFinishAdd)),
                            ],
                        );
                        if clicked == Some(0) {
                            mem.step = AddStep::Connect;
                            mem.status = None;
                            mem.focus_first = true;
                        } else if clicked == Some(1) || enter {
                            match submit_new(&mut mem.form, dialogs.store.as_ref()) {
                                Ok(msg) => {
                                    body.msgs.push(msg);
                                    body.msgs.push(Msg::CloseDialog);
                                    reset_form(mem);
                                }
                                Err(e) => mem.status = Some(Status::err(&e)),
                            }
                        }
                    }
                }
            });
        }
    }

    body.msgs
}

fn advance_from_choose(
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) {
    mem.status = None;
    match mem.method {
        AddMethod::Scan => {
            mem.step = AddStep::Connect;
            mem.focus_first = true;
            if !mem.scan_started && dialogs.discovery.is_some() {
                mem.scan_started = true;
                start_scan(ctx, dialogs, mem);
            }
        }
        AddMethod::Manual => {
            mem.step = AddStep::Connect;
            mem.focus_first = true;
        }
        AddMethod::Bridge => {
            reset_form(mem);
            msgs.push(Msg::OpenBridges);
        }
        AddMethod::Import => {
            reset_form(mem);
            msgs.push(Msg::OpenImport);
        }
    }
}

fn trigger_test(ctx: &egui::Context, dialogs: &DialogContext<'_>, mem: &mut AddCameraState) {
    match start_test(
        ctx,
        dialogs,
        &mem.form,
        mem.editing.as_ref(),
        mem.editing_locked,
    ) {
        Ok(slot) => {
            mem.test = slot;
            mem.status = None;
        }
        Err(e) => mem.status = Some(Status::err(&e)),
    }
}

// ---------------------------------------------------------------------------------------
// Stepper bar
// ---------------------------------------------------------------------------------------

fn stepper_bar(ui: &mut egui::Ui, mem: &mut AddCameraState) {
    let p = theme::palette();
    let cur = mem.step.number();
    let steps = [
        (AddStep::Choose, 1, i18n::t(Key::AddCamStepChoose)),
        (AddStep::Connect, 2, i18n::t(Key::AddCamStepConnect)),
        (AddStep::Finish, 3, i18n::t(Key::AddCamStepFinish)),
    ];

    egui::Frame::new()
        .fill(p.bg_panel)
        .inner_margin(Margin::symmetric(24, 14))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            ui.set_width(avail_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (idx, (step, num, label)) in steps.iter().enumerate() {
                    if idx > 0 {
                        // Subtle horizontal connecting line.
                        let line_w = ((avail_w - 420.0) / 2.0).clamp(18.0, 56.0);
                        let (lrect, _) =
                            ui.allocate_exact_size(egui::vec2(line_w, 24.0), Sense::hover());
                        let line_col = if cur > idx { p.accent } else { p.border_strong };
                        ui.painter().line_segment(
                            [
                                egui::pos2(lrect.left(), lrect.center().y),
                                egui::pos2(lrect.right(), lrect.center().y),
                            ],
                            Stroke::new(1.0, line_col),
                        );
                    }
                    let done = cur > *num;
                    let active = cur == *num;
                    let resp = step_pill(ui, *num, label, active, done);
                    if done && resp.clicked() {
                        mem.step = *step;
                        mem.status = None;
                        mem.focus_first = true;
                    }
                }
            });
        });

    let (sep_rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [sep_rect.left_center(), sep_rect.right_center()],
        Stroke::new(1.0, p.border),
    );
}

fn step_pill(
    ui: &mut egui::Ui,
    num: usize,
    label: &str,
    active: bool,
    done: bool,
) -> egui::Response {
    let p = theme::palette();
    let label_fg = if active || done { p.text } else { p.text_muted };
    let font_id = theme::font(theme::text::BODY_SM);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, label_fg);
    let circle_d = 24.0;
    let w = circle_d + 8.0 + galley.size().x + 4.0;
    let sense = if done { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, circle_d), sense);
    if ui.is_rect_visible(rect) {
        let c = egui::pos2(rect.left() + circle_d * 0.5, rect.center().y);
        let r = circle_d * 0.5;
        let painter = ui.painter();
        if active {
            painter.circle_filled(c, r, p.accent_fill);
            let ng = painter.layout_no_wrap(
                num.to_string(),
                theme::font(theme::text::CAPTION),
                p.on_accent,
            );
            painter.galley(c - ng.size() * 0.5, ng, p.on_accent);
        } else if done {
            painter.circle_filled(c, r, p.accent_soft);
            painter.circle_stroke(c, r, Stroke::new(1.0, p.accent));
            let ic_rect = egui::Rect::from_center_size(c, egui::vec2(12.0, 12.0));
            icons::paint(painter, ic_rect, Icon::Check, p.accent);
        } else {
            painter.circle_filled(c, r, p.bg_panel);
            painter.circle_stroke(c, r, Stroke::new(1.0, p.border_strong));
            let ng = painter.layout_no_wrap(
                num.to_string(),
                theme::font(theme::text::CAPTION),
                p.text_muted,
            );
            painter.galley(c - ng.size() * 0.5, ng, p.text_muted);
        }
        let text_pos = egui::pos2(
            rect.left() + circle_d + 8.0,
            rect.center().y - galley.size().y * 0.5,
        );
        painter.galley(text_pos, galley, label_fg);
        if done {
            theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
        }
    }
    if done {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

// ---------------------------------------------------------------------------------------
// Step 1: Choose method (2×2 big cards) + collapsible saved LAN cameras
// ---------------------------------------------------------------------------------------

fn step_choose(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) -> bool {
    let p = theme::palette();
    let focus_first = std::mem::take(&mut mem.focus_first);
    let mut advance_now = false;

    ui.label(
        RichText::new(i18n::t(Key::AddCamLead))
            .font(theme::font(theme::text::BODY))
            .color(p.text_muted),
    );
    ui.add_space(theme::space::MD);

    let gap = 12.0;
    let card_w = ((ui.available_width() - gap) * 0.5).max(170.0);
    let card_h = 104.0;

    let cards = [
        (
            AddMethod::Scan,
            Icon::Search,
            i18n::t(Key::AddCamMethodScan),
            i18n::t(Key::AddCamMethodScanDesc),
            Some(i18n::t(Key::AddCamRecommended)),
        ),
        (
            AddMethod::Manual,
            Icon::Keyboard,
            i18n::t(Key::AddCamMethodManual),
            i18n::t(Key::AddCamMethodManualDesc),
            None,
        ),
        (
            AddMethod::Bridge,
            Icon::Link,
            i18n::t(Key::AddCamMethodBridge),
            i18n::t(Key::AddCamMethodBridgeDesc),
            None,
        ),
        (
            AddMethod::Import,
            Icon::Import,
            i18n::t(Key::AddCamMethodImport),
            i18n::t(Key::AddCamMethodImportDesc),
            None,
        ),
    ];

    for (row_idx, pair) in cards.chunks(2).enumerate() {
        if row_idx > 0 {
            ui.add_space(gap);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (col_idx, (method, icon, title, desc, badge)) in pair.iter().enumerate() {
                let selected = mem.method == *method;
                let resp = method_card(
                    ui,
                    egui::vec2(card_w, card_h),
                    *icon,
                    title,
                    desc,
                    *badge,
                    selected,
                );
                if row_idx == 0 && col_idx == 0 {
                    theme::focus_if(ui, &resp, focus_first);
                }
                if resp.clicked() {
                    mem.method = *method;
                    mem.status = None;
                }
                if resp.double_clicked() {
                    mem.method = *method;
                    mem.status = None;
                    advance_now = true;
                }
            }
        });
    }

    // Existing saved LAN cameras remain reachable inside a collapsed section so Step 1
    // stays focused on adding a camera while edit/delete stay one click away.
    let lan_cams: Vec<&CameraView> = state
        .cameras
        .iter()
        .filter(|c| c.provider.is_lan())
        .collect();
    if !lan_cams.is_empty() {
        ui.add_space(theme::space::LG);
        egui::CollapsingHeader::new(
            RichText::new(i18n::add_cam_manage_existing(lan_cams.len()))
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text_muted),
        )
        .id_salt("camdeck.add_camera.manage_existing")
        .default_open(false)
        .show(ui, |ui| {
            ui.add_space(theme::space::XS);
            saved_camera_list(ui, state, &lan_cams, mem, msgs);
        });
    }

    advance_now
}

fn method_card(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    icon: Icon,
    title: &str,
    desc: &str,
    badge: Option<&str>,
    selected: bool,
) -> egui::Response {
    let p = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, title));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(theme::radius::MODAL);
        let fill = if selected {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.bg_rail
        };
        let stroke = if selected {
            Stroke::new(1.5, p.accent)
        } else if resp.hovered() {
            Stroke::new(1.0, p.border_strong)
        } else {
            Stroke::new(1.0, p.border)
        };
        painter.rect(rect, cr, fill, stroke, egui::StrokeKind::Inside);

        let inner = rect.shrink(14.0);
        let ic_rect = egui::Rect::from_min_size(inner.min, egui::vec2(18.0, 18.0));
        icons::paint(painter, ic_rect, icon, p.accent);

        if let Some(badge) = badge {
            let bg_galley = painter.layout_no_wrap(
                badge.to_owned(),
                theme::font(theme::text::CAPTION),
                p.text_muted,
            );
            let bw = bg_galley.size().x + 14.0;
            let bh = 20.0;
            let brect = egui::Rect::from_min_size(
                egui::pos2(inner.right() - bw, inner.top() - 1.0),
                egui::vec2(bw, bh),
            );
            painter.rect(
                brect,
                CornerRadius::same(theme::radius::PILL),
                p.bg_panel,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                brect.center() - bg_galley.size() * 0.5,
                bg_galley,
                p.text_muted,
            );
        }

        let title_galley = painter.layout(
            title.to_owned(),
            theme::font(theme::text::BODY),
            p.text,
            inner.width(),
        );
        let title_pos = egui::pos2(inner.left(), inner.top() + 28.0);
        painter.galley(title_pos, title_galley.clone(), p.text);

        let desc_galley = painter.layout(
            desc.to_owned(),
            theme::font(theme::text::BODY_SM),
            p.text_muted,
            inner.width(),
        );
        let desc_pos = egui::pos2(inner.left(), title_pos.y + title_galley.size().y + 4.0);
        painter.galley(desc_pos, desc_galley, p.text_muted);

        theme::paint_focus_ring(ui, &resp, theme::radius::MODAL);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn saved_camera_list(
    ui: &mut egui::Ui,
    state: &AppState,
    cams: &[&CameraView],
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    theme::settings_group(ui, |ui| {
        for (i, cam) in cams.iter().enumerate() {
            if i > 0 {
                theme::settings_divider(ui);
            }
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(state.display_name(&cam.id))
                        .font(theme::font(theme::text::BODY))
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new(&cam.host)
                        .font(FontId::new(theme::text::CAPTION, FontFamily::Monospace))
                        .color(p.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let confirming = mem.confirm_delete.as_ref() == Some(&cam.id);
                    let (kind, label) = if confirming {
                        (ButtonKind::DangerSolid, i18n::t(Key::Confirm))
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
}

// ---------------------------------------------------------------------------------------
// Step 2: Connect (Scan picker or Manual details + Test)
// ---------------------------------------------------------------------------------------

fn step_connect(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) -> bool {
    let mut field_enter = false;
    if mem.method == AddMethod::Scan {
        scan_card(ui, ctx, dialogs, mem);
        ui.add_space(theme::space::MD);
    }
    field_enter |= connection_fields_card(ui, ctx, dialogs, mem, false);
    field_enter
}

fn scan_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) {
    let p = theme::palette();
    let scan = lock(&mem.scan).clone();
    let running = matches!(scan, ScanState::Running);
    let mut picked = None;
    let mut switch_manual = false;

    theme::settings_group(ui, |ui| {
        ui.horizontal(|ui| {
            let heading = match &scan {
                ScanState::Done(Ok(list)) if !list.is_empty() => {
                    i18n::add_cam_found_count(list.len())
                }
                _ => i18n::t(Key::AddCamScanHeading).to_owned(),
            };
            ui.label(
                RichText::new(heading)
                    .font(theme::font(theme::text::BODY))
                    .strong()
                    .color(p.text),
            );
            if dialogs.discovery.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::icon_text_button(
                        ui,
                        ButtonKind::Secondary,
                        Some(Icon::Refresh),
                        i18n::t(Key::AddCamRescan),
                        true,
                        !running,
                    )
                    .clicked()
                    {
                        start_scan(ctx, dialogs, mem);
                    }
                });
            }
        });
        ui.add_space(theme::space::XS);

        match &scan {
            ScanState::Idle => {
                ui.label(
                    RichText::new(i18n::t(Key::AddCamScanEmpty))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text_muted),
                );
            }
            ScanState::Running => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(i18n::t(Key::AddCamScanning))
                            .font(theme::font(theme::text::BODY_SM))
                            .color(p.text_muted),
                    );
                });
            }
            ScanState::Done(Err(e)) => {
                ui.label(
                    RichText::new(i18n::add_cam_scan_failed(e))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.danger),
                );
            }
            ScanState::Done(Ok(list)) if list.is_empty() => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::t(Key::AddCamScanEmpty))
                            .font(theme::font(theme::text::BODY_SM))
                            .color(p.text_muted),
                    );
                    if ui
                        .link(
                            RichText::new(i18n::t(Key::AddCamMethodManual))
                                .font(theme::font(theme::text::BODY_SM))
                                .color(p.accent),
                        )
                        .clicked()
                    {
                        switch_manual = true;
                    }
                });
            }
            ScanState::Done(Ok(list)) => {
                ui.label(
                    RichText::new(i18n::t(Key::AddCamFoundPickHint))
                        .font(theme::font(theme::text::CAPTION))
                        .color(p.text_muted),
                );
                ui.add_space(theme::space::XS);
                // Auto-select the first discovered device if nothing has been entered yet.
                if mem.selected_scan.is_none() && mem.form.host.trim().is_empty() {
                    picked = Some(0);
                }
                egui::ScrollArea::vertical()
                    .id_salt("camdeck.add_camera.scan")
                    .max_height(150.0)
                    .show(ui, |ui| {
                        for (i, d) in list.iter().enumerate() {
                            let selected = mem.selected_scan == Some(i);
                            if discovered_row(ui, d, selected).clicked() {
                                picked = Some(i);
                            }
                            ui.add_space(4.0);
                        }
                    });
            }
        }
    });

    if switch_manual {
        mem.method = AddMethod::Manual;
        mem.focus_first = true;
    }
    if let (Some(i), ScanState::Done(Ok(list))) = (picked, &scan)
        && let Some(d) = list.get(i)
    {
        mem.selected_scan = Some(i);
        apply_discovered(&mut mem.form, d);
    }
}

fn discovered_row(ui: &mut egui::Ui, d: &DiscoveredDevice, selected: bool) -> egui::Response {
    let p = theme::palette();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), Sense::click());
    let title = d
        .name
        .as_deref()
        .or(d.model.as_deref())
        .or(d.manufacturer.as_deref())
        .unwrap_or("Camera");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, title));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(theme::radius::CONTROL);
        let fill = if selected {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.bg_panel
        };
        let stroke = if selected {
            Stroke::new(1.5, p.accent)
        } else {
            Stroke::new(1.0, p.border)
        };
        painter.rect(rect, cr, fill, stroke, egui::StrokeKind::Inside);

        // Radio indicator circle.
        let rc = egui::pos2(rect.left() + 18.0, rect.center().y);
        painter.circle_stroke(
            rc,
            7.0,
            Stroke::new(1.5, if selected { p.accent } else { p.border_strong }),
        );
        if selected {
            painter.circle_filled(rc, 3.5, p.accent);
        }

        // Right-aligned monospace IP.
        let ip = d.endpoint.host_str().unwrap_or("?");
        let ip_galley = painter.layout_no_wrap(
            ip.to_owned(),
            FontId::new(theme::text::CAPTION, FontFamily::Monospace),
            p.text_muted,
        );
        let ip_pos = egui::pos2(
            rect.right() - 12.0 - ip_galley.size().x,
            rect.center().y - ip_galley.size().y * 0.5,
        );
        painter.galley(ip_pos, ip_galley.clone(), p.text_muted);

        // Title + subtitle on the left.
        let text_left = rect.left() + 34.0;
        let max_text_w = (ip_pos.x - text_left - 10.0).max(60.0);
        let title_galley = painter.layout(
            title.to_owned(),
            theme::font(theme::text::BODY_SM),
            p.text,
            max_text_w,
        );
        let sub = match (d.manufacturer.as_deref(), suggested(d)) {
            (Some(m), Some(k)) => format!("{m} · {}", k.as_str()),
            (Some(m), None) => m.to_owned(),
            (None, Some(k)) => k.as_str().to_owned(),
            (None, None) => String::new(),
        };
        if sub.is_empty() {
            painter.galley(
                egui::pos2(text_left, rect.center().y - title_galley.size().y * 0.5),
                title_galley,
                p.text,
            );
        } else {
            let sub_galley = painter.layout(
                sub,
                theme::font(theme::text::CAPTION),
                p.text_muted,
                max_text_w,
            );
            let total_h = title_galley.size().y + 1.0 + sub_galley.size().y;
            let top = rect.center().y - total_h * 0.5;
            painter.galley(egui::pos2(text_left, top), title_galley.clone(), p.text);
            painter.galley(
                egui::pos2(text_left, top + title_galley.size().y + 1.0),
                sub_galley,
                p.text_muted,
            );
        }
        theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn connection_fields_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
    editing: bool,
) -> bool {
    let p = theme::palette();
    let focus_first = std::mem::take(&mut mem.focus_first);
    let mut field_enter = false;
    let brand_hint = i18n::preset_hint(&mem.form.preset);

    theme::settings_group(ui, |ui| {
        let gap = 14.0;
        let col_w = ((ui.available_width() - gap) * 0.5).max(150.0);

        if editing {
            ui.label(
                RichText::new(i18n::t(Key::AddCamName))
                    .font(theme::font_semibold(theme::text::CAPTION))
                    .color(p.text_muted),
            );
            let name_resp = ui.add(
                egui::TextEdit::singleline(&mut mem.form.name).desired_width(ui.available_width()),
            );
            theme::focus_if(ui, &name_resp, focus_first);
            field_enter |= theme::text_edit_enter(ui, &name_resp);
            ui.add_space(theme::space::SM);
        }

        // Row 1: IP / Host + Brand preset.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let lbl = ui.label(
                        RichText::new(i18n::t(Key::AddCamIp))
                            .font(theme::font_semibold(theme::text::CAPTION))
                            .color(p.text_muted),
                    );
                    let resp = ui
                        .add(
                            egui::TextEdit::singleline(&mut mem.form.host)
                                .hint_text("192.168.1.50")
                                .desired_width(col_w),
                        )
                        .labelled_by(lbl.id);
                    if !editing {
                        theme::focus_if(ui, &resp, focus_first);
                    }
                    field_enter |= theme::text_edit_enter(ui, &resp);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let lbl = ui.label(
                        RichText::new(i18n::t(Key::AddCamBrand))
                            .font(theme::font_semibold(theme::text::CAPTION))
                            .color(p.text_muted),
                    );
                    let combo = egui::ComboBox::from_id_salt("camdeck.add_camera.preset")
                        .width(col_w)
                        .selected_text(mem.form.preset.as_str())
                        .show_ui(ui, |ui| {
                            for preset_item in presets() {
                                ui.selectable_value(
                                    &mut mem.form.preset,
                                    preset_item.key.as_str().to_owned(),
                                    preset_item.key.as_str(),
                                );
                            }
                        });
                    let combo = combo.response.labelled_by(lbl.id);
                    if let Some(hint) = brand_hint {
                        combo.on_hover_text(hint);
                    }
                },
            );
        });

        ui.add_space(theme::space::SM);

        // Row 2: Username + Password (with eye toggle when adding).
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let lbl = ui.label(
                        RichText::new(i18n::t(Key::AddCamUsername))
                            .font(theme::font_semibold(theme::text::CAPTION))
                            .color(p.text_muted),
                    );
                    let resp = ui
                        .add(
                            egui::TextEdit::singleline(&mut mem.form.username)
                                .hint_text("admin")
                                .desired_width(col_w),
                        )
                        .labelled_by(lbl.id);
                    field_enter |= theme::text_edit_enter(ui, &resp);
                },
            );
            if !editing {
                ui.allocate_ui_with_layout(
                    egui::vec2(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let lbl = ui.label(
                            RichText::new(i18n::t(Key::AddCamPassword))
                                .font(theme::font_semibold(theme::text::CAPTION))
                                .color(p.text_muted),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let edit_w = (col_w - 34.0).max(90.0);
                            let secret_resp = ui
                                .add(
                                    egui::TextEdit::singleline(&mut mem.form.secret)
                                        .password(!mem.show_secret)
                                        .hint_text(i18n::t(Key::AddCamPasswordOptional))
                                        .desired_width(edit_w),
                                )
                                .labelled_by(lbl.id);
                            field_enter |= theme::text_edit_enter(ui, &secret_resp);
                            if let Some(hint) = brand_hint {
                                secret_resp.on_hover_text(hint);
                            }
                            if eye_toggle_button(ui, mem.show_secret).clicked() {
                                mem.show_secret = !mem.show_secret;
                            }
                        });
                    },
                );
            }
        });

        ui.add_space(theme::space::SM);

        // Collapsible advanced ports & generic RTSP paths.
        let generic = mem.form.preset == GENERIC;
        let advanced_salt = if generic {
            "camdeck.add_camera.advanced_generic"
        } else {
            "camdeck.add_camera.advanced"
        };
        let adv = egui::CollapsingHeader::new(
            RichText::new(i18n::t(Key::AddCamAdvanced))
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text_muted),
        )
        .id_salt(advanced_salt)
        .default_open(generic)
        .show(ui, |ui| {
            let mut enter = false;
            ui.add_space(theme::space::XS);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    egui::vec2(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let lbl = ui.label(
                            RichText::new(i18n::t(Key::AddCamRtspPort))
                                .font(theme::font_semibold(theme::text::CAPTION))
                                .color(p.text_muted),
                        );
                        let r = ui
                            .add(
                                egui::TextEdit::singleline(&mut mem.form.rtsp_port)
                                    .hint_text("554")
                                    .desired_width(col_w),
                            )
                            .labelled_by(lbl.id);
                        enter |= theme::text_edit_enter(ui, &r);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let lbl = ui.label(
                            RichText::new(i18n::t(Key::AddCamOnvifPort))
                                .font(theme::font_semibold(theme::text::CAPTION))
                                .color(p.text_muted),
                        );
                        let r = ui
                            .add(
                                egui::TextEdit::singleline(&mut mem.form.onvif_port)
                                    .hint_text("80")
                                    .desired_width(col_w),
                            )
                            .labelled_by(lbl.id);
                        enter |= theme::text_edit_enter(ui, &r);
                    },
                );
            });
            if generic {
                ui.add_space(theme::space::XS);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let lbl = ui.label(
                                RichText::new(i18n::t(Key::AddCamMainPath))
                                    .font(theme::font_semibold(theme::text::CAPTION))
                                    .color(p.text_muted),
                            );
                            let r = ui
                                .add(
                                    egui::TextEdit::singleline(&mut mem.form.main_path)
                                        .desired_width(col_w),
                                )
                                .labelled_by(lbl.id);
                            enter |= theme::text_edit_enter(ui, &r);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let lbl = ui.label(
                                RichText::new(i18n::t(Key::AddCamSubPath))
                                    .font(theme::font_semibold(theme::text::CAPTION))
                                    .color(p.text_muted),
                            );
                            let r = ui
                                .add(
                                    egui::TextEdit::singleline(&mut mem.form.sub_path)
                                        .desired_width(col_w),
                                )
                                .labelled_by(lbl.id);
                            enter |= theme::text_edit_enter(ui, &r);
                        },
                    );
                });
            }
            enter
        });
        field_enter |= adv.body_returned.unwrap_or(false);

        if !editing {
            ui.add_space(theme::space::SM);
            test_connection_row(ui, ctx, dialogs, mem);
        }
    });

    field_enter
}

fn eye_toggle_button(ui: &mut egui::Ui, revealed: bool) -> egui::Response {
    let p = theme::palette();
    let tip = i18n::t(Key::AddCamShowPassword);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), Sense::click());
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, revealed, tip));
    if ui.is_rect_visible(rect) {
        let cr = CornerRadius::same(theme::radius::CONTROL);
        let fill = if revealed {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.bg_rail
        };
        let stroke = Stroke::new(1.0, if revealed { p.accent } else { p.border });
        ui.painter()
            .rect(rect, cr, fill, stroke, egui::StrokeKind::Inside);
        let ic_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0));
        icons::paint(
            ui.painter(),
            ic_rect,
            Icon::Eye,
            if revealed { p.accent } else { p.text_muted },
        );
        theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn test_connection_row(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) {
    let p = theme::palette();
    let state = lock(&mem.test).clone();
    let running = matches!(state, TestState::Running);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        if theme::add_button(
            ui,
            ButtonKind::Secondary,
            i18n::t(Key::AddCamTest),
            !running,
        )
        .clicked()
        {
            trigger_test(ctx, dialogs, mem);
        }
        match state {
            TestState::Idle => {}
            TestState::Running => {
                ui.spinner();
                ui.label(
                    RichText::new(i18n::t(Key::AddCamTesting))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text_muted),
                );
            }
            TestState::Done(Ok(summary)) => {
                ui.label(
                    RichText::new(i18n::add_cam_test_ok(&summary))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.online),
                );
            }
            TestState::Done(Err(e)) => {
                ui.label(
                    RichText::new(i18n::add_cam_test_failed(&e))
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.danger),
                );
            }
        }
    });
}

// ---------------------------------------------------------------------------------------
// Step 3: Finish (status banner + Camera Name + summary)
// ---------------------------------------------------------------------------------------

fn step_finish(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialogs: &DialogContext<'_>,
    mem: &mut AddCameraState,
) -> bool {
    let p = theme::palette();
    let focus_first = std::mem::take(&mut mem.focus_first);
    let test_state = lock(&mem.test).clone();
    let mut field_enter = false;

    // Top status banner (green connected or accent ready).
    let (connected, title, detail) = match &test_state {
        TestState::Done(Ok(summary)) => (true, i18n::t(Key::AddCamConnectedTitle), summary.clone()),
        _ => (
            false,
            i18n::t(Key::AddCamReadyTitle),
            i18n::t(Key::AddCamReadyDesc).to_owned(),
        ),
    };
    egui::Frame::new()
        .fill(if connected { p.info_bg } else { p.accent_soft })
        .stroke(Stroke::new(
            1.0,
            if connected { p.online } else { p.accent },
        ))
        .corner_radius(theme::radius::MODAL)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ic_rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
                icons::paint(
                    ui.painter(),
                    ic_rect.shrink(2.0),
                    Icon::Check,
                    if connected { p.online } else { p.accent },
                );
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(theme::font(theme::text::BODY))
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(detail)
                            .font(theme::font(theme::text::BODY_SM))
                            .color(p.text_muted),
                    );
                });
            });
        });

    ui.add_space(theme::space::MD);

    // Camera Name field.
    theme::settings_group(ui, |ui| {
        let lbl = ui.label(
            RichText::new(i18n::t(Key::AddCamName))
                .font(theme::font_semibold(theme::text::BODY_SM))
                .color(p.text),
        );
        ui.add_space(4.0);
        let name_resp = ui
            .add(egui::TextEdit::singleline(&mut mem.form.name).desired_width(ui.available_width()))
            .labelled_by(lbl.id);
        theme::focus_if(ui, &name_resp, focus_first);
        field_enter |= theme::text_edit_enter(ui, &name_resp);
    });

    ui.add_space(theme::space::MD);

    // Compact read-only connection summary (never displays secret).
    theme::settings_group(ui, |ui| {
        theme::settings_row(ui, i18n::t(Key::AddCamIp), None, |ui| {
            ui.label(
                RichText::new(mem.form.host.trim())
                    .font(FontId::new(theme::text::BODY_SM, FontFamily::Monospace))
                    .color(p.text),
            );
        });
        theme::settings_divider(ui);
        theme::settings_row(ui, i18n::t(Key::AddCamBrand), None, |ui| {
            ui.label(
                RichText::new(mem.form.preset.as_str())
                    .font(theme::font(theme::text::BODY_SM))
                    .color(p.text),
            );
        });
        if !mem.form.username.trim().is_empty() {
            theme::settings_divider(ui);
            theme::settings_row(ui, i18n::t(Key::AddCamUsername), None, |ui| {
                ui.label(
                    RichText::new(mem.form.username.trim())
                        .font(FontId::new(theme::text::BODY_SM, FontFamily::Monospace))
                        .color(p.text),
                );
            });
        }
        if !connected {
            theme::settings_divider(ui);
            test_connection_row(ui, ctx, dialogs, mem);
        }
    });

    field_enter
}

// ---------------------------------------------------------------------------------------
// Edit mode (saved LAN camera)
// ---------------------------------------------------------------------------------------

fn edit_section(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    original: &CameraView,
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) -> bool {
    let ctx = ui.ctx().clone();
    let enter = connection_fields_card(ui, &ctx, dialogs, mem, true);
    ui.add_space(theme::space::MD);
    test_connection_row(ui, &ctx, dialogs, mem);
    ui.add_space(theme::space::MD);
    secret_section(ui, dialogs, original, mem, msgs);
    enter
}

fn secret_section(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    original: &CameraView,
    mem: &mut AddCameraState,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_group(ui, |ui| {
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
                        match change_secret(
                            &original.id,
                            &mut mem.new_secret,
                            dialogs.store.as_ref(),
                        ) {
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
    });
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
            provider: ProviderId::lan(),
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

    /// A secret store that counts reads.
    #[derive(Default)]
    struct CountingStore {
        inner: InMemorySecretStore,
        reads: std::sync::atomic::AtomicUsize,
    }

    impl SecretStore for CountingStore {
        fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.get(r)
        }
        fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
            self.inner.set(r, s)
        }
        fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
            self.inner.delete(r)
        }
    }

    #[tokio::test]
    async fn the_test_probe_does_not_read_the_stored_password_while_a_new_one_is_asked_for() {
        use std::sync::atomic::Ordering;
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let store = Arc::new(CountingStore::default());
        store
            .set(&CredentialRef::lan("6f1c"), &SecretString::from(FAKE))
            .expect("set");
        let mut f = form("");
        f.host = server.address().ip().to_string();
        f.onvif_port = server.address().port().to_string();
        let spec = spec_of(&build_config(&f, DeviceId::lan("test"), false).expect("valid"));

        let locked = test_device("6f1c", spec.clone(), store.clone(), true).expect("device");
        let _ = locked.probe().await;
        assert_eq!(
            store.reads.load(Ordering::SeqCst),
            0,
            "the stored password was read"
        );

        // The same probe without the lock does read it, so the check above means something.
        let open = test_device("6f1c", spec, store.clone(), false).expect("device");
        let _ = open.probe().await;
        assert!(store.reads.load(Ordering::SeqCst) > 0);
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
            step: AddStep::Finish,
            method: AddMethod::Manual,
            form: form(FAKE),
            new_secret: "FAKE-NEW-PASS".into(),
            editing: Some(DeviceId::lan("cam-1")),
            ..AddCameraState::default()
        };
        let dbg = format!("{st:?}");
        assert!(!dbg.contains(FAKE));
        assert!(!dbg.contains("FAKE-NEW-PASS"));

        st.reset();
        assert_eq!(st.step, AddStep::Choose);
        assert_eq!(st.method, AddMethod::Scan);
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
            step: AddStep::Finish,
            method: AddMethod::Manual,
            form: form(FAKE),
            ..AddCameraState::default()
        };
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: Step 3 requests focus on the camera Name field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs, &mut mem);
            assert!(msgs.is_empty());
        });
        assert!(!mem.focus_first, "focus request should be consumed");

        // Frame 2: focus takes effect on the Name TextEdit.
        let mut focused_after_open = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs, &mut mem);
            assert!(msgs.is_empty());
            focused_after_open = ui.memory(|m| m.focused().is_some());
        });
        assert!(
            focused_after_open,
            "name field should gain focus after request_focus()"
        );

        // Frame 3: pressing Enter in the focused Name field submits AddCamera + CloseDialog.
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

    #[test]
    fn choose_step_routes_bridge_and_import_and_advances_lan_methods() {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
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
        let ctx = egui::Context::default();

        // Scan advances to Connect.
        let mut mem = AddCameraState::default();
        let mut msgs = Vec::new();
        advance_from_choose(&ctx, &dialogs, &mut mem, &mut msgs);
        assert_eq!(mem.step, AddStep::Connect);
        assert!(msgs.is_empty());

        // Bridge opens the Bridges dialog.
        let mut mem = AddCameraState {
            method: AddMethod::Bridge,
            ..AddCameraState::default()
        };
        let mut msgs = Vec::new();
        advance_from_choose(&ctx, &dialogs, &mut mem, &mut msgs);
        assert!(matches!(msgs.as_slice(), [Msg::OpenBridges]));

        // Import opens the Import dialog.
        let mut mem = AddCameraState {
            method: AddMethod::Import,
            ..AddCameraState::default()
        };
        let mut msgs = Vec::new();
        advance_from_choose(&ctx, &dialogs, &mut mem, &mut msgs);
        assert!(matches!(msgs.as_slice(), [Msg::OpenImport]));
    }
}
