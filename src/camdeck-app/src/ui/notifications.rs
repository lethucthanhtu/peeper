//! Hearth Notification Center (picture cards) and full-viewport picture lightbox.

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

/// Semantic heading colour for an event kind on a notification card (Hearth `.nk`).
fn kind_heading_color(kind: &EventKind) -> egui::Color32 {
    let p = theme::palette();
    use EventKind as K;
    match kind {
        K::Person
        | K::Face
        | K::Intrusion
        | K::LineCrossing
        | K::Emergency
        | K::Smoke
        | K::Gas
        | K::Tamper => p.danger,
        K::LowBattery | K::Offline | K::Storage | K::WaterLeak | K::VideoLoss => p.warning,
        _ => p.text,
    }
}

/// What a list card's preview box shows.
enum RowThumb {
    Texture(egui::TextureHandle),
    /// Requested or waiting for a free fetch slot.
    Pending,
    /// Encrypted picture and the verification code is missing or wrong.
    Locked,
    /// No preview could be produced.
    Missing,
}

/// Resolves the preview of one alarm card without blocking: a cached texture, pixels that just
/// arrived (uploaded here, then handed back with `AlarmThumbTaken`), or a request for a card that
/// is on screen. Cards scrolled out of view never request anything.
fn row_thumb(
    ctx: &egui::Context,
    state: &AppState,
    cache: &mut PictureCache,
    alarm: &AlarmView,
    visible: bool,
    msgs: &mut Vec<Msg>,
) -> RowThumb {
    if let Some(tex) = cache.get(&alarm.device_id, &alarm.id, ctx) {
        return RowThumb::Texture(tex);
    }
    let key = (alarm.device_id.clone(), alarm.id.clone());
    match state.notifications.thumbs.get(&key) {
        Some(ThumbState::Ready(px)) => {
            let tex = cache.insert_pixels(alarm.device_id.clone(), alarm.id.clone(), px, ctx);
            msgs.push(Msg::AlarmThumbTaken(
                alarm.device_id.clone(),
                alarm.id.clone(),
            ));
            RowThumb::Texture(tex)
        }
        Some(ThumbState::Loading) => RowThumb::Pending,
        Some(ThumbState::Locked) => RowThumb::Locked,
        Some(ThumbState::Failed) => RowThumb::Missing,
        None => {
            if visible {
                msgs.push(Msg::RequestAlarmThumb(
                    alarm.device_id.clone(),
                    alarm.id.clone(),
                ));
            }
            RowThumb::Pending
        }
    }
}

/// Paints a rounded 16:9 preview with its bottom-right `HH:MM` timestamp badge.
fn paint_row_thumb(ui: &egui::Ui, rect: egui::Rect, thumb: &RowThumb) {
    let dark = theme::dark();
    let r = CornerRadius::same(radius::CONTROL);
    ui.painter().rect_filled(rect, r, dark.bg_tile);
    match thumb {
        RowThumb::Texture(tex) => {
            let tex_size = tex.size_vec2();
            if tex_size.x > 0.0 && tex_size.y > 0.0 {
                let scale = (rect.width() / tex_size.x).min(rect.height() / tex_size.y);
                let fitted = egui::Rect::from_center_size(rect.center(), tex_size * scale);
                egui::Image::new(tex).corner_radius(r).paint_at(ui, fitted);
            }
        }
        RowThumb::Locked => {
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
            icons::paint(ui.painter(), icon_rect, Icon::Lock, dark.text_faint);
        }
        RowThumb::Missing => {
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
            icons::paint(ui.painter(), icon_rect, Icon::Warning, dark.text_faint);
        }
        RowThumb::Pending => {}
    }
}

/// Paints the dark monospace `HH:MM` pill in the bottom-right corner of a picture.
fn paint_time_badge(painter: &egui::Painter, rect: egui::Rect, clock: &str) {
    let dark = theme::dark();
    let font_id = FontId::new(10.5, FontFamily::Monospace);
    let galley = painter.layout_no_wrap(clock.to_owned(), font_id, dark.white);
    let pad = egui::vec2(6.0, 2.0);
    let badge_size = galley.size() + pad * 2.0;
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.right() - badge_size.x - 6.0,
            rect.bottom() - badge_size.y - 6.0,
        ),
        badge_size,
    );
    painter.rect_filled(badge_rect, CornerRadius::same(radius::MD), dark.scrim);
    painter.galley(badge_rect.min + pad, galley, dark.white);
}

/// Makes the preview box a keyboard-focusable button that opens the lightbox. Registered after
/// the card-wide click target so it wins where the two overlap.
fn preview_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    alarm: &AlarmView,
    thumb: &RowThumb,
) -> egui::Response {
    let resp = ui.interact(
        rect,
        egui::Id::unique(("alarm_thumb", alarm.id.as_str())),
        Sense::click(),
    );
    let label = i18n::t(match thumb {
        RowThumb::Missing => Key::NotificationsPreviewUnavailable,
        _ => Key::NotificationsEnlargePicture,
    });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let pal = theme::palette();
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(radius::CONTROL),
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
        let hint_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
            egui::vec2(22.0, 22.0),
        );
        let dark = theme::dark();
        ui.painter()
            .rect_filled(hint_rect, CornerRadius::same(radius::MD), dark.scrim);
        icons::paint(
            ui.painter(),
            hint_rect.shrink(4.0),
            Icon::Fullscreen,
            dark.white,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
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

/// Picture-bearing alarms in display order (filtered list first, falling back to all alarms so
/// prev/next always works even if the active filter changed while viewing).
fn lightbox_sequence<'a>(
    state: &'a AppState,
    tiles: &dyn TileSource,
    category: NotifCategory,
    current_alarm: &AlarmId,
) -> Vec<&'a AlarmView> {
    let visible: Vec<&AlarmView> = visible_alarms(state, tiles, category)
        .into_iter()
        .filter(|a| a.has_picture)
        .collect();
    if visible.iter().any(|a| &a.id == current_alarm) {
        return visible;
    }
    state
        .notifications
        .alarms
        .iter()
        .filter(|a| a.has_picture)
        .collect()
}

/// Renders a translucent circular icon button inside the dark lightbox.
fn lightbox_circle_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    icon: Icon,
    tip: &str,
    enabled: bool,
) -> egui::Response {
    let pal = theme::palette();
    let dark = theme::dark();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    let bg = if !enabled {
        pal.lightbox_btn_bg.gamma_multiply(0.35)
    } else if resp.hovered() {
        pal.lightbox_btn_hover
    } else {
        pal.lightbox_btn_bg
    };
    let fg = if enabled { dark.white } else { dark.text_faint };
    ui.painter()
        .circle_filled(rect.center(), rect.width() * 0.5, bg);
    icons::paint(ui.painter(), rect.shrink(rect.width() * 0.28), icon, fg);
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
    } else {
        resp
    }
}

/// Renders a dark-translucent secondary button inside the lightbox caption bar (`Save picture`).
fn lightbox_secondary_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let pal = theme::palette();
    let dark = theme::dark();
    let fg = if enabled { dark.white } else { dark.text_faint };
    let font_id = theme::font(text::BODY);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let w = (28.0 + 15.0 + 6.0 + galley.size().x).ceil();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let bg = if enabled && resp.hovered() {
        pal.lightbox_btn_hover
    } else {
        pal.lightbox_btn_bg
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius::CONTROL), bg);
    let ic_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 14.0 + 7.5, rect.center().y),
        egui::vec2(15.0, 15.0),
    );
    icons::paint(ui.painter(), ic_rect, icon, fg);
    let text_pos = egui::pos2(rect.left() + 35.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, fg);
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Renders the Hearth full-viewport dark picture lightbox (`#screen=lightbox`).
///
/// Uses [`modal::show_lightbox_viewport`] so in production (native OS viewports) the lightbox
/// opens in its own frameless, raised, focused viewport above the Notification Center window,
/// while headless/embedded mode draws a full-viewport `Order::Foreground` overlay.
#[allow(clippy::too_many_arguments)]
fn show_lightbox(
    ctx: &egui::Context,
    popups: &mut modal::PopupManager,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut NotificationsUiState,
    dev_id: &DeviceId,
    alarm_id: &AlarmId,
    maybe_img: Option<&Image>,
    maybe_idx: Option<usize>,
    msgs: &mut Vec<Msg>,
) {
    if ui_state.current_view_device.as_ref() != Some(dev_id) {
        ui_state.current_view_device = Some(dev_id.clone());
    }
    ui_state.current_view_index = maybe_idx;

    let seq = lightbox_sequence(state, tiles, ui_state.category, alarm_id);
    let cur_pos = seq.iter().position(|a| &a.id == alarm_id);
    let prev_alarm = cur_pos.and_then(|i| (i > 0).then(|| seq[i - 1]));
    let next_alarm = cur_pos.and_then(|i| (i + 1 < seq.len()).then(|| seq[i + 1]));
    let alarm_meta = state
        .notifications
        .alarms
        .iter()
        .find(|a| &a.id == alarm_id);

    let spec = modal::ModalSpec::new(
        egui::Id::unique("camdeck.alarm_picture_viewer"),
        "alarm_picture_viewer",
        i18n::t(Key::NotificationsViewPicture),
    )
    .default_size(1040.0, 680.0)
    .min_size(520.0, 360.0)
    .resizable(true)
    .modal(true)
    .dismiss_on_outside_click(true);

    let mut go_prev = false;
    let mut go_next = false;
    let mut state_bundle = (&mut *msgs, &mut *ui_state);

    let close = modal::show_lightbox_viewport(
        ctx,
        popups,
        spec,
        &mut state_bundle,
        |ui, (msgs, ui_state), is_native| {
            let vp_ctx = ui.ctx().clone();
            let mut close =
                vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if prev_alarm.is_some()
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft))
            {
                go_prev = true;
            }
            if next_alarm.is_some()
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight))
            {
                go_next = true;
            }

            let viewport = ui.max_rect();
            if !viewport.is_positive() {
                return close;
            }
            let pal = theme::palette();
            let dark = theme::dark();

            let (bg_rect, bg_resp) =
                ui.allocate_exact_size(viewport.size(), Sense::click_and_drag());
            ui.painter().rect_filled(bg_rect, 0.0, pal.scrim_lightbox);

            // Compute centred 16:9 image stage + caption footer inside the dark scrim.
            let max_stage_w = (viewport.width() * 0.78).clamp(260.0, 980.0);
            let caption_h = 52.0;
            let max_stage_h = (viewport.height() - 96.0 - caption_h).max(160.0);
            let pic_w = max_stage_w.min(max_stage_h * (16.0 / 9.0));
            let pic_h = (pic_w * (9.0 / 16.0)).min(max_stage_h);
            let total_h = pic_h + 12.0 + caption_h;
            let top_y = (viewport.center().y - total_h * 0.5).max(viewport.top() + 24.0);
            let left_x = viewport.center().x - pic_w * 0.5;
            let pic_rect =
                egui::Rect::from_min_size(egui::pos2(left_x, top_y), egui::vec2(pic_w, pic_h));
            let caption_rect = egui::Rect::from_min_size(
                egui::pos2(left_x, pic_rect.bottom() + 12.0),
                egui::vec2(pic_w, caption_h),
            );

            // Picture surface (16 px radius)
            let pic_r = CornerRadius::same(radius::POPUP);
            ui.painter().rect_filled(pic_rect, pic_r, dark.bg_tile);

            match maybe_img {
                Some(img) => {
                    if ui_state.picture_texture.as_ref().map(|(id, _)| id) != Some(alarm_id)
                        && let Some(color_img) = decode_alarm_image(img)
                    {
                        let tex = ui.ctx().load_texture(
                            format!("alarm-pic-{}", alarm_id.as_str()),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        );
                        ui_state.picture_texture = Some((alarm_id.clone(), tex));
                    }
                    if let Some((_, tex)) = &ui_state.picture_texture {
                        let tex_size = tex.size_vec2();
                        if tex_size.x > 0.0 && tex_size.y > 0.0 {
                            let scale =
                                (pic_rect.width() / tex_size.x).min(pic_rect.height() / tex_size.y);
                            let fitted =
                                egui::Rect::from_center_size(pic_rect.center(), tex_size * scale);
                            egui::Image::new(tex)
                                .corner_radius(pic_r)
                                .paint_at(ui, fitted);
                        }
                    } else {
                        ui.painter().text(
                            pic_rect.center(),
                            Align2::CENTER_CENTER,
                            i18n::t(Key::NotificationsPictureError),
                            theme::font(text::BODY),
                            dark.text_muted,
                        );
                    }
                }
                None => {
                    ui.painter().text(
                        pic_rect.center(),
                        Align2::CENTER_CENTER,
                        i18n::t(Key::NotificationsPictureLoading),
                        theme::font(text::BODY),
                        dark.text_muted,
                    );
                }
            }

            if let Some(alarm) = alarm_meta {
                let clock = i18n::format_clock_hhmm(alarm.at);
                paint_time_badge(ui.painter(), pic_rect, &clock);
            }

            // Caption + Save picture / Play back bar
            ui.scope_builder(egui::UiBuilder::new().max_rect(caption_rect), |ui| {
                ui.horizontal_centered(|ui| {
                    let cam_name = state.display_name(dev_id);
                    let title = match alarm_meta {
                        Some(a) => format!("{cam_name} · {}", i18n::format_clock_hhmm(a.at)),
                        None => cam_name,
                    };
                    let subtitle = alarm_meta
                        .map(|a| i18n::event_kind_label(&a.kind))
                        .unwrap_or("");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(title)
                                .font(theme::font(text::TITLE))
                                .color(dark.white)
                                .strong(),
                        );
                        if !subtitle.is_empty() {
                            ui.label(
                                RichText::new(subtitle)
                                    .font(theme::font(text::BODY_SM))
                                    .color(pal.lightbox_sub),
                            );
                        }
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let has_pb = tiles
                            .capabilities(dev_id)
                            .and_then(|c| c.playback)
                            .is_some();
                        if has_pb
                            && let Some(alarm) = alarm_meta
                            && theme::icon_text_button(
                                ui,
                                ButtonKind::Primary,
                                Some(Icon::PlayOutline),
                                i18n::t(Key::NotificationsViewPlayback),
                                false,
                                true,
                            )
                            .clicked()
                        {
                            let at = alarm
                                .at
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs() as i64;
                            msgs.push(Msg::OpenPlaybackAt(dev_id.clone(), alarm_id.clone(), at));
                            close = true;
                        }
                        if lightbox_secondary_button(
                            ui,
                            Icon::Import,
                            i18n::t(Key::NotifSavePicture),
                            maybe_img.is_some(),
                        )
                        .clicked()
                            && let Some(img) = maybe_img
                        {
                            match save_alarm_picture(&state.snapshot_dir(), alarm_meta, img) {
                                Ok(path) => msgs.push(Msg::Banner(Banner {
                                    kind: BannerKind::Info,
                                    text: i18n::snapshot_saved(&path),
                                })),
                                Err(err) => msgs.push(Msg::Banner(Banner {
                                    kind: BannerKind::Error,
                                    text: i18n::snapshot_failed(&err),
                                })),
                            }
                        }
                    });
                });
            });

            // Floating circular Close (top-right) and Prev / Next (left/right edges)
            let close_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.right() - 16.0 - 40.0, viewport.top() + 16.0),
                egui::vec2(40.0, 40.0),
            );
            if lightbox_circle_button(
                ui,
                close_rect,
                egui::Id::unique("camdeck.lightbox.close"),
                Icon::Close,
                i18n::t(Key::NotifCloseLightbox),
                true,
            )
            .clicked()
            {
                close = true;
            }

            let prev_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.left() + 20.0, viewport.center().y - 22.0),
                egui::vec2(44.0, 44.0),
            );
            if lightbox_circle_button(
                ui,
                prev_rect,
                egui::Id::unique("camdeck.lightbox.prev"),
                Icon::ChevronLeft,
                i18n::t(Key::NotificationsPrevPicture),
                prev_alarm.is_some(),
            )
            .clicked()
            {
                go_prev = true;
            }

            let next_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.right() - 20.0 - 44.0, viewport.center().y - 22.0),
                egui::vec2(44.0, 44.0),
            );
            if lightbox_circle_button(
                ui,
                next_rect,
                egui::Id::unique("camdeck.lightbox.next"),
                Icon::ChevronRight,
                i18n::t(Key::NotificationsNextPicture),
                next_alarm.is_some(),
            )
            .clicked()
            {
                go_next = true;
            }

            let on_stage = |pos: egui::Pos2| {
                pic_rect.contains(pos)
                    || caption_rect.contains(pos)
                    || close_rect.contains(pos)
                    || prev_rect.contains(pos)
                    || next_rect.contains(pos)
            };
            // Clicking the dark backdrop outside the stage closes the lightbox; in native mode,
            // dragging the backdrop moves the frameless viewport.
            if is_native
                && bg_resp.drag_started_by(egui::PointerButton::Primary)
                && vp_ctx
                    .input(|i| i.pointer.press_origin())
                    .is_some_and(|pos| !on_stage(pos))
            {
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            } else if bg_resp.clicked()
                && vp_ctx
                    .input(|i| i.pointer.interact_pos())
                    .is_some_and(|pos| !on_stage(pos))
            {
                close = true;
            }
            close
        },
    );

    if go_prev && let Some(target) = prev_alarm {
        let target_idx = cur_pos.map(|i| i.saturating_sub(1));
        msgs.push(Msg::FetchAlarmPicture(
            target.device_id.clone(),
            target.id.clone(),
            target_idx,
        ));
    } else if go_next && let Some(target) = next_alarm {
        let target_idx = cur_pos.map(|i| i + 1);
        msgs.push(Msg::FetchAlarmPicture(
            target.device_id.clone(),
            target.id.clone(),
            target_idx,
        ));
    }

    if close {
        ui_state.picture_texture = None;
        ui_state.current_view_index = None;
        ui_state.current_view_device = None;
        msgs.push(Msg::CloseAlarmPicture);
    }
}

/// Renders one Hearth notification card (either a picture card or a 54 px icon card).
fn show_alarm_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    alarm: &AlarmView,
    cache: &mut PictureCache,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let is_unread = !alarm.read;
    let has_pb = tiles
        .capabilities(&alarm.device_id)
        .and_then(|c| c.playback)
        .is_some();

    let (fill, stroke) = if is_unread {
        (pal.bg_panel, Stroke::new(1.0, pal.border_strong))
    } else {
        (pal.bg_rail, Stroke::new(1.0, pal.border))
    };

    let mut preview: Option<(egui::Rect, RowThumb)> = None;
    let mut action_handled = false;

    let frame_resp = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(radius::MODAL)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                // Left media: 16:9 picture or 54x54 icon box
                if alarm.has_picture {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(CARD_PIC_W, CARD_PIC_H), Sense::hover());
                    let thumb = row_thumb(ctx, state, cache, alarm, ui.is_rect_visible(rect), msgs);
                    paint_row_thumb(ui, rect, &thumb);
                    paint_time_badge(ui.painter(), rect, &i18n::format_clock_hhmm(alarm.at));
                    preview = Some((rect, thumb));
                } else {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(CARD_ICON_BOX, CARD_ICON_BOX),
                        Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(radius::CONTROL),
                        pal.bg_active,
                    );
                    icons::paint(
                        ui.painter(),
                        rect.shrink(16.0),
                        icons::event_kind_icon(&alarm.kind),
                        pal.text_muted,
                    );
                }

                // Right body: colored event kind + time + unread dot, camera name, action buttons
                let body_w = ui.available_width().max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        body_w,
                        if alarm.has_picture {
                            CARD_PIC_H
                        } else {
                            CARD_ICON_BOX
                        },
                    ),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(body_w);
                        ui.spacing_mut().item_spacing.y = 3.0;

                        // Top header row: kind icon+label left, relative time + unread dot right
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if is_unread {
                                    let (dot_rect, _) = ui
                                        .allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                                    ui.painter()
                                        .circle_filled(dot_rect.center(), 4.0, pal.accent);
                                }
                                let rel_time = i18n::format_relative_time(alarm.at);
                                ui.label(
                                    RichText::new(rel_time)
                                        .font(theme::font(text::CAPTION))
                                        .color(pal.text_muted),
                                );
                                let kind_w = ui.available_width().max(40.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(kind_w, 18.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let kind_fg = kind_heading_color(&alarm.kind);
                                        icons::glyph(
                                            ui,
                                            icons::event_kind_icon(&alarm.kind),
                                            13.0,
                                            kind_fg,
                                        );
                                        let lbl = ui.add(
                                            egui::Label::new(
                                                RichText::new(i18n::event_kind_label(&alarm.kind))
                                                    .font(theme::font(text::BODY_SM))
                                                    .color(kind_fg)
                                                    .strong(),
                                            )
                                            .truncate(),
                                        );
                                        if let Some(code) = alarm.kind.raw()
                                            && code != crate::preset_schedule::EVENT_KIND
                                            && code != crate::area_sync::EVENT_KIND
                                        {
                                            lbl.on_hover_text(i18n::event_kind_raw_code(code));
                                        }
                                    },
                                );
                            });
                        });

                        // Camera name
                        ui.add(
                            egui::Label::new(
                                RichText::new(state.display_name(&alarm.device_id))
                                    .font(theme::font(text::BODY))
                                    .color(pal.text),
                            )
                            .truncate(),
                        );

                        if let Some(detail) = &alarm.detail {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail)
                                        .font(theme::font(text::CAPTION))
                                        .color(pal.warning),
                                )
                                .wrap(),
                            );
                        }

                        // Push action buttons toward the bottom on picture cards.
                        let extra = (ui.available_height() - 32.0).max(4.0);
                        ui.add_space(extra);

                        // Explicit action buttons for keyboard & gamepad navigation.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if alarm.has_picture {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Secondary,
                                    Some(Icon::Eye),
                                    i18n::t(Key::NotificationsViewPicture),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.extend(open_picture_msgs(state, alarm));
                                    action_handled = true;
                                }
                                if has_pb
                                    && theme::icon_text_button(
                                        ui,
                                        ButtonKind::Ghost,
                                        Some(Icon::PlayOutline),
                                        i18n::t(Key::NotificationsViewPlayback),
                                        true,
                                        true,
                                    )
                                    .clicked()
                                {
                                    msgs.extend(open_alarm_msgs(state, alarm, true));
                                    action_handled = true;
                                }
                            } else if alarm.kind.raw() == Some(crate::preset_schedule::EVENT_KIND) {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::Calendar),
                                    i18n::t(Key::NotifOpenSchedule),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.push(Msg::MarkAlarmRead(alarm.id.clone()));
                                    msgs.push(Msg::OpenPresetSchedule(alarm.device_id.clone()));
                                    action_handled = true;
                                }
                            } else if alarm.kind == EventKind::Offline {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::Refresh),
                                    i18n::t(Key::NotifReconnect),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.push(Msg::MarkAlarmRead(alarm.id.clone()));
                                    msgs.push(Msg::Retry(alarm.device_id.clone()));
                                    action_handled = true;
                                }
                            } else if has_pb
                                && theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::PlayOutline),
                                    i18n::t(Key::NotificationsViewPlayback),
                                    true,
                                    true,
                                )
                                .clicked()
                            {
                                msgs.extend(open_alarm_msgs(state, alarm, true));
                                action_handled = true;
                            }
                        });
                    },
                );
            });
        });

    // Card-wide click opens playback (registered first, then picture button wins on overlap).
    let row_sense = ui.interact(
        frame_resp.response.rect,
        egui::Id::unique(("alarm_row", alarm.id.as_str())),
        Sense::click(),
    );
    let mut picture_clicked = false;
    if let Some((rect, thumb)) = &preview {
        picture_clicked = preview_button(ui, *rect, alarm, thumb).clicked();
    }
    if action_handled {
        // Already handled by an explicit card button.
    } else if picture_clicked {
        msgs.extend(open_picture_msgs(state, alarm));
    } else if row_sense.clicked() {
        msgs.extend(open_alarm_msgs(state, alarm, has_pb));
    }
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
                                    let cam_label = match current_cam {
                                        Some(id) => state.display_name(id),
                                        None => i18n::t(Key::NotificationsFilterCamera).to_owned(),
                                    };
                                    ui.allocate_ui(egui::vec2(combo_w, 28.0), |ui| {
                                        ui.set_max_width(combo_w);
                                        egui::ComboBox::from_id_salt("camdeck.notif.filter_camera")
                                            .selected_text(cam_label)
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
                                                        msgs.push(Msg::FilterAlarmsCamera(Some(
                                                            id,
                                                        )));
                                                    }
                                                }
                                            });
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
                                        egui::ComboBox::from_id_salt("camdeck.notif.filter_kind")
                                            .selected_text(kind_label)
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
                    ui.add_space(space::XL);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(i18n::t(Key::NotificationsEmpty))
                                .font(theme::font(text::BODY))
                                .color(pal.text_muted),
                        );
                    });
                    ui.add_space(space::XL);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn view(kind: EventKind) -> AlarmView {
        AlarmView {
            id: AlarmId::new("a"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind,
            at: UNIX_EPOCH,
            has_picture: false,
            read: false,
            detail: None,
        }
    }

    struct NoTiles;
    impl TileSource for NoTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            None
        }
    }

    /// Size of the chip strip drawn into `width` px, with `total` alarms.
    fn chips_size(width: f32, total: usize) -> egui::Vec2 {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width + 40.0, 200.0),
            )),
            ..Default::default()
        };
        let mut size = egui::Vec2::ZERO;
        theme::run_headless(&ctx, input, |ui| {
            let shown = ui.scope(|ui| {
                ui.set_width(width);
                category_chips(ui, Some(NotifCategory::All), total)
            });
            size = shown.response.rect.size();
        });
        size
    }

    #[test]
    fn the_category_chips_fit_one_line_in_the_default_panel() {
        // The panel is 460 wide and its filter strip has 14 px of padding each side.
        let strip_w = 460.0 - 2.0 * 14.0;
        let restore = i18n::current();
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            for total in [0, 266, 12_345] {
                let size = chips_size(strip_w, total);
                assert!(size.y <= 28.5, "{lang:?} {total}: chips take {} px", size.y);
                assert!(
                    size.x <= strip_w + 0.5,
                    "{lang:?} {total}: {} px wide",
                    size.x
                );
            }
        }
        i18n::set_lang(restore);
    }

    #[test]
    fn two_selectors_share_a_line_without_overflowing() {
        let strip_w = 460.0 - 2.0 * 14.0;
        let w = selector_width(strip_w);
        assert!(2.0 * w + SELECTOR_GAP <= strip_w, "{w} px each");
        assert!(w >= 120.0, "wide enough for a camera name: {w}");
        // Never collapses below a usable width.
        assert_eq!(selector_width(10.0), 80.0);
    }

    #[test]
    fn category_chips_partition_event_kinds() {
        assert!(NotifCategory::People.matches(&EventKind::Person));
        assert!(NotifCategory::People.matches(&EventKind::Face));
        assert!(!NotifCategory::People.matches(&EventKind::Motion));

        assert!(NotifCategory::Motion.matches(&EventKind::Motion));
        assert!(NotifCategory::Motion.matches(&EventKind::Vehicle));
        assert!(!NotifCategory::Motion.matches(&EventKind::LowBattery));

        assert!(NotifCategory::System.matches(&EventKind::LowBattery));
        assert!(NotifCategory::System.matches(&EventKind::Offline));
        assert!(!NotifCategory::System.matches(&EventKind::Person));
    }

    #[test]
    fn switching_camera_filter_keeps_panel_geometry() {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let long = DeviceId::new("ezviz:long");
        state.cameras.push(crate::state::CameraView {
            id: long.clone(),
            name: "Camera phòng khách tầng hai phía cửa sổ ban công".into(),
            provider: camdeck_core::ids::ProviderId::lan(),
            preset: camdeck_core::ids::PresetKey::from("ezviz-h8c"),
            host: "192.0.2.10".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret: false,
        });
        state.notifications.open = true;
        for (i, dev) in [long.clone(), DeviceId::new("ezviz:cam")]
            .iter()
            .cycle()
            .take(12)
            .enumerate()
        {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("a{i}"));
            a.device_id = dev.clone();
            state.notifications.alarms.push(a);
        }

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        let panel_id = egui::Id::unique("camdeck.notifications_panel");
        let mut rect_for = |state: &AppState| {
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..egui::RawInput::default()
                };
                theme::run_headless(&ctx, input, |ui| {
                    let _ = show_panel(ui.ctx(), state, &NoTiles, &mut ui_state, &mut popups);
                });
            }
            ctx.memory(|m| m.area_rect(panel_id)).expect("panel shown")
        };

        let all = rect_for(&state);
        state.notifications.filter_camera = Some(long.clone());
        let one = rect_for(&state);
        state.notifications.filter_camera = None;
        let back = rect_for(&state);

        assert!(all.width() > 0.0);
        assert!(
            (one.width() - all.width()).abs() < 0.5 && (one.left() - all.left()).abs() < 0.5,
            "panel must keep its width and position when a camera is picked: {all:?} -> {one:?}"
        );
        assert!(
            (back.width() - all.width()).abs() < 0.5 && (back.top() - all.top()).abs() < 0.5,
            "panel must come back to the same geometry: {all:?} -> {back:?}"
        );
        assert!(
            back.right() <= screen.right(),
            "panel stays on screen: {back:?}"
        );
    }

    struct SerialTiles(Vec<(DeviceId, &'static str)>);
    impl TileSource for SerialTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            None
        }
        fn serial(&self, id: &DeviceId) -> Option<String> {
            self.0
                .iter()
                .find(|(d, _)| d == id)
                .map(|(_, s)| (*s).to_owned())
        }
    }

    fn camera(id: &str, name: &str, lan: bool) -> crate::state::CameraView {
        crate::state::CameraView {
            id: DeviceId::new(id),
            name: name.into(),
            provider: if lan {
                camdeck_core::ids::ProviderId::lan()
            } else {
                camdeck_core::ids::ProviderId::bridge("ezviz")
            },
            preset: camdeck_core::ids::PresetKey::from("ezviz-h8c"),
            host: String::new(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret: false,
        }
    }

    fn linked_state() -> (AppState, SerialTiles, tempfile::TempDir) {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        state.cameras.push(camera("lan:aaaa", "Gate", true));
        state
            .cameras
            .push(camera("bridge:ezviz:F1234567", "Gate (cloud)", false));
        state
            .cameras
            .push(camera("bridge:ezviz:G7654321", "Garage", false));
        let tiles = SerialTiles(vec![
            (DeviceId::new("lan:aaaa"), "F1234567"),
            (DeviceId::new("bridge:ezviz:F1234567"), "F1234567"),
            (DeviceId::new("bridge:ezviz:G7654321"), "G7654321"),
        ]);
        for (i, dev) in [
            "bridge:ezviz:F1234567",
            "bridge:ezviz:G7654321",
            "bridge:ezviz:F1234567",
        ]
        .iter()
        .enumerate()
        {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("a{i}"));
            a.device_id = DeviceId::new(*dev);
            state.notifications.alarms.push(a);
        }
        (state, tiles, home)
    }

    #[test]
    fn a_toast_click_with_nothing_to_open_still_focuses_the_camera() {
        let (mut state, _tiles, _home) = linked_state();
        let mut a = state.notifications.alarms[0].clone();
        a.has_picture = false;
        a.detail = None;
        state.notifications.alarms[0] = a.clone();
        let msgs = toast_open_msgs(&state, &a, false);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(_), Msg::ToastActivated(d)] if d == &a.device_id
        ));
        // With playback the event opens and no extra focus is added.
        let msgs = toast_open_msgs(&state, &a, true);
        assert!(matches!(msgs.last(), Some(Msg::OpenPlaybackAt(..))));
    }

    #[test]
    fn clicking_an_alarm_opens_its_playback_at_the_alarm_time() {
        let (mut state, _tiles, _home) = linked_state();
        let mut a = state.notifications.alarms[0].clone();
        a.at = UNIX_EPOCH + std::time::Duration::from_secs(1_700_001_200);
        a.has_picture = true;
        state.notifications.alarms[0] = a.clone();
        let msgs = open_alarm_msgs(&state, &a, true);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(d, id, 1_700_001_200)]
                if d == &a.device_id && id == &a.id
        ));
        let msgs = open_alarm_msgs(&state, &a, false);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
        ));
    }

    fn picture_alarm(id: &str) -> AlarmView {
        let mut a = view(EventKind::Motion);
        a.id = AlarmId::new(id);
        a.has_picture = true;
        a
    }

    fn one_pixel() -> crate::state::ThumbPixels {
        crate::state::ThumbPixels {
            size: [1, 1],
            rgba: std::sync::Arc::from(vec![9u8, 8, 7, 255]),
        }
    }

    fn empty_state() -> (AppState, tempfile::TempDir) {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        (
            AppState::new(&data_dir, &Config::default(), GridLayout::default()),
            home,
        )
    }

    #[test]
    fn a_visible_row_without_a_preview_requests_it_once_per_frame_and_off_screen_rows_do_not() {
        let (state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        let mut msgs = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, false, &mut msgs);
        assert!(matches!(t, RowThumb::Pending));
        assert!(msgs.is_empty());
        row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::RequestAlarmThumb(d, a)] if *d == alarm.device_id && *a == alarm.id
        ));
    }

    #[test]
    fn ready_pixels_become_a_cached_texture_and_are_handed_back() {
        let (mut state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        state.notifications.thumbs.insert(
            (alarm.device_id.clone(), alarm.id.clone()),
            ThumbState::Ready(one_pixel()),
        );
        let mut msgs = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs);
        assert!(matches!(t, RowThumb::Texture(_)));
        assert!(matches!(msgs.as_slice(), [Msg::AlarmThumbTaken(_, _)]));
        assert_eq!(cache.len(), 1);
        state.notifications.thumbs.clear();
        let mut later = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut later);
        assert!(matches!(t, RowThumb::Texture(_)));
        assert!(later.is_empty());
    }

    #[test]
    fn locked_and_failed_previews_never_request_again() {
        let (mut state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        let key = (alarm.device_id.clone(), alarm.id.clone());
        let mut msgs = Vec::new();
        state
            .notifications
            .thumbs
            .insert(key.clone(), ThumbState::Locked);
        assert!(matches!(
            row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs),
            RowThumb::Locked
        ));
        state.notifications.thumbs.insert(key, ThumbState::Failed);
        assert!(matches!(
            row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs),
            RowThumb::Missing
        ));
        assert!(msgs.is_empty());
    }

    #[test]
    fn the_panel_asks_for_previews_of_rows_with_pictures_and_draws_locked_ones() {
        let (mut state, _home) = empty_state();
        state.notifications.open = true;
        for i in 0..3 {
            state
                .notifications
                .alarms
                .push(picture_alarm(&format!("p{i}")));
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        let mut frame = |state: &AppState| {
            let mut out = Vec::new();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..egui::RawInput::default()
                };
                theme::run_headless(&ctx, input, |ui| {
                    out = show_panel(ui.ctx(), state, &NoTiles, &mut ui_state, &mut popups);
                });
            }
            out
        };
        let msgs = frame(&state);
        let requested = msgs
            .iter()
            .filter(|m| matches!(m, Msg::RequestAlarmThumb(_, _)))
            .count();
        assert_eq!(
            requested, 3,
            "every visible picture row asks for its preview"
        );

        for a in state.notifications.alarms.clone() {
            state
                .notifications
                .thumbs
                .insert((a.device_id, a.id), ThumbState::Locked);
        }
        let msgs = frame(&state);
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m, Msg::RequestAlarmThumb(_, _))),
            "locked previews are not requested again: {msgs:?}"
        );
    }

    #[test]
    fn linked_lan_and_cloud_camera_are_one_filter_entry() {
        let (state, tiles, _home) = linked_state();
        let ids: Vec<String> = camera_choices(&state, &tiles)
            .iter()
            .map(|d| d.as_str().to_owned())
            .collect();
        assert_eq!(ids, vec!["lan:aaaa", "bridge:ezviz:G7654321"]);
    }

    #[test]
    fn a_device_that_only_appears_in_alarms_is_a_filter_entry_once() {
        let (mut state, tiles, _home) = linked_state();
        for i in 0..2 {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("z{i}"));
            a.device_id = DeviceId::new("bridge:ezviz:Z0000001");
            state.notifications.alarms.push(a);
        }
        let ids = camera_choices(&state, &tiles);
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[2].as_str(), "bridge:ezviz:Z0000001");
    }

    #[test]
    fn filtering_by_the_lan_camera_lists_the_alarms_of_its_cloud_twin() {
        let (mut state, tiles, _home) = linked_state();
        state.notifications.filter_camera = Some(DeviceId::new("lan:aaaa"));
        let ids: Vec<&str> = filtered_alarms(&state, &tiles)
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, vec!["a0", "a2"]);
        state.notifications.filter_camera = Some(DeviceId::new("bridge:ezviz:G7654321"));
        assert_eq!(filtered_alarms(&state, &tiles).len(), 1);
        state.notifications.filter_camera = None;
        assert_eq!(filtered_alarms(&state, &tiles).len(), 3);
    }

    #[test]
    fn kind_filter_lists_present_kinds_and_keeps_unknown_codes() {
        let alarms = [
            view(EventKind::from("10099")),
            view(EventKind::Person),
            view(EventKind::Motion),
            view(EventKind::Person),
            view(EventKind::from("10099")),
        ];
        let kinds = filter_kinds(&alarms);
        assert_eq!(
            kinds,
            vec![
                EventKind::Motion,
                EventKind::Person,
                EventKind::from("10099")
            ]
        );
    }

    #[test]
    fn unknown_kind_chip_shows_a_generic_title_and_the_code() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let r = icons::event_kind_chip(
                ui,
                &EventKind::from("10099"),
                theme::font(text::CAPTION),
                theme::palette().text_muted,
            );
            assert!(r.rect.width() > 0.0);
        });
        assert_eq!(
            i18n::event_kind_label(&EventKind::from("10099")),
            i18n::t(Key::EventKindOther)
        );
        assert!(i18n::event_kind_raw_code("10099").contains("10099"));
    }

    #[test]
    fn clicking_the_preview_opens_the_picture_even_when_the_camera_has_playback() {
        let (mut state, _tiles, _home) = linked_state();
        let mut a = state.notifications.alarms[0].clone();
        a.has_picture = true;
        state.notifications.alarms[0] = a.clone();
        let msgs = open_picture_msgs(&state, &a);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(m), Msg::FetchAlarmPicture(d, p, Some(0))]
                if m == &a.id && d == &a.device_id && p == &a.id
        ));
    }

    struct PlaybackTiles;
    impl TileSource for PlaybackTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            Some(camdeck_core::caps::Capabilities {
                playback: Some(camdeck_core::caps::PlaybackCaps {
                    sd: true,
                    cloud: false,
                    sd_card: None,
                }),
                ..camdeck_core::caps::Capabilities::default()
            })
        }
    }

    struct PanelHarness {
        ctx: egui::Context,
        state: AppState,
        ui_state: NotificationsUiState,
        popups: modal::PopupManager,
        _home: tempfile::TempDir,
    }

    impl PanelHarness {
        fn new(thumb: ThumbState) -> Self {
            let (mut state, home) = empty_state();
            state.notifications.open = true;
            let alarm = picture_alarm("p0");
            state
                .notifications
                .thumbs
                .insert((alarm.device_id.clone(), alarm.id.clone()), thumb);
            state.notifications.alarms.push(alarm);
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut h = Self {
                ctx,
                state,
                ui_state: NotificationsUiState::default(),
                popups: modal::PopupManager::default(),
                _home: home,
            };
            for _ in 0..6 {
                h.frame(Vec::new());
            }
            h
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<Msg> {
            let mut out = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            theme::run_headless(&self.ctx, input, |ui| {
                out = show_panel(
                    ui.ctx(),
                    &self.state,
                    &PlaybackTiles,
                    &mut self.ui_state,
                    &mut self.popups,
                );
            });
            out
        }

        fn rect_of(&self, id: egui::Id) -> egui::Rect {
            self.ctx
                .read_response(id)
                .unwrap_or_else(|| panic!("widget {id:?} was not shown"))
                .rect
        }

        fn thumb_id() -> egui::Id {
            egui::Id::unique(("alarm_thumb", "p0"))
        }

        fn row_id() -> egui::Id {
            egui::Id::unique(("alarm_row", "p0"))
        }

        fn click(&mut self, pos: egui::Pos2) -> Vec<Msg> {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut msgs = self.frame(vec![egui::Event::PointerMoved(pos)]);
            msgs.extend(self.frame(vec![button(true)]));
            msgs.extend(self.frame(vec![button(false)]));
            msgs.extend(self.frame(Vec::new()));
            msgs
        }
    }

    #[test]
    fn clicking_the_preview_picture_routes_to_the_larger_picture() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        let pos = h.rect_of(PanelHarness::thumb_id()).center();
        let msgs = h.click(pos);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn clicking_elsewhere_on_the_card_still_opens_playback() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        let row = h.rect_of(PanelHarness::row_id());
        let thumb = h.rect_of(PanelHarness::thumb_id());
        let pos = egui::pos2(thumb.right() + 40.0, row.top() + 18.0);
        assert!(row.contains(pos) && !thumb.contains(pos));
        let msgs = h.click(pos);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(_, _, _)]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn the_preview_is_a_keyboard_button_that_opens_the_picture() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        h.ctx
            .memory_mut(|m| m.request_focus(PanelHarness::thumb_id()));
        h.frame(Vec::new());
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut msgs = h.frame(vec![key(true)]);
        msgs.extend(h.frame(vec![key(false)]));
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn lightbox_handles_escape_and_left_right_arrow_keys() {
        let (mut state, _home) = empty_state();
        let a0 = picture_alarm("p0");
        let a1 = picture_alarm("p1");
        let a2 = picture_alarm("p2");
        state.notifications.alarms = vec![a0.clone(), a1.clone(), a2.clone()];
        state.notifications.viewing_picture =
            Some((a1.device_id.clone(), a1.id.clone(), None, Some(1)));

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        let key_evt = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let run = |ctx: &egui::Context,
                   state: &AppState,
                   ui_state: &mut NotificationsUiState,
                   popups: &mut modal::PopupManager,
                   events: Vec<egui::Event>| {
            let mut out = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            theme::run_headless(ctx, input, |ui| {
                out = show_panel(ui.ctx(), state, &PlaybackTiles, ui_state, popups);
            });
            out
        };

        let left = run(
            &ctx,
            &state,
            &mut ui_state,
            &mut popups,
            vec![key_evt(egui::Key::ArrowLeft)],
        );
        assert!(
            matches!(left.as_slice(), [Msg::FetchAlarmPicture(_, id, Some(0))] if id == &a0.id),
            "ArrowLeft should step to previous picture: {left:?}"
        );
        let right = run(
            &ctx,
            &state,
            &mut ui_state,
            &mut popups,
            vec![key_evt(egui::Key::ArrowRight)],
        );
        assert!(
            matches!(right.as_slice(), [Msg::FetchAlarmPicture(_, id, Some(2))] if id == &a2.id),
            "ArrowRight should step to next picture: {right:?}"
        );
        let esc = run(
            &ctx,
            &state,
            &mut ui_state,
            &mut popups,
            vec![key_evt(egui::Key::Escape)],
        );
        assert!(
            matches!(esc.as_slice(), [Msg::CloseAlarmPicture]),
            "Escape should close the lightbox: {esc:?}"
        );
    }

    #[test]
    fn a_failed_preview_shows_a_marker_that_a_pending_one_does_not() {
        let shapes = |thumb: RowThumb| {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect =
                    egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 90.0));
                paint_row_thumb(ui, rect, &thumb);
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        assert!(shapes(RowThumb::Missing) > shapes(RowThumb::Pending));
    }

    #[test]
    fn escape_closes_only_the_lightbox_when_notification_center_is_also_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = camdeck_config::paths::DataDir::resolve(
            Some(dir.path().as_os_str().to_owned()),
            dir.path(),
        );
        let mut state = AppState::new(
            &data,
            &camdeck_config::model::Config::default(),
            camdeck_config::model::Layout::default(),
        );
        let a = AlarmView {
            id: AlarmId::new("a1"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind: EventKind::Person,
            at: UNIX_EPOCH + std::time::Duration::from_secs(600),
            has_picture: true,
            read: false,
            detail: None,
        };
        state.notifications.open = true;
        state.notifications.alarms = vec![a.clone()];
        state.notifications.viewing_picture =
            Some((a.device_id.clone(), a.id.clone(), None, Some(0)));

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        popups.set_embed_fallback(true);

        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 760.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut msgs = Vec::new();
        theme::run_headless(&ctx, input, |ui| {
            msgs = show_panel(
                ui.ctx(),
                &state,
                &SerialTiles(Vec::new()),
                &mut ui_state,
                &mut popups,
            );
        });
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::CloseAlarmPicture)),
            "Escape should close the lightbox: {msgs:?}"
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m, Msg::CloseNotificationCenter)),
            "Escape while lightbox is open must not close Notification Center: {msgs:?}"
        );
    }

    #[test]
    fn per_kind_filter_combo_emits_single_kind_and_filters_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = camdeck_config::paths::DataDir::resolve(
            Some(dir.path().as_os_str().to_owned()),
            dir.path(),
        );
        let mut state = AppState::new(
            &data,
            &camdeck_config::model::Config::default(),
            camdeck_config::model::Layout::default(),
        );
        state.notifications.open = true;
        state.notifications.alarms = vec![
            AlarmView {
                id: AlarmId::new("a1"),
                device_id: DeviceId::new("ezviz:cam"),
                camera_name: "Gate".into(),
                kind: EventKind::Doorbell,
                at: UNIX_EPOCH + std::time::Duration::from_secs(600),
                has_picture: false,
                read: false,
                detail: None,
            },
            AlarmView {
                id: AlarmId::new("a2"),
                device_id: DeviceId::new("ezviz:cam"),
                camera_name: "Gate".into(),
                kind: EventKind::Offline,
                at: UNIX_EPOCH + std::time::Duration::from_secs(500),
                has_picture: false,
                read: false,
                detail: None,
            },
        ];

        // Open the kind ComboBox and verify clicking "Doorbell" emits FilterAlarmsKind(Some(Doorbell)).
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        popups.set_embed_fallback(true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));

        fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    out.push((
                        t.galley.text().to_owned(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    ));
                }
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        collect_texts(s, out);
                    }
                }
                _ => {}
            }
        }

        // Settle layout over 2 frames, then locate the kind ComboBox button by its label.
        let mut kind_btn_center = None;
        let kind_label = i18n::t(Key::NotificationsFilterKind);
        for _ in 0..2 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..egui::RawInput::default()
                },
                |ui| {
                    let _ = show_panel(
                        ui.ctx(),
                        &state,
                        &SerialTiles(Vec::new()),
                        &mut ui_state,
                        &mut popups,
                    );
                },
            );
            out.textures_delta.clear();
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            for (text, r) in texts {
                if text == kind_label {
                    kind_btn_center = Some(r.center());
                }
            }
        }
        let btn_pos = kind_btn_center.expect("per-kind filter ComboBox should render");

        // Click to open the dropdown.
        for pressed in [true, false] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(btn_pos),
                        egui::Event::PointerButton {
                            pos: btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..egui::RawInput::default()
                },
                |ui| {
                    let _ = show_panel(
                        ui.ctx(),
                        &state,
                        &SerialTiles(Vec::new()),
                        &mut ui_state,
                        &mut popups,
                    );
                },
            );
            out.textures_delta.clear();
        }

        // Find the Doorbell item inside the open dropdown popup.
        let doorbell_label = i18n::event_kind_label(&EventKind::Doorbell);
        let mut item_pos = None;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..egui::RawInput::default()
            },
            |ui| {
                let _ = show_panel(
                    ui.ctx(),
                    &state,
                    &SerialTiles(Vec::new()),
                    &mut ui_state,
                    &mut popups,
                );
            },
        );
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        for (text, r) in texts {
            if text == doorbell_label && r.center().y > btn_pos.y {
                item_pos = Some(r.center());
            }
        }
        let item_pos = item_pos.expect("Doorbell option should appear in per-kind dropdown");

        // Click Doorbell option.
        let mut msgs = Vec::new();
        for pressed in [true, false] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(item_pos),
                        egui::Event::PointerButton {
                            pos: item_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..egui::RawInput::default()
                },
                |ui| {
                    msgs.extend(show_panel(
                        ui.ctx(),
                        &state,
                        &SerialTiles(Vec::new()),
                        &mut ui_state,
                        &mut popups,
                    ));
                },
            );
            out.textures_delta.clear();
        }
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::FilterAlarmsKind(Some(EventKind::Doorbell)))),
            "clicking Doorbell in kind combo must emit FilterAlarmsKind(Some(Doorbell)): {msgs:?}"
        );

        // With filter_kind = Some(Doorbell), visible_alarms returns only Doorbell even under System chip.
        state.notifications.filter_kind = Some(EventKind::Doorbell);
        let filtered = visible_alarms(&state, &SerialTiles(Vec::new()), NotifCategory::System);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].kind, EventKind::Doorbell);
    }

    #[test]
    fn save_alarm_picture_allocates_unique_filenames_without_overwriting() {
        let dir = tempfile::tempdir().expect("tempdir");
        let alarm = AlarmView {
            id: AlarmId::new("a1"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind: EventKind::Person,
            at: UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
            has_picture: true,
            read: false,
            detail: None,
        };
        let img1 = Image {
            mime: "image/png",
            bytes: b"first-image".to_vec(),
        };
        let img2 = Image {
            mime: "image/png",
            bytes: b"second-image".to_vec(),
        };

        let p1 = save_alarm_picture(dir.path(), Some(&alarm), &img1).expect("first save");
        let p2 = save_alarm_picture(dir.path(), Some(&alarm), &img2).expect("second save");
        assert_ne!(p1, p2);
        assert_eq!(
            p1.file_name().and_then(|n| n.to_str()),
            Some("alarm-1700000000.png")
        );
        assert_eq!(
            p2.file_name().and_then(|n| n.to_str()),
            Some("alarm-1700000000-1.png")
        );
        assert_eq!(std::fs::read(&p1).expect("read p1"), b"first-image");
        assert_eq!(std::fs::read(&p2).expect("read p2"), b"second-image");
    }
}
