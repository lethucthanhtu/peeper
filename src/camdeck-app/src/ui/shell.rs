//! The Hearth shell (ADR-0033): the 64 px rail, the 260 px camera list and the header of the
//! content area with the 1/4/9/16 layout switch.
//!
//! Every function here creates its widgets in visual order (left to right, top to bottom), so
//! Tab walks the screen the way the eye does.

use std::collections::HashSet;

use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};

use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, DefenceMode};
use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::theme::{self, radius, size, space, text};
use super::tile::{self, TileState};
use super::{GRIDS, TileSource, page_of, page_steps};
use crate::cam_settings::CamSettingsMsg;
use crate::i18n::{self, Key};
use crate::state::{AppState, Dialog, Msg};

/// Height of the content header (title, summary, layout switch).
pub const HEADER_H: f32 = 40.0;
/// Height of one camera row in the list: name on top, status word below.
pub const ROW_H: f32 = 46.0;

/// Typed transient state of the camera list.
#[derive(Default)]
pub struct ListState {
    pub query: String,
}

// ---------------------------------------------------------------------------------------------
// Rail
// ---------------------------------------------------------------------------------------------

/// The camera the schedule button works on: the one in playback, else the selected one, else the
/// first. There is no global schedule screen yet (ADR-0033), so the button opens the preset
/// schedule of a camera.
pub fn schedule_target(state: &AppState, selected: Option<&DeviceId>) -> Option<DeviceId> {
    state
        .playback
        .as_ref()
        .map(|pb| &pb.device)
        .or(selected)
        .filter(|id| state.camera(id).is_some())
        .or_else(|| state.cameras.first().map(|c| &c.id))
        .cloned()
}

/// What the grid button does: leave playback, or leave a fullscreen tile. On the grid already it
/// does nothing.
pub fn grid_button_msg(state: &AppState) -> Option<Msg> {
    if state.playback.is_some() {
        Some(Msg::ClosePlayback)
    } else {
        state.fullscreen.map(Msg::ToggleFullscreen)
    }
}

/// The six buttons of the rail: grid, notifications, schedule, add camera on top; settings and
/// about at the bottom.
pub fn rail(ui: &mut egui::Ui, state: &AppState, selected: Option<&DeviceId>) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let open = state.dialogs.open.as_ref();
    let schedule = schedule_target(state, selected);
    ui.spacing_mut().item_spacing.y = space::SM;
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        let grid = rail_button(
            ui,
            Icon::Grid(9),
            i18n::rail_grid(),
            state.playback.is_none(),
            0,
            true,
        );
        if grid.clicked() {
            msgs.extend(grid_button_msg(state));
        }
        let bell = rail_button(
            ui,
            Icon::Bell,
            i18n::t(Key::NotificationsBellTooltip),
            state.notifications.open,
            state.notifications.unread,
            true,
        );
        if bell.clicked() {
            msgs.push(Msg::ToggleNotificationCenter);
        }
        let cal = rail_button(
            ui,
            Icon::Calendar,
            i18n::rail_schedule(),
            matches!(open, Some(Dialog::PresetSchedule(_))),
            0,
            schedule.is_some(),
        );
        if cal.clicked()
            && let Some(id) = schedule
        {
            msgs.push(Msg::OpenPresetSchedule(id));
        }
        let add = rail_button(
            ui,
            Icon::Plus,
            i18n::add_camera(),
            matches!(open, Some(Dialog::AddCamera)),
            0,
            true,
        );
        if add.clicked() {
            msgs.push(Msg::OpenAddCamera);
        }

        // Push settings and about to the bottom, in creation (= visual) order.
        let rest = ui.available_height() - 2.0 * size::RAIL_BUTTON - 2.0 * space::SM;
        ui.add_space(rest.max(0.0));
        let gear = rail_button(
            ui,
            Icon::Gear,
            i18n::settings(),
            matches!(open, Some(Dialog::Settings)),
            0,
            true,
        );
        if gear.clicked() {
            msgs.push(Msg::OpenSettings);
        }
        let about = rail_button(
            ui,
            Icon::Info,
            i18n::t(Key::AboutTitle),
            matches!(open, Some(Dialog::About)),
            0,
            true,
        );
        if about.clicked() {
            msgs.push(Msg::OpenAbout);
        }
    });
    msgs
}

/// One rail button: icon on a rounded square; the active one is tinted and carries a mark, so it
/// never relies on colour alone. `badge` > 0 draws an unread count.
fn rail_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    active: bool,
    badge: usize,
    enabled: bool,
) -> egui::Response {
    let side = size::RAIL_BUTTON;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    let label = if badge > 0 {
        format!("{tip} ({badge})")
    } else {
        tip.to_owned()
    };
    let resp = resp.on_hover_text(&label);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, &label));
    if ui.is_rect_visible(rect) {
        let p = theme::palette();
        let r = egui::CornerRadius::same(radius::CONTROL);
        let painter = ui.painter();
        let bg = if active {
            p.accent_soft
        } else if enabled && resp.hovered() {
            p.bg_hover
        } else {
            p.transparent
        };
        painter.rect_filled(rect, r, bg);
        if active {
            painter.rect_filled(
                egui::Rect::from_min_size(
                    rect.left_center() - egui::vec2(0.0, 11.0),
                    egui::vec2(3.0, 22.0),
                ),
                1,
                p.accent,
            );
        }
        let fg = if !enabled {
            p.text_faint
        } else if active {
            p.accent
        } else if resp.hovered() {
            p.text
        } else {
            p.text_muted
        };
        icons::paint(painter, rect.shrink(side * 0.28), icon, fg);
        if badge > 0 {
            let c = rect.right_top() + egui::vec2(-8.0, 8.0);
            painter.circle_filled(c, 8.0, p.danger_fill);
            let n = if badge > 99 {
                "99+".to_owned()
            } else {
                badge.to_string()
            };
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                n,
                egui::FontId::proportional(10.0),
                p.on_danger,
            );
        }
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
}

// ---------------------------------------------------------------------------------------------
// Camera list
// ---------------------------------------------------------------------------------------------

/// Whether `name` matches the list search (case-insensitive, any part of the name).
pub fn matches_query(name: &str, query: &str) -> bool {
    let q = query.trim();
    q.is_empty() || name.to_lowercase().contains(&q.to_lowercase())
}

/// The camera whose defence mode the list footer toggles, with its current mode.
fn defence_target(state: &AppState, tiles: &dyn TileSource) -> Option<(DeviceId, DefenceMode)> {
    let id = state
        .cameras
        .iter()
        .find(|c| {
            tiles
                .capabilities(&c.id)
                .is_some_and(|caps| caps.controls.defence_mode)
        })?
        .id
        .clone();
    let mode = state
        .cam_settings
        .defence_mode(&id)
        .unwrap_or(DefenceMode::Off);
    Some((id, mode))
}

/// off -> home -> away -> sleep -> off.
pub fn next_defence_mode(mode: DefenceMode) -> DefenceMode {
    let modes = DefenceMode::ALL;
    let at = modes.iter().position(|&m| m == mode).unwrap_or(0);
    modes[(at + 1) % modes.len()]
}

/// The camera list: header, search, one row per camera, then the quiet actions.
pub fn list(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    hidden: &HashSet<DeviceId>,
    selected: &mut Option<DeviceId>,
    ls: &mut ListState,
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let cams: Vec<_> = state
        .cameras
        .iter()
        .filter(|c| !hidden.contains(&c.id))
        .collect();
    let live = cams
        .iter()
        .filter(|c| TileState::of(state.tiles.get(&c.id), false) == TileState::Live)
        .count();

    ui.label(
        RichText::new(i18n::cameras())
            .font(theme::font(text::TITLE))
            .color(p.text)
            .strong(),
    );
    ui.label(
        RichText::new(i18n::list_watching(live, cams.len()))
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    ui.add_space(space::SM);

    let search = ui.add(
        egui::TextEdit::singleline(&mut ls.query)
            .hint_text(i18n::list_search_hint())
            .font(theme::font(text::BODY))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin {
                left: 30,
                right: 8,
                top: 6,
                bottom: 6,
            }),
    );
    if ui.is_rect_visible(search.rect) {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                search.rect.left_center() + egui::vec2(16.0, 0.0),
                egui::vec2(14.0, 14.0),
            ),
            Icon::Search,
            p.text_faint,
        );
    }
    ui.add_space(space::SM);

    let defence = defence_target(state, tiles);
    let rows = 2 + usize::from(defence.is_some());
    let footer = rows as f32 * (size::ICON_BUTTON + space::XS) + space::SM;
    egui::ScrollArea::vertical()
        .max_height((ui.available_height() - footer).max(0.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            let mut shown = 0;
            for cam in &cams {
                let name = state.display_name(&cam.id);
                if !matches_query(&name, &ls.query) {
                    continue;
                }
                shown += 1;
                let page = page_of(&state.layout, &cam.id);
                let is_selected = match &state.playback {
                    Some(pb) => pb.device == cam.id,
                    None => selected.as_ref() == Some(&cam.id),
                };
                let tile_state = TileState::of(state.tiles.get(&cam.id), false);
                let row = camera_row(
                    ui,
                    &name,
                    tile::Source::of(&cam.provider),
                    tile_state,
                    is_selected,
                    page.is_some(),
                );
                if row.clicked() {
                    *selected = Some(cam.id.clone());
                    if let Some(pb) = &state.playback {
                        if pb.device != cam.id {
                            msgs.push(Msg::OpenPlayback {
                                device: cam.id.clone(),
                                day: pb.day,
                                day_start_unix: pb.day_start_unix,
                            });
                        }
                    } else if let Some(p) = page {
                        msgs.extend(page_steps(state.page, p));
                    }
                }
            }
            if shown == 0 && !cams.is_empty() {
                ui.add_space(space::SM);
                ui.label(
                    RichText::new(i18n::list_no_match())
                        .font(theme::font(text::BODY_SM))
                        .color(p.text_muted),
                );
            }
        });

    ui.spacing_mut().item_spacing.y = space::XS;
    ui.add_space(space::SM);
    if side_action(ui, Icon::Import, i18n::import_cameras()).clicked() {
        msgs.push(Msg::OpenImport);
    }
    if side_action(ui, Icon::Link, i18n::accounts_and_bridges()).clicked() {
        msgs.push(Msg::OpenBridges);
    }
    if let Some((id, mode)) = defence
        && side_action(ui, Icon::Shield, i18n::defence_mode_label(mode)).clicked()
    {
        msgs.push(Msg::CamSettings(CamSettingsMsg::Set(
            id,
            CameraSettingKey::DefenceMode,
            CameraSettingValue::DefenceMode(next_defence_mode(mode)),
        )));
    }
    msgs
}

/// One camera in the list: status dot and name on top, the status icon and word below, the
/// LAN/Cloud badge at the right. The selected row is tinted `accent_soft` and carries a bar.
fn camera_row(
    ui: &mut egui::Ui,
    name: &str,
    source: tile::Source,
    state: TileState,
    selected: bool,
    in_grid: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::click());
    let status = state.label();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::ListItem,
            true,
            selected,
            format!("{name}, {status}"),
        )
    });
    let resp = if in_grid {
        resp
    } else {
        resp.on_hover_text(i18n::not_in_grid())
    };
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::CONTROL);
    if selected {
        p.rect_filled(rect, r, pal.accent_soft);
        p.rect_filled(
            egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 12.0), egui::vec2(3.0, 22.0)),
            1,
            pal.accent,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, r, pal.bg_hover);
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
    let tone = state.tone().color_for(pal);
    let top_y = rect.top() + 16.0;
    p.circle_filled(egui::pos2(rect.left() + 16.0, top_y), 4.0, tone);

    let badge_text = p.layout_no_wrap(source.label().to_owned(), theme::font(10.5), pal.text_muted);
    let badge = egui::Rect::from_center_size(
        egui::pos2(
            rect.right() - 8.0 - (badge_text.size().x + 10.0) / 2.0,
            top_y,
        ),
        badge_text.size() + egui::vec2(10.0, 4.0),
    );
    p.rect_stroke(
        badge,
        radius::SM,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );
    p.galley(
        badge.center() - badge_text.size() / 2.0,
        badge_text,
        pal.text_muted,
    );

    let name_left = rect.left() + 30.0;
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(
            theme::font(text::BODY),
            if in_grid { pal.text } else { pal.text_muted },
        ),
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((badge.left() - 8.0 - name_left).max(0.0));
    let galley = p.layout_job(job);
    p.galley(
        egui::pos2(name_left, top_y - galley.size().y / 2.0),
        galley,
        pal.text,
    );

    let low_y = rect.top() + 34.0;
    icons::paint(
        p,
        egui::Rect::from_center_size(egui::pos2(name_left + 5.5, low_y), egui::vec2(11.0, 11.0)),
        state.icon(),
        tone,
    );
    p.text(
        egui::pos2(name_left + 16.0, low_y),
        egui::Align2::LEFT_CENTER,
        status,
        theme::font(text::CAPTION),
        pal.text_muted,
    );
    resp
}

/// A full-width quiet action at the bottom of the list.
fn side_action(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::ICON_BUTTON), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(2.0, pal.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::vec2(15.0, 15.0),
        );
        icons::paint(p, icon_rect, icon, fg);
        p.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::font(text::BODY),
            fg,
        );
    }
    resp
}

// ---------------------------------------------------------------------------------------------
// Content header
// ---------------------------------------------------------------------------------------------

/// The side of the square grid of a layout with `cells` cells: 1, 2, 3 or 4.
pub fn grid_side(cells: u8) -> u8 {
    (1..=4).find(|n| n * n >= cells).unwrap_or(4)
}

/// Inner padding of the layout switch's track and the gap between its buttons.
const SWITCH_PAD: f32 = 2.0;
const SWITCH_GAP: f32 = 2.0;

/// The width of the layout switch: four icon buttons on a track.
pub const SWITCH_W: f32 = 4.0 * size::ICON_BUTTON + 3.0 * SWITCH_GAP + 2.0 * SWITCH_PAD;

/// The header above the grid: title, the grid summary, the page buttons and the 1/4/9/16 switch
/// at the right edge.
pub fn content_header(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let pages = state.layout.pages.len().max(1);
    let page_label = (pages > 1).then(|| i18n::page_of(state.page + 1, pages));
    let page_label_w = page_label.as_ref().map_or(0.0, |s| {
        ui.painter()
            .layout_no_wrap(s.clone(), theme::font(text::CAPTION), p.text_muted)
            .size()
            .x
    });
    let gap = space::XS;
    let nav_w = if page_label.is_some() {
        2.0 * size::ICON_BUTTON + page_label_w + 2.0 * gap + space::SM
    } else {
        0.0
    };
    let cells = GRIDS
        .iter()
        .find(|(g, _)| *g == state.layout.grid)
        .map_or(9, |(_, c)| *c);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), HEADER_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.label(
                RichText::new(i18n::content_title())
                    .font(theme::font(text::HEADING))
                    .color(p.text)
                    .strong(),
            );
            ui.add_space(space::SM);
            ui.label(
                RichText::new(i18n::content_grid_summary(grid_side(cells)))
                    .font(theme::font(text::BODY_SM))
                    .color(p.text_muted),
            );
            let right = nav_w + SWITCH_W;
            ui.add_space((ui.available_width() - right - gap).max(0.0));

            if let Some(label) = page_label {
                if icons::button(
                    ui,
                    Icon::ChevronLeft,
                    i18n::prev_page(),
                    state.page > 0,
                    false,
                )
                .clicked()
                {
                    msgs.push(Msg::PrevPage);
                }
                ui.label(
                    RichText::new(label)
                        .font(theme::font(text::CAPTION))
                        .color(p.text_muted),
                );
                if icons::button(
                    ui,
                    Icon::ChevronRight,
                    i18n::next_page(),
                    state.page + 1 < pages,
                    false,
                )
                .clicked()
                {
                    msgs.push(Msg::NextPage);
                }
                ui.add_space(space::SM);
            }
            msgs.extend(layout_switch(ui, state));
        },
    );
    msgs
}

/// The 1/4/9/16 switch: four icon buttons on a sunken track.
pub fn layout_switch(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let track_h = size::ICON_BUTTON + 2.0 * SWITCH_PAD;
    let (track, _) = ui.allocate_exact_size(egui::vec2(SWITCH_W, track_h), Sense::hover());
    ui.painter().rect(
        track,
        egui::CornerRadius::same(radius::CONTROL),
        p.bg_input,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(track.shrink(SWITCH_PAD))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = SWITCH_GAP;
            for (grid, cells) in GRIDS {
                let on = state.layout.grid == grid;
                let tip = i18n::grid_layout(cells);
                if icons::button(ui, Icon::Grid(cells), &tip, true, on).clicked() && !on {
                    msgs.push(Msg::SetGrid(grid));
                }
            }
        },
    );
    msgs
}
