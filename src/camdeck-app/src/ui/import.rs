//! UI: import.
//!
//! One-time import from EZVIZ Studio (arch §6.3). The Studio folder is read-only: only
//! `find_studio_profile` and `import_profile` touch it, and nothing is ever written there.
//!
//! Flow of the dialog: read the profile once when it opens, show the cameras and layout,
//! scan the LAN (3 s) and match the Studio serials to the found devices. Matched cameras get
//! their address filled in; for the others the user types an IP. "Nhập" turns the cameras that
//! have an address into LAN cameras (preset `ezviz-h8c`, `needs_secret = true`) and sends
//! [`Msg::ImportCameras`]; the dialog then lists what was added and what was left out and why
//! (`plan`, `summary`). Skip is remembered, so the offer does not come back on every start.
//! The secret is never asked here: the camera tile asks for it later.

use std::ffi::OsString;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, RichText};

use camdeck_config::import::{
    ImportResult, ImportedCamera, StudioProfile, default_search_roots, find_studio_profile,
    import_profile,
};
use camdeck_config::import_done::{ImportDone, read_import_done};
use camdeck_config::paths::DataDir;
use camdeck_core::sync::lock;
use camdeck_core::traits::DiscoveredDevice;
use camdeck_lan::discovery::match_serials;

use super::icons::Icon;
use super::settings::{DirRejected, accept_dir};
use super::theme::{self, ButtonKind, DialogAction, space};
use super::{DialogContext, modal};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::storage_drive;

mod plan;
mod summary;

use plan::{ImportPlan, camera_title, plan_import};
use summary::ImportSummary;

const IMPORT_DONE_VERSION: u32 = 1;
const SCAN_TIMEOUT: Duration = Duration::from_secs(3);
/// Dev-only override of the Studio folder (ignored by release builds).
const STUDIO_DIR_ENV: &str = "CAMDECK_STUDIO_DIR";

// ---------------------------------------------------------------------------------------
// Studio folder lookup
// ---------------------------------------------------------------------------------------

/// Folders searched for a Studio profile. An explicit `CAMDECK_HOME` is an isolated profile
/// (tests, demos), so the real Studio folders are never looked up then; only `CAMDECK_STUDIO_DIR`
/// can point the importer somewhere. Debug builds honour that override always; release builds
/// only with an explicit home.
pub fn studio_roots() -> Vec<PathBuf> {
    studio_roots_with(
        cfg!(debug_assertions),
        std::env::var_os("CAMDECK_HOME"),
        std::env::var_os(STUDIO_DIR_ENV),
        default_search_roots,
    )
}

fn studio_roots_with(
    debug: bool,
    env_home: Option<OsString>,
    override_dir: Option<OsString>,
    defaults: impl FnOnce() -> Vec<PathBuf>,
) -> Vec<PathBuf> {
    let isolated = is_isolated(env_home);
    match override_dir {
        Some(dir) if override_allowed(debug, isolated) && !dir.is_empty() => {
            vec![PathBuf::from(dir)]
        }
        _ if isolated => Vec::new(),
        _ => defaults(),
    }
}

/// Whether `CAMDECK_STUDIO_DIR` is read in this run, so the dialog can point to it.
fn studio_dir_override_allowed() -> bool {
    override_allowed(
        cfg!(debug_assertions),
        is_isolated(std::env::var_os("CAMDECK_HOME")),
    )
}

fn is_isolated(env_home: Option<OsString>) -> bool {
    env_home.is_some_and(|home| !home.is_empty())
}

fn override_allowed(debug: bool, isolated: bool) -> bool {
    debug || isolated
}

/// The first root that holds a Studio profile, with that root.
fn first_profile(roots: &[PathBuf]) -> Option<(PathBuf, StudioProfile)> {
    roots
        .iter()
        .find_map(|root| find_studio_profile(root).map(|p| (root.clone(), p)))
}

/// The profile to offer on first start: only while `import-done.toml` does not exist yet.
pub fn should_offer(roots: &[PathBuf], dir: &DataDir) -> Option<StudioProfile> {
    if read_import_done(dir).is_some() {
        return None;
    }
    first_profile(roots).map(|(_, profile)| profile)
}

/// What the dialog found in the Studio folder.
enum Loaded {
    NotFound,
    Failed(String),
    Ready { root: PathBuf, result: ImportResult },
}

fn load_studio(roots: &[PathBuf]) -> Loaded {
    let Some((root, profile)) = first_profile(roots) else {
        return Loaded::NotFound;
    };
    match import_profile(&profile) {
        Ok(result) => Loaded::Ready { root, result },
        Err(e) => Loaded::Failed(e.to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhotoDir {
    None,
    Accepted(PathBuf),
    Skipped(PathBuf, DirRejected),
}

pub fn photo_dir(r: &ImportResult) -> PhotoDir {
    match &r.photo_path {
        None => PhotoDir::None,
        Some(p) => match accept_dir(p) {
            Ok(dir) => PhotoDir::Accepted(dir),
            Err(why) => PhotoDir::Skipped(p.clone(), why),
        },
    }
}

/// The warning to show under an accepted photo folder: only when it is on the system drive
/// (owner decision D1: saving there is allowed, but the user is told).
fn photo_warning(photo: &PhotoDir, on_system_drive: bool) -> Option<&'static str> {
    (matches!(photo, PhotoDir::Accepted(_)) && on_system_drive)
        .then(storage_drive::system_drive_warning)
}

fn skipped_reason(why: DirRejected) -> &'static str {
    match why {
        DirRejected::SystemDrive => i18n::t(Key::ImportSkipReasonCDrive),
        DirRejected::NotAbsolute => i18n::t(Key::ImportSkipReasonRelative),
    }
}

fn endpoint_ip(d: &DiscoveredDevice) -> Option<IpAddr> {
    d.endpoint.host_str()?.trim_matches(['[', ']']).parse().ok()
}

fn found_ips(cameras: &[ImportedCamera], found: &[DiscoveredDevice]) -> Vec<Option<IpAddr>> {
    let serials: Vec<&str> = cameras.iter().map(|c| c.serial.as_str()).collect();
    match_serials(&serials, found)
        .into_iter()
        .map(|(_, hit)| hit.and_then(|j| found.get(j)).and_then(endpoint_ip))
        .collect()
}

/// `(serial, ip)` for every camera that has an address: the discovered one, else the typed one
/// if it parses as an IP.
fn address_matches(
    cameras: &[ImportedCamera],
    discovered: &[Option<IpAddr>],
    typed: &[String],
) -> Vec<(String, IpAddr)> {
    cameras
        .iter()
        .enumerate()
        .filter_map(|(i, cam)| {
            let ip = discovered
                .get(i)
                .copied()
                .flatten()
                .or_else(|| typed.get(i).and_then(|t| t.trim().parse::<IpAddr>().ok()))?;
            Some((cam.serial.clone(), ip))
        })
        .collect()
}

fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn import_done(root: &Path, r: &ImportResult) -> ImportDone {
    ImportDone {
        version: IMPORT_DONE_VERSION,
        imported_at: now_rfc3339(),
        source_root: root.to_path_buf(),
        serials: r.cameras.iter().map(|c| c.serial.clone()).collect(),
        skipped: false,
    }
}

// ---------------------------------------------------------------------------------------
// Dialog memory
// ---------------------------------------------------------------------------------------

type ScanResult = Result<Vec<DiscoveredDevice>, String>;
/// Filled by the scan task when it finishes.
type ScanSlot = Arc<Mutex<Option<ScanResult>>>;

/// Dialog-local state for Import; `open` resets it each time the dialog opens, however it closed.
#[derive(Default)]
pub struct ImportState {
    opened: bool,
    loaded: Option<Loaded>,
    /// `imported_at` of an earlier import, if `import-done.toml` exists.
    previous: Option<String>,
    /// Typed address per imported camera (same index as `ImportResult::cameras`).
    ips: Vec<String>,
    scan: Option<ScanSlot>,
    found: Option<ScanResult>,
    /// Set once Import was pressed: the dialog then shows the outcome instead of the list.
    summary: Option<ImportSummary>,
    focus_first: bool,
}

impl ImportState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The dialog opens: start from a fresh scan (Esc or the X do not reset it on close) and
    /// focus the first field.
    pub fn request_focus(&mut self) {
        self.opened = false;
        self.focus_first = true;
    }
}

/// When the cameras were imported before. A Skip is remembered in the same file, but nothing
/// was imported then.
fn previous_import(dir: &DataDir) -> Option<String> {
    read_import_done(dir)
        .filter(|d| !d.skipped)
        .map(|d| i18n::format_local_datetime(&d.imported_at))
}

fn open(mem: &mut ImportState, ctx: &egui::Context, dialogs: &DialogContext<'_>) {
    *mem = ImportState {
        opened: true,
        focus_first: mem.focus_first,
        ..ImportState::default()
    };
    mem.previous = previous_import(dialogs.data_dir);
    let loaded = load_studio(&studio_roots());
    if let Loaded::Ready { result, .. } = &loaded {
        mem.ips = vec![String::new(); result.cameras.len()];
    }
    let scan_wanted = matches!(&loaded, Loaded::Ready { result, .. } if !result.cameras.is_empty());
    mem.loaded = Some(loaded);
    if scan_wanted {
        start_scan(mem, ctx, dialogs);
    }
}

/// Starts a scan on the runtime; the result lands in `mem.found` via [`poll_scan`].
fn start_scan(mem: &mut ImportState, ctx: &egui::Context, dialogs: &DialogContext<'_>) {
    mem.scan = None;
    mem.found = None;
    let Some(discovery) = dialogs.discovery.cloned() else {
        return;
    };
    let slot: ScanSlot = Arc::default();
    let (out, ctx) = (slot.clone(), ctx.clone());
    dialogs.runtime_handle.spawn(async move {
        let result = discovery
            .scan(SCAN_TIMEOUT)
            .await
            .map_err(|e| e.to_string());
        *lock(&out) = Some(result);
        ctx.request_repaint();
    });
    mem.scan = Some(slot);
}

fn poll_scan(mem: &mut ImportState) {
    if mem.found.is_some() {
        return;
    }
    if let Some(slot) = &mem.scan
        && let Some(result) = lock(slot).take()
    {
        mem.found = Some(result);
    }
}

// ---------------------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------------------

/// Output of [`show_body`] passed into [`show_footer`].
pub struct ImportBody {
    rescan: bool,
    popup_was_open: bool,
    footer: ImportFooterKind,
}

enum ImportFooterKind {
    CloseOnly,
    Import {
        field_enter: bool,
        plan: ImportPlan,
        done: ImportDone,
        photo: PhotoDir,
    },
}

/// What the footer decided this frame.
struct FooterOutcome {
    msgs: Vec<Msg>,
    reset: bool,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut ImportState,
) -> Vec<Msg> {
    modal::show_inline(
        ui,
        "camdeck.import.inline",
        mem,
        |ui, mem| show_body(ui, state, dialogs, mem),
        |ui, mem, body| show_footer(ui, dialogs, mem, body),
    )
}

pub fn show_body(
    ui: &mut egui::Ui,
    _state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut ImportState,
) -> ImportBody {
    let ctx = ui.ctx().clone();
    let popup_was_open = egui::Popup::is_any_open(&ctx);

    if !mem.opened {
        open(mem, &ctx, dialogs);
    }
    poll_scan(mem);

    draw_body(ui, mem, dialogs.discovery.is_some(), popup_was_open)
}

pub fn show_footer(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    mem: &mut ImportState,
    body: ImportBody,
) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    let rescan = body.rescan;
    let FooterOutcome { msgs, reset } = run_footer(ui, mem, body);
    if reset {
        mem.reset();
    } else if rescan {
        start_scan(mem, &ctx, dialogs);
    }
    msgs
}

fn run_footer(ui: &mut egui::Ui, mem: &mut ImportState, body: ImportBody) -> FooterOutcome {
    let mut msgs = Vec::new();
    let mut reset = false;
    match body.footer {
        ImportFooterKind::CloseOnly => {
            let clicked = theme::dialog_actions_with_focus(
                ui,
                &[DialogAction::primary(i18n::t(Key::Close))],
                std::mem::take(&mut mem.focus_first),
            );
            if clicked == Some(0) || theme::dialog_enter(ui, false, body.popup_was_open) {
                msgs.push(Msg::CloseDialog);
                reset = true;
            }
        }
        ImportFooterKind::Import {
            field_enter,
            plan,
            done,
            photo,
        } => {
            let ready = !plan.configs.is_empty();
            let import_label = i18n::import_action_count(plan.configs.len());
            let clicked = theme::dialog_actions_with_focus(
                ui,
                &[
                    DialogAction::secondary(i18n::t(Key::Skip)),
                    DialogAction::primary(&import_label)
                        .enabled(ready)
                        .disabled_tip(i18n::t(Key::ImportNeedIpTip)),
                ],
                std::mem::take(&mut mem.focus_first),
            );
            if clicked == Some(0) {
                // Remember the choice, unless an earlier import or skip is on record already.
                if mem.previous.is_none() {
                    msgs.push(Msg::SkipImport(ImportDone {
                        skipped: true,
                        ..done
                    }));
                }
                msgs.push(Msg::CloseDialog);
                reset = true;
            } else if clicked == Some(1)
                || (theme::dialog_enter(ui, field_enter, body.popup_was_open) && ready)
            {
                let ImportPlan { configs, skipped } = plan;
                mem.summary = Some(ImportSummary::new(configs.len(), skipped));
                mem.focus_first = true;
                msgs.push(Msg::ImportCameras(configs, done));
                if let PhotoDir::Accepted(p) = photo {
                    msgs.push(Msg::SetSnapshotDir(Some(p)));
                }
            }
        }
    }
    FooterOutcome { msgs, reset }
}

/// Collapsed "Details" section: source path, previous import, Studio layout, snapshot-folder
/// status and (when a scan finished) the number of devices found. Its id is a fixed salt, not
/// derived from the translated heading, so the open state survives a language change.
fn details_section(
    ui: &mut egui::Ui,
    root: &Path,
    previous: Option<&str>,
    result: &ImportResult,
    photo: &PhotoDir,
    scan_count: Option<usize>,
) {
    let p = theme::palette();
    let small = |ui: &mut egui::Ui, text: String, color: egui::Color32| {
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .font(theme::font(theme::text::CAPTION))
                    .color(color),
            )
            .wrap(),
        );
    };
    theme::settings_group(ui, |ui| {
        egui::CollapsingHeader::new(
            RichText::new(i18n::t(Key::ImportDetails))
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text_muted),
        )
        .id_salt("camdeck.import.details")
        .default_open(false)
        .show(ui, |ui| {
            small(ui, i18n::import_source(root), p.text);
            if let Some(at) = previous {
                small(ui, i18n::import_previous(at), p.text_muted);
            }
            if let Some(layout) = &result.layout {
                small(
                    ui,
                    i18n::import_layout(usize::from(layout.layout_count), layout.slots.len()),
                    p.text,
                );
            }
            match photo {
                PhotoDir::None => {}
                PhotoDir::Accepted(path) => small(ui, i18n::import_photo_accepted(path), p.text),
                PhotoDir::Skipped(path, why) => small(
                    ui,
                    i18n::import_photo_skipped(path, skipped_reason(*why)),
                    p.text_muted,
                ),
            }
            if let Some(n) = scan_count {
                small(ui, i18n::import_found_devices(n), p.text);
            }
        });
    });
}

/// A wrapped line of muted body text, the dialog's helper and status voice.
fn muted(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme::font(theme::text::BODY_SM))
                .color(theme::palette().text_muted),
        )
        .wrap(),
    );
}

/// A wrapped line of body text led by a warning icon, so the warning does not rest on colour.
fn warning_line(ui: &mut egui::Ui, text: &str) {
    let p = theme::palette();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        super::icons::glyph(ui, Icon::Warning, 14.0, p.warning);
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .font(theme::font(theme::text::BODY_SM))
                    .color(p.text),
            )
            .wrap(),
        );
    });
}

/// Whether the typed address is text that is not an IP address. An empty box is not invalid, it
/// is just not filled in yet.
fn ip_is_invalid(typed: &str) -> bool {
    let t = typed.trim();
    !t.is_empty() && t.parse::<IpAddr>().is_err()
}

/// Whether a camera row prints its serial under the title. A camera with no name (or one named
/// like its serial) is titled by the serial already, so printing it again would show it twice.
fn shows_serial(cam: &ImportedCamera) -> bool {
    let serial = cam.serial.trim();
    !serial.is_empty() && !camera_title(cam).eq_ignore_ascii_case(serial)
}

/// Width of the address box of a camera row.
const IP_FIELD_W: f32 = 140.0;

/// One camera of the card: its name and serial on the left, the address on the right (found on
/// the LAN, or a box to type it in). Returns whether Enter was pressed in the box.
fn camera_row(
    ui: &mut egui::Ui,
    cam: &ImportedCamera,
    found: Option<IpAddr>,
    typed: Option<&mut String>,
    focus_first: &mut bool,
) -> bool {
    let p = theme::palette();
    let mut field_enter = false;
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(camera_title(cam))
                    .font(theme::font(theme::text::BODY_SM))
                    .color(p.text),
            );
            if shows_serial(cam) {
                ui.label(
                    RichText::new(&cam.serial)
                        .font(egui::FontId::new(
                            theme::text::CAPTION,
                            egui::FontFamily::Monospace,
                        ))
                        .color(p.text_muted),
                );
            }
        });
        match (found, typed) {
            (Some(ip), _) => {
                let font = egui::FontId::new(theme::text::BODY_SM, egui::FontFamily::Monospace);
                let text = ip.to_string();
                let w = ui
                    .painter()
                    .layout_no_wrap(text.clone(), font.clone(), p.text)
                    .size()
                    .x;
                ui.add_space((ui.available_width() - w).max(space::MD));
                ui.label(RichText::new(text).font(font).color(p.text))
                    .on_hover_text(i18n::t(Key::ImportIpFoundTip));
            }
            (None, Some(buf)) => {
                let invalid = ip_is_invalid(buf);
                ui.add_space((ui.available_width() - IP_FIELD_W).max(space::MD));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_width(IP_FIELD_W);
                    // A label that stays while typing (the hint text disappears).
                    let label = i18n::t(Key::ImportIpLabel);
                    ui.label(
                        RichText::new(label)
                            .font(theme::font(theme::text::CAPTION))
                            .color(p.text_muted),
                    );
                    let mut edit = egui::TextEdit::singleline(buf)
                        .hint_text(i18n::t(Key::ImportColIp))
                        .desired_width(IP_FIELD_W);
                    if invalid {
                        edit = edit.text_color(p.danger);
                    }
                    let resp = ui.add(edit);
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
                    });
                    theme::focus_if(ui, &resp, std::mem::take(focus_first));
                    field_enter |= theme::text_edit_enter(ui, &resp);
                    if invalid {
                        // Not colour alone: an icon and the words.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            super::icons::glyph(ui, Icon::Warning, 12.0, p.danger);
                            ui.label(
                                RichText::new(i18n::t(Key::ImportIpInvalid))
                                    .font(theme::font(theme::text::CAPTION))
                                    .color(p.danger),
                            );
                        });
                    }
                });
            }
            (None, None) => {
                ui.add_space((ui.available_width() - 12.0).max(space::MD));
                ui.label(RichText::new("\u{2014}").color(p.text_faint));
            }
        }
    });
    ui.add_space(space::SM);
    field_enter
}

/// Draws the scrollable body of the dialog and returns data for the sticky footer.
fn draw_body(
    ui: &mut egui::Ui,
    mem: &mut ImportState,
    can_scan: bool,
    popup_was_open: bool,
) -> ImportBody {
    if let Some(summary) = &mem.summary {
        summary::draw(ui, summary);
        return ImportBody {
            rescan: false,
            popup_was_open,
            footer: ImportFooterKind::CloseOnly,
        };
    }
    if !can_scan {
        muted(ui, i18n::t(Key::ImportNoScanner));
    }

    let mut rescan = false;
    let ImportState {
        loaded,
        previous,
        ips,
        scan,
        found,
        focus_first,
        ..
    } = mem;
    let scanning = scan.is_some() && found.is_none();

    let (root, result) = match loaded {
        Some(Loaded::Ready { root, result }) => (root, result),
        other => {
            match other {
                Some(Loaded::Failed(e)) => theme::error_notice(ui, &i18n::import_load_failed(e)),
                _ => {
                    muted(ui, i18n::t(Key::ImportNotFound));
                    if studio_dir_override_allowed() {
                        muted(ui, i18n::t(Key::ImportStudioDirHint));
                    }
                }
            }
            return ImportBody {
                rescan: false,
                popup_was_open,
                footer: ImportFooterKind::CloseOnly,
            };
        }
    };

    let photo = photo_dir(result);
    if result.cameras.is_empty() {
        muted(ui, i18n::t(Key::ImportEmpty));
        ui.add_space(space::MD);
        details_section(
            ui,
            root.as_path(),
            previous.as_deref(),
            result,
            &photo,
            None,
        );
        return ImportBody {
            rescan: false,
            popup_was_open,
            footer: ImportFooterKind::CloseOnly,
        };
    }

    muted(ui, i18n::t(Key::ImportHelper));
    ui.add_space(space::MD);
    let found_list: &[DiscoveredDevice] = match &*found {
        Some(Ok(devices)) => devices,
        _ => &[],
    };
    let discovered = found_ips(&result.cameras, found_list);
    let mut field_enter = false;
    theme::settings_group(ui, |ui| {
        ui.add_space(space::SM);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::t(Key::ImportCamerasHeading))
                    .font(theme::font(theme::text::BODY))
                    .strong()
                    .color(theme::palette().text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_text_button(
                    ui,
                    ButtonKind::Secondary,
                    Some(Icon::Refresh),
                    i18n::t(Key::AddCamRescan),
                    true,
                    can_scan && !scanning,
                )
                .clicked()
                {
                    rescan = true;
                }
            });
        });
        if scanning {
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, i18n::t(Key::ImportScanning));
            });
        } else if let Some(Err(e)) = &*found {
            ui.add_space(space::XS);
            theme::error_notice(ui, &i18n::import_scan_failed(e));
        }
        ui.add_space(space::SM);
        for (i, cam) in result.cameras.iter().enumerate() {
            theme::settings_divider(ui);
            field_enter |= camera_row(
                ui,
                cam,
                discovered.get(i).copied().flatten(),
                ips.get_mut(i),
                focus_first,
            );
        }
    });
    ui.add_space(space::MD);

    let scan_count = found.as_ref().and_then(|f| f.as_ref().ok()).map(Vec::len);
    details_section(
        ui,
        root.as_path(),
        previous.as_deref(),
        result,
        &photo,
        scan_count,
    );
    let on_system_drive =
        matches!(&photo, PhotoDir::Accepted(p) if storage_drive::is_on_system_drive(p));
    if let Some(warning) = photo_warning(&photo, on_system_drive) {
        ui.add_space(space::MD);
        warning_line(ui, warning);
    }

    let matches = address_matches(&result.cameras, &discovered, ips);
    let plan = plan_import(result, &matches);
    let done = import_done(root, result);
    ImportBody {
        rescan,
        popup_was_open,
        footer: ImportFooterKind::Import {
            field_enter,
            plan,
            done,
            photo,
        },
    }
}

#[cfg(test)]
fn draw(
    ui: &mut egui::Ui,
    mem: &mut ImportState,
    can_scan: bool,
    popup_was_open: bool,
) -> FooterOutcome {
    let body = draw_body(ui, mem, can_scan, popup_was_open);
    run_footer(ui, mem, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use camdeck_config::import::ImportedLayout;
    use camdeck_config::import_done::write_import_done;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/studio");

    fn cam(name: &str, serial: &str) -> ImportedCamera {
        ImportedCamera {
            name: name.into(),
            serial: serial.into(),
        }
    }

    fn result(cameras: Vec<ImportedCamera>) -> ImportResult {
        ImportResult {
            cameras,
            layout: None,
            photo_path: None,
        }
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_serial_is_printed_once() {
        assert!(shows_serial(&cam("Cổng trước", "FAKESN0001")));
        assert!(
            !shows_serial(&cam("", "FAKESN0001")),
            "no name: the title is the serial"
        );
        assert!(
            !shows_serial(&cam("  fakesn0001 ", "FAKESN0001")),
            "named like its serial"
        );
        assert!(!shows_serial(&cam("Sân sau", " ")), "nothing to print");
        assert_eq!(camera_title(&cam("", " SN9 ")), "SN9");
        assert_eq!(camera_title(&cam(" Sân sau ", "SN9")), "Sân sau");
    }

    #[test]
    fn an_address_is_invalid_only_when_typed_and_not_an_ip() {
        assert!(!ip_is_invalid(""));
        assert!(!ip_is_invalid("   "));
        assert!(!ip_is_invalid(" 192.168.1.50 "));
        assert!(!ip_is_invalid("fe80::1"));
        assert!(ip_is_invalid("192.168.1"));
        assert!(ip_is_invalid("camera.local"));
    }

    #[test]
    fn typed_addresses_fill_in_only_when_valid() {
        let cameras = vec![
            cam("A", "FAKESN0001"),
            cam("B", "FAKESN0002"),
            cam("C", "FAKESN0003"),
        ];
        let discovered = vec![Some(ip("10.0.0.1")), None, None];
        let typed = vec!["ignored".to_owned(), " 10.0.0.2 ".into(), "10.0.0".into()];
        let m = address_matches(&cameras, &discovered, &typed);
        assert_eq!(
            m,
            vec![
                ("FAKESN0001".to_owned(), ip("10.0.0.1")),
                ("FAKESN0002".to_owned(), ip("10.0.0.2")),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn photo_dir_on_c_is_skipped_and_other_drive_accepted() {
        let with = |p: &str| ImportResult {
            photo_path: Some(PathBuf::from(p)),
            ..ImportResult::default()
        };
        assert_eq!(
            photo_dir(&with(r"C:\Users\x\Pictures")),
            PhotoDir::Skipped(
                PathBuf::from(r"C:\Users\x\Pictures"),
                DirRejected::SystemDrive
            )
        );
        assert_eq!(
            photo_dir(&with(r"E:\Photos")),
            PhotoDir::Accepted(PathBuf::from(r"E:\Photos"))
        );
        assert_eq!(photo_dir(&ImportResult::default()), PhotoDir::None);
    }

    #[test]
    fn relative_photo_path_is_skipped() {
        let r = ImportResult {
            photo_path: Some(PathBuf::from("photos")),
            ..ImportResult::default()
        };
        assert_eq!(
            photo_dir(&r),
            PhotoDir::Skipped(PathBuf::from("photos"), DirRejected::NotAbsolute)
        );
    }

    #[test]
    fn the_studio_dir_hint_shows_only_when_the_override_is_read() {
        assert!(override_allowed(true, is_isolated(None)));
        assert!(override_allowed(
            false,
            is_isolated(Some(OsString::from("home")))
        ));
        assert!(!override_allowed(false, is_isolated(None)));
        assert!(!override_allowed(false, is_isolated(Some(OsString::new()))));
    }

    #[test]
    fn studio_dir_override_only_in_debug_or_isolated_and_when_non_empty() {
        let defaults = || vec![PathBuf::from("default-root")];
        let over = || Some(OsString::from("override-root"));
        assert_eq!(
            studio_roots_with(true, None, over(), defaults),
            vec![PathBuf::from("override-root")]
        );
        assert_eq!(studio_roots_with(false, None, over(), defaults), defaults());
        assert_eq!(
            studio_roots_with(true, None, Some(OsString::new()), defaults),
            defaults()
        );
        assert_eq!(studio_roots_with(true, None, None, defaults), defaults());
    }

    #[test]
    fn an_explicit_home_never_looks_up_the_real_studio_folders() {
        let defaults = || vec![PathBuf::from("real-studio")];
        let home = || Some(OsString::from("fresh-home"));
        for debug in [true, false] {
            assert!(studio_roots_with(debug, home(), None, defaults).is_empty());
            assert!(studio_roots_with(debug, home(), Some(OsString::new()), defaults).is_empty());
            assert_eq!(
                studio_roots_with(debug, home(), Some(OsString::from("manual")), defaults),
                vec![PathBuf::from("manual")]
            );
            assert_eq!(
                studio_roots_with(debug, Some(OsString::new()), None, defaults),
                defaults()
            );
        }
    }

    #[test]
    fn isolated_home_offers_nothing_even_with_a_studio_profile_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let studio = synthetic_studio(tmp.path());
        let roots = studio_roots_with(false, Some(OsString::from("fresh-home")), None, || {
            vec![studio.clone()]
        });
        assert!(should_offer(&roots, &data_dir(&tmp)).is_none());
        assert!(matches!(load_studio(&roots), Loaded::NotFound));
    }

    fn data_dir(t: &tempfile::TempDir) -> DataDir {
        DataDir::resolve(Some(t.path().join("data").into()), Path::new("E:\\unused"))
    }

    /// A Studio folder built from the synthetic fixtures, inside `base`.
    fn synthetic_studio(base: &Path) -> PathBuf {
        let root = base.join("Ezviz Studio");
        let config = root.join("config");
        std::fs::create_dir_all(&config).unwrap();
        let fixtures = Path::new(FIXTURES);
        for file in [
            "AppConfig.ini",
            "DevInfoConfig.ini",
            "PlayScene_fakeuser.ini",
        ] {
            std::fs::copy(fixtures.join(file), config.join(file)).unwrap();
        }
        std::fs::copy(fixtures.join("UserConfig.xml"), root.join("UserConfig.xml")).unwrap();
        root
    }

    #[test]
    fn no_studio_folder_means_no_offer() {
        let t = tempfile::tempdir().unwrap();
        let dir = data_dir(&t);
        let roots = vec![t.path().join("missing"), t.path().to_path_buf()];
        assert_eq!(should_offer(&roots, &dir), None);
        assert_eq!(should_offer(&[], &dir), None);
        assert!(matches!(load_studio(&roots), Loaded::NotFound));
    }

    #[test]
    fn offer_only_until_import_done_is_written() {
        let t = tempfile::tempdir().unwrap();
        let dir = data_dir(&t);
        let root = synthetic_studio(t.path());
        let roots = vec![t.path().join("missing"), root.clone()];

        let profile = should_offer(&roots, &dir).expect("offered on first start");
        assert_eq!(profile.config_dir, root.join("config"));

        let done = ImportDone {
            version: 1,
            imported_at: "2026-11-22T10:00:00Z".into(),
            source_root: root,
            serials: vec!["FAKESN0001".into()],
            skipped: false,
        };
        write_import_done(&dir, &done).unwrap();
        assert_eq!(should_offer(&roots, &dir), None);
    }

    #[test]
    fn a_remembered_skip_stops_the_offer() {
        let t = tempfile::tempdir().unwrap();
        let dir = data_dir(&t);
        let root = synthetic_studio(t.path());
        let roots = vec![root.clone()];
        assert!(should_offer(&roots, &dir).is_some());

        let loaded = load_studio(&roots);
        let Loaded::Ready { result, .. } = loaded else {
            panic!("fixture folder should load");
        };
        let skip = ImportDone {
            skipped: true,
            ..import_done(&root, &result)
        };
        write_import_done(&dir, &skip).unwrap();
        assert_eq!(should_offer(&roots, &dir), None);
        assert_eq!(
            previous_import(&dir),
            None,
            "a skip is not an earlier import"
        );

        write_import_done(&dir, &import_done(&root, &result)).unwrap();
        assert!(previous_import(&dir).is_some());
    }

    #[test]
    fn opening_again_after_an_esc_close_runs_open_afresh() {
        let mut mem = ImportState {
            opened: true,
            previous: Some("yesterday".to_owned()),
            summary: Some(ImportSummary::new(1, Vec::new())),
            ..ImportState::default()
        };
        mem.request_focus();
        assert!(
            !mem.opened,
            "the next frame runs `open`, which starts from a clean state"
        );
        assert!(mem.focus_first);
    }

    #[test]
    fn synthetic_studio_folder_imports_to_h8c_configs() {
        let t = tempfile::tempdir().unwrap();
        let root = synthetic_studio(t.path());
        let Loaded::Ready {
            root: found_root,
            result,
        } = load_studio(std::slice::from_ref(&root))
        else {
            panic!("fixture folder should load");
        };
        assert_eq!(found_root, root);
        let serials: Vec<&str> = result.cameras.iter().map(|c| c.serial.as_str()).collect();
        assert_eq!(serials, ["FAKESN0001", "FAKESN0002", "FAKESN0003"]);

        let matches = [
            ("FAKESN0001".to_owned(), ip("192.168.1.10")),
            ("fakesn0003".to_owned(), ip("192.168.1.12")),
        ];
        let plan = plan_import(&result, &matches);
        assert_eq!(plan.configs.len(), 2);
        assert!(plan.configs.iter().all(|c| c.needs_secret));
        assert_eq!(plan.skipped.len(), 1, "FAKESN0002 has no address");

        let done = import_done(&root, &result);
        assert_eq!(done.version, IMPORT_DONE_VERSION);
        assert_eq!(done.serials.len(), 3);
        assert_eq!(done.source_root, root);
        assert!(!done.skipped);
        assert!(done.imported_at.ends_with('Z'), "{}", done.imported_at);
        assert!(!format!("{done:?}").contains("SENTINEL"));
    }

    #[test]
    fn skip_reasons_come_from_the_catalogue_and_differ() {
        let c = skipped_reason(DirRejected::SystemDrive);
        let rel = skipped_reason(DirRejected::NotAbsolute);
        assert_eq!(c, i18n::t(Key::ImportSkipReasonCDrive));
        assert_eq!(rel, i18n::t(Key::ImportSkipReasonRelative));
        assert_ne!(c, rel);
    }

    #[test]
    fn empty_studio_closes_on_enter_and_resets() {
        let mut mem = ImportState {
            opened: true,
            loaded: Some(Loaded::Ready {
                root: PathBuf::from(r"E:\Studio"),
                result: result(Vec::new()),
            }),
            ..ImportState::default()
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let enter = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut out = None;
        theme::run_headless(&ctx, enter, |ui| {
            out = Some(draw(ui, &mut mem, false, false))
        });
        let out = out.unwrap();
        assert!(out.reset);
        assert!(matches!(out.msgs.as_slice(), [Msg::CloseDialog]));
    }

    #[test]
    fn layout_type_is_available_for_the_summary() {
        let l = ImportedLayout {
            layout_count: 4,
            slots: vec![(0, "FAKESN0001".into())],
        };
        assert_eq!((l.layout_count, l.slots.len()), (4, 1));
    }

    #[test]
    fn first_unmatched_ip_field_gets_focus_on_open() {
        let mut mem = ImportState {
            opened: true,
            loaded: Some(Loaded::Ready {
                root: PathBuf::from(r"E:\Studio"),
                result: result(vec![
                    cam("Cổng trước", "FAKESN0001"),
                    cam("Sân sau", "FAKESN0002"),
                    cam("Hành lang", "FAKESN0003"),
                ]),
            }),
            ips: vec![String::new(), String::new(), String::new()],
            found: Some(Ok(vec![DiscoveredDevice {
                endpoint: "http://192.168.1.10:80/onvif/device_service"
                    .parse()
                    .unwrap(),
                manufacturer: None,
                model: None,
                name: None,
                serial: Some("FAKESN0001".into()),
                suggested_preset: None,
            }])),
            ..ImportState::default()
        };
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: dialog requests focus on the first unmatched camera's IP field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let out = draw(ui, &mut mem, false, false);
            assert!(out.msgs.is_empty());
        });
        assert!(!mem.focus_first);

        // Frame 2: focus takes effect on that TextEdit.
        let mut focused = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = draw(ui, &mut mem, false, false);
            focused = ui.memory(|m| m.focused().is_some());
        });
        assert!(
            focused,
            "first unmatched IP field should gain focus on open"
        );

        // Frame 3: typing text lands in the first unmatched camera's IP buffer (index 1).
        let text_input = egui::RawInput {
            events: vec![egui::Event::Text("192.168.1.20".into())],
            ..egui::RawInput::default()
        };
        theme::run_headless(&ctx, text_input, |ui| {
            let _ = draw(ui, &mut mem, false, false);
        });
        assert!(mem.ips[0].is_empty());
        assert_eq!(mem.ips[1], "192.168.1.20");
        assert!(mem.ips[2].is_empty());
    }

    #[test]
    fn enter_with_valid_typed_ip_imports_and_keeps_the_dialog_for_the_summary() {
        let mut mem = ImportState {
            opened: true,
            loaded: Some(Loaded::Ready {
                root: PathBuf::from(r"E:\Studio"),
                result: result(vec![
                    cam("Cổng trước", "FAKESN0001"),
                    cam("Sân sau", "FAKESN0002"),
                ]),
            }),
            ips: vec!["192.168.1.50".into(), String::new()],
            found: Some(Ok(Vec::new())),
            ..ImportState::default()
        };
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: request focus on the first IP field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let out = draw(ui, &mut mem, false, false);
            assert!(out.msgs.is_empty());
            assert!(!out.reset);
        });
        // Frame 2: focus takes effect.
        let mut focused = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let out = draw(ui, &mut mem, false, false);
            assert!(out.msgs.is_empty());
            focused = ui.memory(|m| m.focused().is_some());
        });
        assert!(focused);

        // Frame 3: pressing Enter submits the import; the dialog stays open with the summary.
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
        let mut msgs = Vec::new();
        let mut reset = false;
        theme::run_headless(&ctx, enter_input, |ui| {
            let out = draw(ui, &mut mem, false, false);
            msgs = out.msgs;
            reset = out.reset;
        });
        assert!(!reset, "the summary is shown before the dialog closes");
        assert_eq!(msgs.len(), 1);
        assert!(matches!(
            &msgs[0],
            Msg::ImportCameras(configs, done)
                if configs.len() == 1
                    && configs[0].name == "Cổng trước"
                    && configs[0].host == "192.168.1.50"
                    && !done.skipped
        ));
        assert!(mem.summary.is_some());
    }

    fn ready_mem(previous: Option<&str>) -> ImportState {
        ImportState {
            opened: true,
            loaded: Some(Loaded::Ready {
                root: PathBuf::from(r"E:\Studio"),
                result: result(vec![cam("Cổng trước", "FAKESN0001")]),
            }),
            previous: previous.map(str::to_owned),
            ips: vec![String::new()],
            found: Some(Ok(Vec::new())),
            ..ImportState::default()
        }
    }

    /// The dialog under test plus everything its footer decided so far.
    struct Probe {
        mem: ImportState,
        msgs: Vec<Msg>,
        reset: bool,
    }

    fn probe(mem: ImportState) -> Harness<'static, Probe> {
        let mut h = Harness::builder()
            .with_size(egui::vec2(560.0, 600.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, p: &mut Probe| {
                    let out = draw(ui, &mut p.mem, false, false);
                    p.msgs.extend(out.msgs);
                    p.reset |= out.reset;
                },
                Probe {
                    mem,
                    msgs: Vec::new(),
                    reset: false,
                },
            );
        h.run();
        h
    }

    #[test]
    fn skip_is_remembered_once_and_never_overwrites_an_earlier_record() {
        let mut h = probe(ready_mem(None));
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::Skip))
            .click();
        h.run();
        assert!(h.state().reset);
        assert!(matches!(
            h.state().msgs.as_slice(),
            [Msg::SkipImport(done), Msg::CloseDialog] if done.skipped
        ));

        let mut h = probe(ready_mem(Some("2026-11-22 10:00")));
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::Skip))
            .click();
        h.run();
        assert!(matches!(h.state().msgs.as_slice(), [Msg::CloseDialog]));
    }

    #[test]
    fn importing_shows_how_many_were_added_and_which_were_skipped() {
        let mut mem = ready_mem(None);
        mem.loaded = Some(Loaded::Ready {
            root: PathBuf::from(r"E:\Studio"),
            result: result(vec![
                cam("Cổng trước", "FAKESN0001"),
                cam("Sân sau", "FAKESN0002"),
            ]),
        });
        mem.ips = vec!["192.168.1.50".into(), String::new()];
        let mut h = probe(mem);
        h.get_by_role_and_label(egui::Role::Button, &i18n::import_action_count(1))
            .click();
        h.run();
        h.run();
        assert!(!h.state().reset, "the dialog stays for the summary");
        assert!(matches!(
            h.state().msgs.first(),
            Some(Msg::ImportCameras(configs, _)) if configs.len() == 1
        ));
        h.get_by_label(&i18n::import_summary_title(1, 1));
        h.get_by_label_contains("Sân sau");
        h.get_by_label_contains(i18n::t(Key::ImportSkipNoAddress));
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::Close));
    }

    #[test]
    fn a_photo_folder_on_the_system_drive_gets_the_warning_only_when_accepted() {
        let accepted = PhotoDir::Accepted(PathBuf::from(r"C:\Photos"));
        assert_eq!(
            photo_warning(&accepted, true),
            Some(storage_drive::system_drive_warning())
        );
        assert_eq!(photo_warning(&accepted, false), None);
        assert_eq!(photo_warning(&PhotoDir::None, true), None);
        let skipped = PhotoDir::Skipped(PathBuf::from("photos"), DirRejected::NotAbsolute);
        assert_eq!(photo_warning(&skipped, true), None);
    }

    /// Puts the process-wide language back when the test ends, also when an assertion panics.
    struct RestoreLang(i18n::Lang);

    impl Drop for RestoreLang {
        fn drop(&mut self) {
            i18n::set_lang(self.0);
        }
    }

    fn found_device(serial: &str) -> DiscoveredDevice {
        DiscoveredDevice {
            endpoint: "http://192.168.1.10:80/onvif/device_service"
                .parse()
                .unwrap(),
            manufacturer: None,
            model: None,
            name: None,
            serial: Some(serial.into()),
            suggested_preset: None,
        }
    }

    #[test]
    fn the_dialog_fits_its_width_in_both_languages_for_every_row_kind() {
        let _restore = RestoreLang(i18n::current());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            for (w, h) in [(380.0_f32, 600.0_f32), (560.0, 600.0)] {
                for found in [
                    Some(Ok(vec![found_device("FAKESN0001")])),
                    Some(Err("scan failed".to_owned())),
                    None,
                ] {
                    let mut mem = ImportState {
                        opened: true,
                        loaded: Some(Loaded::Ready {
                            root: PathBuf::from(r"E:\Studio"),
                            result: result(vec![
                                cam("Cổng trước với một cái tên khá dài", "FAKESN0001"),
                                cam("Sân sau", "FAKESN0002"),
                                cam("Hành lang", "FAKESN0003"),
                            ]),
                        }),
                        ips: vec![String::new(), "192.168.1.20".into(), "not an ip".into()],
                        found,
                        ..ImportState::default()
                    };
                    let mut used = 0.0_f32;
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w + 40.0, h + 40.0),
                        )),
                        ..Default::default()
                    };
                    theme::run_headless(&ctx, input, |ui| {
                        let body = ui.scope(|ui| {
                            ui.set_max_size(egui::vec2(w, h));
                            draw_body(ui, &mut mem, true, false);
                        });
                        used = body.response.rect.width();
                    });
                    assert!(used <= w + 0.5, "{lang:?} {w}: body is {used} px wide");
                }
            }
        }
    }
}
