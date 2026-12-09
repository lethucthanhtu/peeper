//! Hearth Notification Center (picture cards) and full-viewport picture lightbox.

mod card;
mod empty;
mod filters;
#[cfg(test)]
mod kittest_tests;
mod lightbox;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Layout, RichText, Sense, Stroke,
};

use camdeck_core::caps::EventKind;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::Image;

use super::TileSource;
use super::icons::{self, Icon};
use super::modal::{self, PanelSpec};
use super::theme::{self, ButtonKind, radius, space, text};
use crate::i18n::{self, Key};
use crate::picture_cache::PictureCache;
use crate::state::{AlarmView, AppState, Banner, BannerKind, Msg, ThumbState};

use self::card::*;
use self::empty::*;
use self::filters::*;
use self::lightbox::*;

/// Width and 16:9 height of a notification card picture (Hearth).
const CARD_PIC_W: f32 = 164.0;
const CARD_PIC_H: f32 = 92.0;
/// Square icon tile size for events without a picture (Hearth `.nic`).
const CARD_ICON_BOX: f32 = 54.0;

/// High-level Hearth quick filter category shown as pill chips at the top of Notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NotifCategory {
    #[default]
    All,
    People,
    Motion,
    System,
}

impl NotifCategory {
    pub const ALL: [NotifCategory; 4] = [
        NotifCategory::All,
        NotifCategory::People,
        NotifCategory::Motion,
        NotifCategory::System,
    ];

    pub fn matches(self, kind: &EventKind) -> bool {
        use EventKind as K;
        match self {
            NotifCategory::All => true,
            NotifCategory::People => matches!(kind, K::Person | K::Face),
            NotifCategory::Motion => matches!(
                kind,
                K::Motion | K::Pir | K::Intrusion | K::LineCrossing | K::Vehicle | K::Pet
            ),
            NotifCategory::System => !matches!(
                kind,
                K::Person
                    | K::Face
                    | K::Motion
                    | K::Pir
                    | K::Intrusion
                    | K::LineCrossing
                    | K::Vehicle
                    | K::Pet
            ),
        }
    }

    fn icon(self) -> Option<Icon> {
        match self {
            NotifCategory::All => None,
            NotifCategory::People => Some(Icon::Person),
            NotifCategory::Motion => Some(Icon::Motion),
            NotifCategory::System => Some(Icon::Warning),
        }
    }

    fn label(self, all_count: usize) -> String {
        match self {
            NotifCategory::All => format!("{} {all_count}", i18n::t(Key::NotifFilterAll)),
            NotifCategory::People => i18n::t(Key::NotifFilterPeople).to_owned(),
            NotifCategory::Motion => i18n::t(Key::NotifFilterMotion).to_owned(),
            NotifCategory::System => i18n::t(Key::NotifFilterSystem).to_owned(),
        }
    }
}

/// Gap between the filter controls.
const SELECTOR_GAP: f32 = 6.0;

/// Width of each of the two selectors on their line of `avail` px. A lone selector keeps the same
/// width, so it does not jump when the other one appears.
fn selector_width(avail: f32) -> f32 {
    ((avail - SELECTOR_GAP) / 2.0).floor().max(80.0)
}

/// The category chips on a single line (no wrapping). `active` is `None` while a single-kind
/// filter overrides the categories. Returns the chip that was clicked.
fn category_chips(
    ui: &mut egui::Ui,
    active: Option<NotifCategory>,
    total: usize,
) -> Option<NotifCategory> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SELECTOR_GAP;
        for cat in NotifCategory::ALL {
            let label = cat.label(total);
            if theme::chip(ui, cat.icon(), &label, active == Some(cat)).clicked() {
                picked = Some(cat);
            }
        }
    });
    picked
}

/// The kinds the filter offers: those present in the list, named kinds in
/// their fixed order first, then each unknown vendor code once.
fn filter_kinds(alarms: &[AlarmView]) -> Vec<EventKind> {
    let mut out: Vec<EventKind> = EventKind::KNOWN
        .iter()
        .filter(|k| alarms.iter().any(|a| &a.kind == *k))
        .cloned()
        .collect();
    for a in alarms {
        if a.kind.raw().is_some() && !out.contains(&a.kind) {
            out.push(a.kind.clone());
        }
    }
    out
}

/// Two ids name the same physical camera: the same id, or a LAN camera and a cloud device that
/// report matching serials (the "linked" pair of the grid, see `hidden_bridge_cameras`).
fn same_camera(tiles: &dyn TileSource, a: &DeviceId, b: &DeviceId) -> bool {
    if a == b {
        return true;
    }
    match (tiles.serial(a), tiles.serial(b)) {
        (Some(x), Some(y)) => crate::wiring::serials_match(&x, &y),
        _ => false,
    }
}

/// The cameras the filter lists: those of the grid, then the devices that only appear in the
/// alarms (a cloud device without a tile). A cloud device that is linked to a LAN camera is not
/// listed again, the LAN entry stands for both.
fn camera_choices(state: &AppState, tiles: &dyn TileSource) -> Vec<DeviceId> {
    let linked = super::grid::hidden_bridge_cameras(state, tiles);
    let mut out: Vec<DeviceId> = state
        .cameras
        .iter()
        .map(|c| &c.id)
        .filter(|id| !linked.contains(*id))
        .cloned()
        .collect();
    for a in &state.notifications.alarms {
        if !out.iter().any(|id| same_camera(tiles, id, &a.device_id)) {
            out.push(a.device_id.clone());
        }
    }
    out
}

/// The alarms that pass the camera and kind filters; the camera filter covers linked devices.
fn filtered_alarms<'a>(state: &'a AppState, tiles: &dyn TileSource) -> Vec<&'a AlarmView> {
    let n = &state.notifications;
    n.alarms
        .iter()
        .filter(|a| {
            n.filter_camera
                .as_ref()
                .is_none_or(|f| same_camera(tiles, &a.device_id, f))
        })
        .filter(|a| n.filter_kind.as_ref().is_none_or(|k| &a.kind == k))
        .collect()
}

/// Applies the Hearth quick category chip on top of `filtered_alarms`.
fn visible_alarms<'a>(
    state: &'a AppState,
    tiles: &dyn TileSource,
    category: NotifCategory,
) -> Vec<&'a AlarmView> {
    filtered_alarms(state, tiles)
        .into_iter()
        .filter(|a| category.matches(&a.kind))
        .collect()
}

#[derive(Default)]
pub struct NotificationsUiState {
    pub picture_texture: Option<(AlarmId, egui::TextureHandle)>,
    // For prev/next in picture viewer
    pub current_view_index: Option<usize>,
    pub current_view_device: Option<DeviceId>,
    // Picture cache for thumbnails (list + toast)
    pub picture_cache: PictureCache,
    /// Active Hearth quick filter chip.
    pub category: NotifCategory,
}

const ALARM_MAX_SIDE: u32 = 2048;

/// Decodes an alarm picture into an `egui::ColorImage` (full size).
pub fn decode_alarm_image(image: &Image) -> Option<egui::ColorImage> {
    crate::picture_cache::decode_color_image(&image.bytes, image.mime, ALARM_MAX_SIDE)
}

/// Saves an alarm picture to `dir` with an atomically allocated timestamped filename and returns
/// the written path. Uses `OpenOptions::create_new(true)` so concurrent saves never race or
/// overwrite an existing file.
fn save_alarm_picture(
    dir: &std::path::Path,
    alarm: Option<&AlarmView>,
    img: &Image,
) -> Result<PathBuf, camdeck_core::error::Error> {
    use std::io::Write;

    std::fs::create_dir_all(dir).map_err(|e| camdeck_core::error::Error::Io(e.to_string()))?;
    let ext = match img.mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        _ => "bin",
    };
    let ts = alarm
        .map(|a| a.at)
        .unwrap_or_else(SystemTime::now)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let stem = format!("alarm-{ts}");
    for suffix in 0u32..10_000 {
        let path = if suffix == 0 {
            dir.join(format!("{stem}.{ext}"))
        } else {
            dir.join(format!("{stem}-{suffix}.{ext}"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(&img.bytes)
                    .map_err(|e| camdeck_core::error::Error::Io(e.to_string()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(camdeck_core::error::Error::Io(e.to_string())),
        }
    }
    Err(camdeck_core::error::Error::Io(
        "could not allocate unique snapshot filename".into(),
    ))
}

/// What a click on an alarm card does: mark it read, then open its recording at the alarm time
/// (which starts playing on its own), or the picture when the camera has no playback.
pub(crate) fn open_alarm_msgs(state: &AppState, alarm: &AlarmView, has_playback: bool) -> Vec<Msg> {
    if alarm.detail.is_some() {
        return vec![Msg::MarkAlarmRead(alarm.id.clone())];
    }
    if has_playback {
        let at = alarm
            .at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        vec![
            Msg::MarkAlarmRead(alarm.id.clone()),
            Msg::OpenPlaybackAt(alarm.device_id.clone(), alarm.id.clone(), at),
        ]
    } else if alarm.has_picture {
        open_picture_msgs(state, alarm)
    } else {
        vec![Msg::MarkAlarmRead(alarm.id.clone())]
    }
}

/// What a toast click does for an alarm: what a card click opens, and the camera itself when
/// there is nothing to open (no playback, no picture, or a status entry), so the click always
/// brings something up.
pub(crate) fn toast_open_msgs(state: &AppState, alarm: &AlarmView, has_playback: bool) -> Vec<Msg> {
    let mut msgs = open_alarm_msgs(state, alarm, has_playback);
    if msgs.iter().all(|m| matches!(m, Msg::MarkAlarmRead(_))) {
        msgs.push(Msg::ToastActivated(alarm.device_id.clone()));
    }
    msgs
}

/// What a click on the preview inside an alarm card does: mark it read and open the lightbox,
/// even when the camera also has playback (a click elsewhere on the card opens playback).
fn open_picture_msgs(state: &AppState, alarm: &AlarmView) -> Vec<Msg> {
    let index = state
        .notifications
        .alarms
        .iter()
        .filter(|a| a.device_id == alarm.device_id && a.has_picture)
        .position(|a| a.id == alarm.id);
    vec![
        Msg::MarkAlarmRead(alarm.id.clone()),
        Msg::FetchAlarmPicture(alarm.device_id.clone(), alarm.id.clone(), index),
    ]
}

/// Renders the Hearth notification centre floating panel and full-viewport picture lightbox.
pub fn show_panel(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut NotificationsUiState,
    popups: &mut modal::PopupManager,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let lightbox_open = state.notifications.viewing_picture.is_some();
    let mut overlay_closed_from_panel = false;

    // 1. Notification Center Panel (drawn first so the full-viewport lightbox sits on top of it)
    if state.notifications.open {
        let pal = theme::palette();
        let mut panel_state = (&mut msgs, &mut *ui_state);
        let panel_event = modal::show_hearth_panel(
            ctx,
            popups,
            PanelSpec {
                id: egui::Id::unique("camdeck.notifications_panel"),
                kind: "notifications_panel",
                title: i18n::t(Key::NotificationsTitle),
                anchor: Align2::RIGHT_TOP,
                offset: egui::vec2(-space::LG, theme::size::TOOLBAR_H + space::SM),
                preferred_width: 460.0,
                default_height: 690.0,
            },
            Some(Icon::Bell),
            lightbox_open,
            &mut panel_state,
            |ui, (msgs, _)| {
                if state.notifications.unread > 0
                    && theme::icon_text_button(
                        ui,
                        ButtonKind::Ghost,
                        None,
                        i18n::t(Key::NotificationsMarkAllRead),
                        true,
                        true,
                    )
                    .clicked()
                {
                    msgs.push(Msg::MarkAllAlarmsRead);
                }
            },
            |ui, (msgs, ui_state)| {
                // Hearth filter chip strip (`.nfil`) + compact camera and single-kind selectors
                let total_in_cam = filtered_alarms(state, tiles).len();
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // The chips stay on one line; the two selectors get a line of their own
                        // and share it, so no control falls alone onto a second line.
                        let active_cat = state
                            .notifications
                            .filter_kind
                            .is_none()
                            .then_some(ui_state.category);
                        if let Some(cat) = category_chips(ui, active_cat, total_in_cam) {
                            ui_state.category = cat;
                            if state.notifications.filter_kind.is_some() {
                                msgs.push(Msg::FilterAlarmsKind(None));
                            }
                        }
                        let popup_h = modal::max_popup_height(ui.ctx().content_rect().height());
                        let cams = camera_choices(state, tiles);
                        let kinds = filter_kinds(&state.notifications.alarms);
                        let show_cam =
                            cams.len() > 1 || state.notifications.filter_camera.is_some();
                        let show_kind =
                            !kinds.is_empty() || state.notifications.filter_kind.is_some();
                        if show_cam || show_kind {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SELECTOR_GAP;
                                let combo_w = selector_width(ui.available_width());
                                if show_cam {
                                    let current_cam = state.notifications.filter_camera.as_ref();
                                    let cam_label = camera_filter_label(state);
                                    ui.allocate_ui(egui::vec2(combo_w, 28.0), |ui| {
                                        ui.set_max_width(combo_w);
                                        let combo = egui::ComboBox::from_id_salt(
                                            "camdeck.notif.filter_camera",
                                        )
                                        .selected_text(&cam_label)
                                        .width(combo_w)
                                        .truncate()
                                        .height(popup_h)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    current_cam.is_none(),
                                                    i18n::t(Key::NotificationsFilterAllCameras),
                                                )
                                                .clicked()
                                                && current_cam.is_some()
                                            {
                                                msgs.push(Msg::FilterAlarmsCamera(None));
                                            }
                                            for id in cams {
                                                let is_sel = current_cam == Some(&id);
                                                let name = state.display_name(&id);
                                                if ui.selectable_label(is_sel, name).clicked()
                                                    && !is_sel
                                                {
                                                    msgs.push(Msg::FilterAlarmsCamera(Some(id)));
                                                }
                                            }
                                        });
                                        name_selector(
                                            ui.ctx(),
                                            &combo.response,
                                            i18n::t(Key::NotificationsFilterCamera),
                                            &cam_label,
                                        );
                                    });
                                }
                                if show_kind {
                                    let current_kind = state.notifications.filter_kind.as_ref();
                                    let kind_label = match current_kind {
                                        Some(k) => i18n::event_kind_label(k).to_owned(),
                                        None => i18n::t(Key::NotificationsFilterKind).to_owned(),
                                    };
                                    ui.allocate_ui(egui::vec2(combo_w, 28.0), |ui| {
                                        ui.set_max_width(combo_w);
                                        let combo = egui::ComboBox::from_id_salt(
                                            "camdeck.notif.filter_kind",
                                        )
                                        .selected_text(&kind_label)
                                        .width(combo_w)
                                        .truncate()
                                        .height(popup_h)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    current_kind.is_none(),
                                                    i18n::t(Key::NotificationsFilterAllKinds),
                                                )
                                                .clicked()
                                                && current_kind.is_some()
                                            {
                                                msgs.push(Msg::FilterAlarmsKind(None));
                                            }
                                            for k in kinds {
                                                let is_sel = current_kind == Some(&k);
                                                let label = i18n::event_kind_label(&k);
                                                if ui.selectable_label(is_sel, label).clicked()
                                                    && !is_sel
                                                {
                                                    msgs.push(Msg::FilterAlarmsKind(Some(k)));
                                                }
                                            }
                                        });
                                        name_selector(
                                            ui.ctx(),
                                            &combo.response,
                                            i18n::t(Key::NotificationsFilterKind),
                                            &kind_label,
                                        );
                                    });
                                }
                            });
                        }
                    });
                let w = ui.available_width();
                let (sep, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), Sense::hover());
                ui.painter()
                    .hline(sep.x_range(), sep.center().y, Stroke::new(1.0, pal.border));
            },
            |ui, (msgs, ui_state), ()| {
                let list = visible_alarms(state, tiles, ui_state.category);
                if list.is_empty() {
                    show_empty(ui, empty_reason(state), ui_state, msgs);
                    return;
                }

                let now = SystemTime::now();
                let mut current_day: Option<String> = None;
                ui.spacing_mut().item_spacing.y = 8.0;

                for alarm in list {
                    let day_heading = i18n::alarm_day_heading(alarm.at, now);
                    if current_day.as_deref() != Some(day_heading.as_str()) {
                        if current_day.is_some() {
                            ui.add_space(6.0);
                        }
                        ui.label(
                            RichText::new(&day_heading)
                                .font(theme::font(text::CAPTION))
                                .color(pal.text_muted)
                                .strong(),
                        );
                        current_day = Some(day_heading);
                    }
                    show_alarm_card(
                        ui,
                        ctx,
                        state,
                        tiles,
                        alarm,
                        &mut ui_state.picture_cache,
                        msgs,
                    );
                }
                ui.add_space(space::SM);
            },
        );

        match panel_event {
            modal::PanelEvent::ClosePanel => msgs.push(Msg::CloseNotificationCenter),
            modal::PanelEvent::CloseOverlay => {
                ui_state.picture_texture = None;
                ui_state.current_view_index = None;
                ui_state.current_view_device = None;
                msgs.push(Msg::CloseAlarmPicture);
                overlay_closed_from_panel = true;
            }
            modal::PanelEvent::Open => {}
        }
    }

    // 2. Full-viewport Picture Lightbox (native viewport above the panel, or foreground overlay)
    if !overlay_closed_from_panel
        && let Some((dev_id, alarm_id, maybe_img, maybe_idx)) = &state.notifications.viewing_picture
    {
        show_lightbox(
            ctx,
            popups,
            state,
            tiles,
            ui_state,
            dev_id,
            alarm_id,
            maybe_img.as_ref(),
            *maybe_idx,
            &mut msgs,
        );
    }

    msgs
}
