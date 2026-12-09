//! The Hearth shell (ADR-0033): the 64 px rail, the 260 px camera list and the header of the
//! content area with the 1/4/9/16 layout switch.
//!
//! Every function here creates its widgets in visual order (left to right, top to bottom), so
//! Tab walks the screen the way the eye does.

use std::collections::HashSet;

use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};

use camdeck_config::model::{Grid, ListMode};
use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, DefenceMode};
use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::side_bridges::{SideBridge, SideKey};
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
    /// Set by Ctrl+K: the search box takes the focus on the next frame.
    pub focus_search: bool,
    /// Set when the 2D area map closes while the sidebar list is visible: returns focus to the
    /// sidebar "Area map" button.
    pub focus_area_map: bool,
    /// The sections folded shut, keyed by `area.id` when areas exist (ADR-0060) or by lower-case
    /// group name when falling back to legacy camera groups. Kept for the session only.
    pub collapsed: HashSet<String>,
    /// The provider the rail filters the list to (ADR-0058). Kept for the session only.
    pub filter: Option<SideKey>,
    /// Card mode's preview pictures, refreshed at most every few seconds (ADR-0058).
    pub previews: super::side_cards::PreviewCache,
}

/// Drops the list's provider filter when its provider is gone (disabled, or its last camera
/// removed), so the list never stays filtered to nothing the rail can show.
pub fn prune_filter(filter: &mut Option<SideKey>, bridges: &[SideBridge]) {
    if filter
        .as_ref()
        .is_some_and(|f| !bridges.iter().any(|b| &b.key == f))
    {
        *filter = None;
    }
}

/// Height of a group header in the camera list.
pub const GROUP_H: f32 = 28.0;

/// One line of the camera list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListEntry {
    /// A section header: its collapse key (`area.id` for areas, lower-case name for legacy
    /// groups), its name as spelt, the cameras it shows and whether it is open.
    Group {
        key: String,
        name: String,
        count: usize,
        open: bool,
    },
    /// A camera row.
    Camera(DeviceId),
}

/// The lines of the camera list (ADR-0041, ADR-0060).
///
/// When at least one area is defined (`!state.areas().is_empty()`), cameras are grouped by area
/// using `state.area_groups()` and `state.unassigned_cameras()`: unassigned visible cameras come
/// first under no header, then each area in saved order with its visible cameras in saved order,
/// collapsed state keyed by `area.id`.
///
/// When no areas exist, legacy camera groups (`state.group` / `state.group_names`) remain active
/// unchanged. While `query` is set, every matching section opens automatically, shows its match
/// count and omits sections with no matches. `cams` is the list order of visible cameras (already
/// filtered by hidden twins and any active provider filter).
pub fn list_entries(
    state: &AppState,
    cams: &[DeviceId],
    query: &str,
    collapsed: &HashSet<String>,
) -> Vec<ListEntry> {
    let searching = !query.trim().is_empty();
    let hit = |id: &DeviceId| matches_query(&state.display_name(id), query);

    if !state.areas().is_empty() {
        let visible: HashSet<&DeviceId> = cams.iter().collect();
        let visible_for = |canon: &DeviceId| -> Option<DeviceId> {
            if visible.contains(canon) {
                return Some(canon.clone());
            }
            let (_, members) = state.area_group(canon);
            members.into_iter().find(|m| visible.contains(m))
        };

        let mut placed: HashSet<DeviceId> = HashSet::new();
        let mut area_sections: Vec<(String, String, Vec<DeviceId>)> = Vec::new();
        for area in state.area_groups() {
            let mut members = Vec::new();
            for canon in &area.cameras {
                if let Some(vis) = visible_for(canon)
                    && placed.insert(vis.clone())
                    && hit(&vis)
                {
                    members.push(vis);
                }
            }
            if !members.is_empty() {
                area_sections.push((area.id, area.name, members));
            }
        }

        let unassigned_canon: HashSet<DeviceId> = state.unassigned_cameras().into_iter().collect();
        let mut out: Vec<ListEntry> = cams
            .iter()
            .filter(|id| {
                !placed.contains(*id)
                    && (unassigned_canon.contains(*id) || state.area_of(id).is_none())
            })
            .filter(|id| hit(id))
            .map(|id| ListEntry::Camera(id.clone()))
            .collect();

        for (key, name, members) in area_sections {
            let open = searching || !collapsed.contains(&key);
            out.push(ListEntry::Group {
                key,
                name,
                count: members.len(),
                open,
            });
            if open {
                out.extend(members.into_iter().map(ListEntry::Camera));
            }
        }
        return out;
    }

    let mut out: Vec<ListEntry> = cams
        .iter()
        .filter(|id| state.group(id).is_none())
        .filter(|id| hit(id))
        .map(|id| ListEntry::Camera(id.clone()))
        .collect();
    for name in state.group_names() {
        let members: Vec<&DeviceId> = cams
            .iter()
            .filter(|id| state.group(id) == Some(name.as_str()))
            .filter(|id| hit(id))
            .collect();
        if members.is_empty() {
            continue;
        }
        let key = name.to_lowercase();
        let open = searching || !collapsed.contains(&key);
        out.push(ListEntry::Group {
            key,
            name,
            count: members.len(),
            open,
        });
        if open {
            out.extend(members.into_iter().map(|id| ListEntry::Camera(id.clone())));
        }
    }
    out
}

/// Global shortcuts of the main window (ADR-0041). `crate::actions::dispatch::frame` reads the
/// keymap once for every action, Eco (Ctrl+E by default) and the camera list search (Ctrl+K by
/// default) included, so they match modifiers exactly and ignore key repeats like the rest. It
/// stays quiet while a dialog is open, so nothing acts behind it, and while a text field has the
/// keyboard, so typing stays typing. This adds what only the shell can do: a fired Search opens
/// the list and asks for the search focus.
pub fn shortcuts(
    ctx: &egui::Context,
    state: &AppState,
    sidebar_open: &mut bool,
    ls: &mut ListState,
    keys: &mut crate::actions::dispatch::KeyState,
    selected: &mut Option<camdeck_core::ids::DeviceId>,
) -> Vec<Msg> {
    let msgs = crate::actions::dispatch::frame(ctx, state, keys, selected);
    if keys.search {
        *sidebar_open = true;
        ls.focus_search = true;
    }
    msgs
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

/// What the grid button does: leave playback, leave the 2D area map, or leave a fullscreen tile.
/// On the grid already it does nothing.
pub fn grid_button_msg(state: &AppState) -> Option<Msg> {
    if state.playback.is_some() {
        Some(Msg::ClosePlayback)
    } else if state.map_open {
        Some(Msg::CloseMap)
    } else {
        state.fullscreen.map(Msg::ToggleFullscreen)
    }
}

/// The buttons of the rail: the list toggle, grid and add camera on top; settings and about at
/// the bottom. Notifications and the preset schedule live in the title bar (ADR-0033).
pub fn rail(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    bridges: &[SideBridge],
    sidebar_open: &mut bool,
    filter: &mut Option<SideKey>,
    focus_sidebar_toggle: &mut bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let open = state.dialogs.open.as_ref();
    ui.spacing_mut().item_spacing.y = space::SM;
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        // The list toggle takes the top slot (the old app mark did nothing).
        let toggle = rail_button(
            ui,
            Icon::Sidebar,
            i18n::toggle_sidebar(),
            *sidebar_open,
            0,
            true,
        );
        if std::mem::take(focus_sidebar_toggle) {
            toggle.request_focus();
        }
        if toggle.clicked() {
            *sidebar_open = !*sidebar_open;
        }
        ui.add_space(space::XS);
        let grid = rail_button(
            ui,
            Icon::Grid(9),
            i18n::rail_grid(),
            state.playback.is_none() && !state.map_open,
            0,
            true,
        );
        if grid.clicked() {
            msgs.extend(grid_button_msg(state));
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
        #[cfg(feature = "story-preview")]
        super::story_card::rail_toggle(ui, |ui, on| {
            rail_button(ui, Icon::Tracking, i18n::t(Key::StoryTitle), on, 0, true)
        });

        // The providers, as Beeper's account list (ADR-0058): "All cameras", then one button per
        // provider whatever the sidebar does. Providers that do not fit above settings and about
        // fold into a "+N" button whose popup lists them, so settings and about never leave the
        // window.
        if !bridges.is_empty() {
            rail_divider(ui);
            let all = rail_button(
                ui,
                Icon::Stack,
                i18n::t(Key::SideAllCameras),
                filter.is_none(),
                0,
                true,
            );
            if all.clicked() {
                *filter = None;
            }
        }
        let slot = size::RAIL_BUTTON + space::SM;
        let room = ui.available_height() - 2.0 * slot;
        let slots = (room.max(0.0) / slot).floor() as usize;
        let (shown, hidden) = super::side_bridges::rail_fit(bridges.len(), slots);
        msgs.extend(super::side_bridges::rail_buttons(
            ui,
            state,
            tiles,
            &bridges[..shown],
            filter,
            sidebar_open,
        ));
        if hidden > 0 {
            super::side_bridges::more_button(ui, &bridges[shown..], filter, sidebar_open);
        }
        let left = ui.available_height() - 2.0 * slot + space::SM;
        ui.add_space(left.max(0.0));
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
        // A found or downloaded update badges the about button, which then opens it.
        let pending = update_pending(state);
        let about = rail_button(
            ui,
            Icon::Info,
            if pending {
                i18n::t(Key::UpdateView)
            } else {
                i18n::t(Key::AboutTitle)
            },
            matches!(open, Some(Dialog::About | Dialog::Update)),
            usize::from(pending),
            true,
        );
        if about.clicked() {
            msgs.push(about_button_msg(state));
        }
    });
    msgs
}

/// A short line between the rail's app buttons and its providers.
fn rail_divider(ui: &mut egui::Ui) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(size::RAIL_BUTTON * 0.6, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::palette().border);
}

/// Whether an update waits for the user: found, downloading in the background or ready.
pub fn update_pending(state: &AppState) -> bool {
    matches!(
        state.update,
        crate::state::UpdateStatus::Available(_)
            | crate::state::UpdateStatus::Ready(..)
            | crate::state::UpdateStatus::Downloading { install: false, .. }
    )
}

/// The about button opens the update dialog while an update waits, About otherwise.
pub fn about_button_msg(state: &AppState) -> Msg {
    if update_pending(state) {
        Msg::OpenUpdate
    } else {
        Msg::OpenAbout
    }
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
            paint_badge(
                painter,
                rect.right_top() + egui::vec2(-8.0, 8.0),
                8.0,
                badge,
            );
        }
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
}

/// The text of an unread badge: the count, capped at "99+".
pub fn badge_text(n: usize) -> String {
    if n > 99 {
        "99+".to_owned()
    } else {
        n.to_string()
    }
}

/// An unread count on a red disc of `radius` centred on `c`. The count is in the caption size
/// (the smallest step of the type scale), so the disc grows to hold it: taller than `radius`
/// when the line needs it, and a pill when the count is wider than the disc ("99+").
pub fn paint_badge(painter: &egui::Painter, c: egui::Pos2, radius: f32, n: usize) {
    let p = theme::palette();
    let galley = painter.layout_no_wrap(badge_text(n), theme::font(text::CAPTION), p.on_danger);
    let half_h = radius.max(galley.size().y / 2.0);
    let half_w = half_h.max(galley.size().x / 2.0 + space::XS);
    painter.rect_filled(
        egui::Rect::from_center_size(c, egui::vec2(2.0 * half_w, 2.0 * half_h)),
        half_h,
        p.danger_fill,
    );
    painter.galley(c - galley.size() / 2.0, galley, p.on_danger);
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

/// The camera list: header with the list/card switch, search, one row or card per camera (only
/// the rail's provider when it filters), then the quiet actions.
#[allow(clippy::too_many_arguments)]
pub fn list(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    hidden: &HashSet<DeviceId>,
    selected: &mut Option<DeviceId>,
    ls: &mut ListState,
    bridges: &[SideBridge],
    live_frame: &dyn Fn(&DeviceId) -> super::side_cards::LiveFrame,
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let cams: Vec<_> = state
        .cameras
        .iter()
        .filter(|c| !hidden.contains(&c.id))
        .filter(|c| ls.filter.as_ref().is_none_or(|k| k.matches(&c.provider)))
        .collect();
    let live = cams
        .iter()
        .filter(|c| row_state(state, tiles, &c.id) == TileState::Live)
        .count();
    let mode = state.settings.list_mode;
    if mode == ListMode::List && !ls.previews.is_empty() {
        ls.previews.clear();
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(i18n::t(Key::ListTitle))
                .font(theme::font_semibold(text::HEADING))
                .color(p.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Pinned right, but laid out left to right inside, so Tab meets List before Cards.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                for (m, icon, key) in [
                    (ListMode::List, Icon::ListRows, Key::ListViewList),
                    (ListMode::Cards, Icon::Cards, Key::ListViewCards),
                ] {
                    if view_toggle(ui, icon, i18n::t(key), mode == m).clicked() && mode != m {
                        msgs.push(Msg::SetListMode(m));
                    }
                }
            });
        });
    });
    let filtered = ls
        .filter
        .as_ref()
        .and_then(|k| bridges.iter().find(|b| &b.key == k));
    if let Some(b) = filtered {
        let name = b.name.clone();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::side_filter_showing(&name))
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
            if ui
                .link(
                    RichText::new(i18n::t(Key::SideFilterClear))
                        .font(theme::font(text::CAPTION))
                        .color(p.accent),
                )
                .clicked()
            {
                ls.filter = None;
            }
        });
    } else {
        ui.label(
            RichText::new(i18n::list_watching(live, cams.len()))
                .font(theme::font(text::CAPTION))
                .color(p.text_muted),
        );
    }
    ui.add_space(space::SM);

    let search = ui.add(
        egui::TextEdit::singleline(&mut ls.query)
            .hint_text(i18n::list_search_hint())
            .font(theme::font(text::BODY))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin {
                left: 30,
                right: 10,
                top: 6,
                bottom: 6,
            }),
    );
    if ls.focus_search {
        ls.focus_search = false;
        search.request_focus();
    }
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
    // Accounts & bridges, then the defence toggle when a camera offers it (Import lives inside
    // Add camera, so it takes no row here).
    let rows = 1 + usize::from(defence.is_some());
    // Every item below keeps XS apart, so the footer is: the gap after the list, SM, the side
    // actions (each with its gap), the line, MD, then the Add camera button.
    ui.spacing_mut().item_spacing.y = space::XS;
    let footer = space::XS
        + space::SM
        + rows as f32 * (size::ICON_BUTTON + space::XS)
        + 1.0
        + space::MD
        + size::DIALOG_BUTTON_H;
    let now = std::time::Instant::now();
    egui::ScrollArea::vertical()
        .max_height((ui.available_height() - footer).max(0.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            let map_btn = area_map_row(ui, state.map_open);
            if std::mem::take(&mut ls.focus_area_map) {
                map_btn.request_focus();
            }
            if map_btn.clicked() {
                msgs.push(Msg::ToggleMap);
            }
            let ids: Vec<DeviceId> = cams.iter().map(|c| c.id.clone()).collect();
            let mut shown = 0;
            for entry in list_entries(state, &ids, &ls.query, &ls.collapsed) {
                let id = match entry {
                    ListEntry::Group {
                        key,
                        name,
                        count,
                        open,
                    } => {
                        if group_header(ui, &name, count, open).clicked()
                            && !ls.collapsed.remove(&key)
                        {
                            ls.collapsed.insert(key);
                        }
                        continue;
                    }
                    ListEntry::Camera(id) => id,
                };
                let Some(cam) = state.camera(&id) else {
                    continue;
                };
                let name = state.display_name(&cam.id);
                shown += 1;
                let page = page_of(&state.layout, &cam.id);
                let is_selected = match &state.playback {
                    Some(pb) => pb.device == cam.id,
                    None => selected.as_ref() == Some(&cam.id),
                };
                let tile_state = row_state(state, tiles, &cam.id);
                let row = match mode {
                    ListMode::List => camera_row(
                        ui,
                        &name,
                        tile::Source::of(&cam.provider),
                        tile_state,
                        is_selected,
                        page.is_some(),
                    ),
                    ListMode::Cards => {
                        let source = bridges
                            .iter()
                            .find(|b| b.key.matches(&cam.provider))
                            .map(|b| b.name.clone())
                            .unwrap_or_else(|| tile::Source::of(&cam.provider).label().to_owned());
                        let previews = &mut ls.previews;
                        super::side_cards::card(
                            ui,
                            &name,
                            tile_state,
                            is_selected,
                            |ui, r, resp| {
                                // A tile that decodes gives its newest frame; else a still picture.
                                let preview = live_frame(&cam.id)
                                    .or_else(|| previews.get(ui.ctx(), state, &cam.id, now));
                                super::side_cards::paint_card(
                                    ui,
                                    r,
                                    resp,
                                    &super::side_cards::Card {
                                        name: &name,
                                        source: &source,
                                        state: tile_state,
                                        selected: is_selected,
                                        in_grid: page.is_some(),
                                        preview,
                                    },
                                );
                            },
                        )
                    }
                };
                // Right click, or Shift+F10 on a focused row/card: when areas exist offer "Move to
                // area" directly; otherwise keep legacy "Set group…" (ADR-0060).
                let ctx = ui.ctx();
                let menu_id = egui::Popup::default_response_id(&row);
                let keyboard_menu = row.has_focus()
                    && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F10));
                if !state.areas().is_empty() {
                    if keyboard_menu {
                        egui::Popup::open_id(ctx, menu_id);
                    }
                    let mut popup = egui::Popup::context_menu(&row);
                    if egui::Popup::position_of_id(ctx, menu_id).is_none() {
                        popup = popup.anchor(row.rect);
                    }
                    let current_area = state.area_of(&cam.id).map(|a| a.id.as_str());
                    super::menu::list(popup, ctx, ("camdeck.list.row", &cam.id), |ui| {
                        super::menu::inset(ui, |ui| {
                            super::menu::heading(ui, i18n::t(Key::ListMoveToArea));
                        });
                        for area in state.areas() {
                            let in_this = current_area == Some(area.id.as_str());
                            if super::menu::choice_action(ui, Icon::Areas, &area.name, in_this)
                                .clicked()
                                && !in_this
                            {
                                msgs.push(Msg::AssignCameraToArea {
                                    camera: cam.id.clone(),
                                    area_id: Some(area.id.clone()),
                                });
                            }
                        }
                        if current_area.is_some() {
                            super::menu::separator(ui);
                            if super::menu::action(
                                ui,
                                Icon::Close,
                                i18n::t(Key::ListRemoveFromArea),
                            )
                            .clicked()
                            {
                                msgs.push(Msg::AssignCameraToArea {
                                    camera: cam.id.clone(),
                                    area_id: None,
                                });
                            }
                        }
                    });
                } else {
                    if keyboard_menu {
                        msgs.push(Msg::OpenCameraGroup(cam.id.clone()));
                    }
                    super::menu::list(
                        egui::Popup::context_menu(&row),
                        ctx,
                        ("camdeck.list.row", &cam.id),
                        |ui| {
                            if super::menu::action(ui, Icon::Edit, i18n::t(Key::ListSetGroup))
                                .clicked()
                            {
                                msgs.push(Msg::OpenCameraGroup(cam.id.clone()));
                            }
                        },
                    );
                }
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
    if mode == ListMode::Cards {
        // The previews refresh on their own clock even when nothing else moves.
        ui.ctx().request_repaint_after(super::side_cards::REFRESH);
    }

    ui.add_space(space::SM);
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
    // The mockup's `.sf` footer: a line, then the full-width cream Add camera button.
    let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(line, 0.0, p.border);
    ui.add_space(space::MD - space::XS);
    if add_button(ui).clicked() {
        msgs.push(Msg::OpenAddCamera);
    }
    msgs
}

/// Compact button at the top of the sidebar list that opens/toggles the 2D sketch map
/// (ADR-0060 addendum). Always visible so users can reach the map even before creating areas.
fn area_map_row(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let label = i18n::t(Key::SidebarAreaMap);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), GROUP_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if active {
            p.rect_filled(rect, r, pal.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + space::MD + 6.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        let fg = if active {
            pal.accent
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        icons::paint(p, icon_rect, Icon::Areas, fg);
        p.text(
            egui::pos2(icon_rect.right() + space::SM, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::font_semibold(text::BODY_SM),
            if active { pal.accent } else { pal.text },
        );
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    resp
}

/// One of the two list/card switches in the list header: a 26 px icon button announced as a
/// selected or unselected button, so a screen reader hears which view is on.
fn view_toggle(ui: &mut egui::Ui, icon: Icon, label: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let resp = resp.on_hover_text(label);
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::CONTROL);
        if active {
            p.rect_filled(rect, r, pal.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        icons::paint(
            p,
            egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)),
            icon,
            if active { pal.accent } else { pal.text_muted },
        );
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
}

/// The full-width cream (secondary) "+ Add camera" button at the foot of the list, as the mockup's
/// `.btn.sec` (ADR-0041).
fn add_button(ui: &mut egui::Ui) -> egui::Response {
    let w = ui.available_width();
    theme::icon_label_button(
        ui,
        Icon::Plus,
        i18n::add_camera(),
        Some(w),
        theme::IconButtonTone::Cream,
    )
}

/// The state a list row shows: the same one the camera's tile shows (see [`tile::view_now`]).
/// An alarm is left to the tile's outline; the row keeps the connection state.
pub(crate) fn row_state(state: &AppState, tiles: &dyn TileSource, id: &DeviceId) -> TileState {
    TileState::of(tile::view_now(state, tiles, id).as_ref(), false)
}

/// A group header in the camera list: a chevron, the group name as typed and its count. It is
/// one Tab stop; a click, Enter or Space folds or opens the group. A cut name shows in full on
/// hover.
fn group_header(ui: &mut egui::Ui, name: &str, count: usize, open: bool) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, GROUP_H), Sense::click());
    let a11y = i18n::list_group_a11y(name, count, open);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let hover = hover_fade(ui, resp.id, resp.hovered());
    let p = ui.painter();
    if hover > 0.0 {
        p.rect_filled(
            rect,
            egui::CornerRadius::same(radius::CONTROL),
            pal.bg_hover.gamma_multiply(hover),
        );
    }
    let cy = rect.center().y;
    icons::paint(
        p,
        egui::Rect::from_center_size(egui::pos2(rect.left() + 12.0, cy), egui::vec2(12.0, 12.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        pal.text_muted,
    );
    // The count follows the name, as in the mockup's "Trong nhà 4"; a long name is cut so the
    // count always shows.
    let count_galley = p.layout_no_wrap(
        count.to_string(),
        theme::font(text::CAPTION),
        pal.text_muted,
    );
    let name_left = rect.left() + 24.0;
    let gap = 6.0;
    let name_max = (rect.right() - 8.0 - count_galley.size().x - gap - name_left).max(0.0);
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(theme::font(text::CAPTION), pal.text_muted),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_max);
    let galley = p.layout_job(job);
    let cut = galley.elided;
    let count_x = group_count_x(name_left, galley.size().x, gap);
    p.galley(
        egui::pos2(name_left, cy - galley.size().y / 2.0),
        galley,
        pal.text_muted,
    );
    p.galley(
        egui::pos2(count_x, cy - count_galley.size().y / 2.0),
        count_galley,
        pal.text_muted,
    );
    let resp = if cut { resp.on_hover_text(name) } else { resp };
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    resp
}

/// How long a list row's hover tint takes to fade in or out (Beeper uses 0.1 s).
const HOVER_FADE_SECS: f32 = 0.1;

/// The strength of a row's hover tint, 0 to 1, eased over [`HOVER_FADE_SECS`].
pub(crate) fn hover_fade(ui: &egui::Ui, id: egui::Id, hovered: bool) -> f32 {
    ui.ctx()
        .animate_bool_with_time(id.with("hover"), hovered, HOVER_FADE_SECS)
}

/// Where a group header's count starts: right after the name and a small gap.
pub(crate) fn group_count_x(name_left: f32, name_w: f32, gap: f32) -> f32 {
    name_left + name_w + gap
}

/// `tip` with the full `name` on top when the name is cut to its row, so hovering a cut name
/// reads it in full.
pub(crate) fn with_full_name(name: &str, elided: bool, tip: String) -> String {
    if elided {
        format!("{name}\n{tip}")
    } else {
        tip
    }
}

/// The hover text of a list row: the source (LAN or Cloud), and a note when the camera is on
/// no grid page.
pub(crate) fn row_tooltip(source: tile::Source, in_grid: bool) -> String {
    if in_grid {
        source.label().to_owned()
    } else {
        format!(
            "{}
{}",
            source.label(),
            i18n::not_in_grid()
        )
    }
}

/// One camera in the list: status dot and name on top, the status icon and word below. The
/// selected row is tinted `accent_soft` and carries a bar.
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
    // The mockup's rows carry no LAN/Cloud chip; the source is in the hover text instead, and a
    // cut name is added to it in full below.
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::CONTROL);
    // The hover tint fades in over HOVER_FADE_SECS, as Beeper's list rows do, instead of snapping.
    let hover = hover_fade(ui, resp.id, resp.hovered());
    if selected {
        p.rect_filled(rect, r, pal.accent_soft);
        // The bar sits inside the rounded row, so the corner never cuts it.
        p.rect_filled(theme::selected_row_bar(rect), 1, pal.accent);
    } else if hover > 0.0 {
        p.rect_filled(rect, r, pal.bg_hover.gamma_multiply(hover));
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

    let name_left = rect.left() + 30.0;
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(
            theme::font(text::BODY),
            if in_grid { pal.text } else { pal.text_muted },
        ),
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - name_left).max(0.0));
    let galley = p.layout_job(job);
    let resp = resp.on_hover_text(with_full_name(
        name,
        galley.elided,
        row_tooltip(source, in_grid),
    ));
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
        // A long label (a big text scale, a long translation) is cut to the row, not painted
        // over its edge, and shown in full on hover.
        let text_left = rect.left() + 32.0;
        let mut job = egui::text::LayoutJob::single_section(
            label.to_owned(),
            egui::TextFormat::simple(theme::font(text::BODY), fg),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(
            (rect.right() - space::SM - text_left).max(0.0),
        );
        let galley = p.layout_job(job);
        let cut = galley.elided;
        p.galley(
            egui::pos2(text_left, rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );
        if cut {
            return resp.on_hover_text(label);
        }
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

/// Inner padding of the layout switch's track and the gap between its segments.
const SWITCH_PAD: f32 = space::XXS;
const SWITCH_GAP: f32 = space::XXS;
/// Width of one segment of the layout switch ("1", "4", "9", "16").
const SEGMENT_W: f32 = 32.0;
/// Height of the layout switch's track: its segments are 28 px, the smallest hit target.
const SWITCH_H: f32 = size::BUTTON_H_SM + 2.0 * SWITCH_PAD;

/// The width of the layout switch: four grid-icon segments on a track.
pub const SWITCH_W: f32 = 4.0 * SEGMENT_W + 3.0 * SWITCH_GAP + 2.0 * SWITCH_PAD;
/// The width of the header tools after the switch: Eco, refresh and fullscreen.
const TOOLS_W: f32 = 3.0 * size::ICON_BUTTON + 2.0 * space::XS;

/// The cameras on the current page whose tile offers Retry: failed or offline. These are what
/// the header's refresh button reconnects.
pub fn refresh_targets(state: &AppState) -> Vec<DeviceId> {
    state
        .page_slots()
        .iter()
        .flatten()
        .filter(|id| {
            // A camera without a view has not started: there is nothing to reconnect.
            state.tiles.get(*id).is_some_and(|v| {
                matches!(
                    TileState::of(Some(v), false),
                    TileState::Failed | TileState::Offline
                )
            })
        })
        .cloned()
        .collect()
}

/// The slot the header's fullscreen button toggles: the fullscreen one (to leave it), else the
/// selected camera's slot on this page, else the first filled slot.
pub fn fullscreen_slot(state: &AppState, selected: Option<&DeviceId>) -> Option<usize> {
    if let Some(fs) = state.fullscreen {
        return Some(fs);
    }
    let slots = state.page_slots();
    selected
        .and_then(|sel| slots.iter().position(|s| s.as_ref() == Some(sel)))
        .or_else(|| slots.iter().position(Option::is_some))
}

/// The header above the grid: title, the grid summary, the page buttons, the 1/4/9/16 switch,
/// then the Eco leaf, refresh and fullscreen at the right edge.
pub fn content_header(
    ui: &mut egui::Ui,
    state: &AppState,
    selected: Option<&DeviceId>,
) -> Vec<Msg> {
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
    let cells = tiles_of(state.layout.grid);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), HEADER_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.label(
                RichText::new(i18n::content_title())
                    .font(theme::font_semibold(text::HEADING))
                    .color(p.text),
            );
            ui.add_space(space::SM);
            ui.label(
                RichText::new(i18n::content_grid_summary(grid_side(cells)))
                    .font(theme::font(text::BODY_SM))
                    .color(p.text_muted),
            );
            let right = nav_w + SWITCH_W + space::SM + gap + TOOLS_W;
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
            ui.add_space(space::SM);

            if eco_toggle(ui, state.settings.eco).clicked() {
                msgs.push(Msg::SetEco(!state.settings.eco));
            }
            let retry = refresh_targets(state);
            let tip = if retry.is_empty() {
                i18n::t(Key::HeaderRefreshNone)
            } else {
                i18n::t(Key::HeaderRefresh)
            };
            if icons::button(ui, Icon::Refresh, tip, !retry.is_empty(), false).clicked() {
                msgs.extend(retry.into_iter().map(Msg::Retry));
            }
            let slot = fullscreen_slot(state, selected);
            let full = state.fullscreen.is_some();
            let (icon, tip) = if full {
                (Icon::ExitFullscreen, i18n::t(Key::ExitFullscreen))
            } else {
                (Icon::Fullscreen, i18n::t(Key::HeaderFullscreen))
            };
            if icons::button(ui, icon, tip, slot.is_some(), full).clicked()
                && let Some(slot) = slot
            {
                msgs.push(Msg::ToggleFullscreen(slot));
            }
        },
    );
    msgs
}

/// The Eco toggle: a leaf that is outlined when Eco mode is off and filled on a tinted square
/// when it is on, so the state does not rest on colour alone. Screen readers hear a check box
/// named after the setting, checked or not; the tooltip says what a click does (ADR-0041).
pub fn eco_toggle(ui: &mut egui::Ui, eco: bool) -> egui::Response {
    let side = size::ICON_BUTTON;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let tip = if eco {
        i18n::t(Key::HeaderEcoOn)
    } else {
        i18n::t(Key::HeaderEcoOff)
    };
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, true, eco, i18n::t(Key::SettingsEco))
    });
    if ui.is_rect_visible(rect) {
        let p = theme::palette();
        let painter = ui.painter();
        let (bg, fg) = eco_colors(p, eco, resp.hovered());
        painter.rect_filled(rect, egui::CornerRadius::same(radius::MD), bg);
        let icon = if eco { Icon::LeafFilled } else { Icon::Leaf };
        icons::paint(painter, rect.shrink(side * 0.24), icon, fg);
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    resp
}

/// Square fill and leaf colour of the Eco toggle: the green eco tokens while on (never the
/// accent, a stronger tint under the pointer), neutral chrome while off.
fn eco_colors(p: &theme::Palette, eco: bool, hovered: bool) -> (egui::Color32, egui::Color32) {
    if eco && hovered {
        (p.eco_soft_hover, p.eco)
    } else if eco {
        (p.eco_soft, p.eco)
    } else if hovered {
        (p.bg_hover, p.text)
    } else {
        (p.transparent, p.text_muted)
    }
}

/// The 1/4/9/16 switch: four grid-icon segments on a sunken track; the chosen one is a raised
/// pill with an underline.
pub fn layout_switch(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let (track, _) = ui.allocate_exact_size(egui::vec2(SWITCH_W, SWITCH_H), Sense::hover());
    ui.painter().rect(
        track,
        egui::CornerRadius::same(radius::CONTROL),
        p.bg_input,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    // The segments are radio buttons; the group node names them for a screen reader.
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(track.shrink(SWITCH_PAD))
            .layout(Layout::left_to_right(Align::Center))
            .accessibility_role(egui::Role::RadioGroup)
            .accessibility_label(i18n::t(Key::ShortcutCatLayout)),
        |ui| {
            ui.spacing_mut().item_spacing.x = SWITCH_GAP;
            for grid in GRIDS {
                let on = state.layout.grid == grid;
                if switch_segment(ui, tiles_of(grid), on).clicked() && !on {
                    msgs.push(Msg::SetGrid(grid));
                }
            }
        },
    );
    msgs
}

/// Tile count of `grid` as the layout switch labels it.
fn tiles_of(grid: Grid) -> u8 {
    grid.tiles() as u8
}

/// One segment of the layout switch. The chosen one is a raised pill with a border and strong
/// text, so it is not told apart by colour alone.
fn switch_segment(ui: &mut egui::Ui, cells: u8, on: bool) -> egui::Response {
    let h = SWITCH_H - 2.0 * SWITCH_PAD;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(SEGMENT_W, h), Sense::click());
    let tip = i18n::grid_layout(cells);
    let resp = resp.on_hover_text(&tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &tip));
    if ui.is_rect_visible(rect) {
        let p = theme::palette();
        let r = radius::CONTROL - 2;
        let painter = ui.painter();
        if on {
            painter.rect(
                rect,
                egui::CornerRadius::same(r),
                p.bg_raised,
                Stroke::new(1.0, p.border_strong),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            painter.rect_filled(rect, egui::CornerRadius::same(r), p.bg_hover);
        }
        let fg = if on || resp.hovered() {
            p.text
        } else {
            p.text_muted
        };
        // The chosen glyph sits a little above centre so its underline clears it; the others
        // stay centred.
        let lift = if on { space::XXS } else { 0.0 };
        let glyph = egui::Rect::from_center_size(
            rect.center() - egui::vec2(0.0, lift),
            egui::Vec2::splat(size::LAYOUT_ICON),
        );
        icons::paint(painter, glyph, Icon::Grid(cells), fg);
        if on {
            // A short underline under the icon: the chosen segment reads without colour.
            let y = rect.bottom() - space::XS;
            painter.line_segment(
                [
                    egui::pos2(rect.center().x - 5.0, y),
                    egui::pos2(rect.center().x + 5.0, y),
                ],
                Stroke::new(1.5, p.accent),
            );
        }
        theme::paint_focus_ring(ui, &resp, r);
    }
    resp
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::time::Duration;

    use camdeck_config::model::{CameraConfig, Config, Grid, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::Capabilities;
    use camdeck_core::caps::StreamId;
    use camdeck_core::frame::{DecodedFrame, TileSize};
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::path::TileView;
    use camdeck_media::session::StateKind;

    use super::*;
    use crate::state::{PlaybackState, PlaybackStatus};

    // -----------------------------------------------------------------------------------------
    // Fixtures shared with the composite tests in `ui/mod.rs`
    // -----------------------------------------------------------------------------------------

    /// The window the headless frames run in.
    pub(crate) const SCREEN: egui::Vec2 = egui::vec2(1000.0, 700.0);

    /// A tile source that knows nothing: every camera is offline, nothing has capabilities.
    pub(crate) struct NoTiles;

    impl TileSource for NoTiles {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            None
        }
    }

    /// An app state with the given LAN cameras. With `paged` every camera sits on a page of its
    /// own, otherwise they all share page 0.
    pub(crate) fn state_with(cams: &[(&DeviceId, &str)], paged: bool) -> AppState {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        let mut pages: Vec<Vec<Option<DeviceId>>> = vec![Vec::new()];
        for (i, (id, name)) in cams.iter().enumerate() {
            cfg.camera.push(CameraConfig::new(
                (*id).clone(),
                *name,
                ProviderId::lan(),
                PresetKey::new("generic"),
                "192.0.2.10",
            ));
            if paged && i > 0 {
                pages.push(Vec::new());
            }
            pages
                .last_mut()
                .expect("there is always a page")
                .push(Some((*id).clone()));
        }
        let layout = GridLayout {
            grid: Grid::G9,
            pages,
            ..GridLayout::default()
        };
        AppState::new(&dir, &cfg, layout)
    }

    #[test]
    fn the_about_button_opens_a_waiting_update() {
        use crate::state::UpdateStatus;
        use crate::update::{Asset, Release, Version};
        let asset = |name: &str| Asset {
            name: name.into(),
            url: format!("https://example.invalid/{name}"),
            size: 1,
        };
        let release = Release {
            version: Version::parse("9.9.9").unwrap().0,
            notes: String::new(),
            page_url: String::new(),
            msi: asset("Peeper-9.9.9-x64.msi"),
            sha256: asset("Peeper-9.9.9-x64.msi.sha256"),
        };
        let mut st = state_with(&[], false);
        assert!(!update_pending(&st));
        assert!(matches!(about_button_msg(&st), Msg::OpenAbout));
        st.update = UpdateStatus::Available(release.clone());
        assert!(matches!(about_button_msg(&st), Msg::OpenUpdate));
        st.update = UpdateStatus::Downloading {
            release,
            done: 0,
            install: true,
        };
        // An install the user started shows in the dialog, not as a badge.
        assert!(!update_pending(&st));
    }

    /// Runs `f` in a child of `ui` that is confined to `rect`, like a panel of `draw`.
    pub(crate) fn in_rect<R>(
        ui: &mut egui::Ui,
        rect: egui::Rect,
        f: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), f)
            .inner
    }

    /// Feeds frames to one egui context: keys, pointer, and the focus Tab has reached.
    pub(crate) struct Driver {
        pub(crate) ctx: egui::Context,
    }

    impl Default for Driver {
        fn default() -> Self {
            let ctx = egui::Context::default();
            i18n::install_fonts(&ctx);
            theme::install(&ctx);
            Driver { ctx }
        }
    }

    impl Driver {
        /// One frame with `events`; returns how soon egui wants the next one.
        pub(crate) fn frame(
            &self,
            events: Vec<egui::Event>,
            run: &mut dyn FnMut(&mut egui::Ui),
        ) -> Duration {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                events,
                ..egui::RawInput::default()
            };
            let mut out = self.ctx.run_ui(input, run);
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        }

        /// One empty frame; returns every painted text with the rect it covers.
        pub(crate) fn texts(
            &self,
            run: &mut dyn FnMut(&mut egui::Ui),
        ) -> Vec<(String, egui::Rect)> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                ..egui::RawInput::default()
            };
            let out = self.ctx.run_ui(input, run);
            let mut v = Vec::new();
            for c in &out.shapes {
                if let egui::Shape::Text(t) = &c.shape {
                    v.push((
                        t.galley.job.text.clone(),
                        egui::Rect::from_min_size(t.pos, t.galley.size()),
                    ));
                }
            }
            v
        }

        /// Six empty frames: sizes, the hit-test of the previous frame and first-use animations
        /// settle. Returns the repaint delay of the last one.
        pub(crate) fn settle(&self, run: &mut dyn FnMut(&mut egui::Ui)) -> Duration {
            let mut last = Duration::ZERO;
            for _ in 0..6 {
                last = self.frame(Vec::new(), run);
            }
            last
        }

        /// Presses and releases `key`, then lets one more frame run.
        pub(crate) fn key(&self, key: egui::Key, run: &mut dyn FnMut(&mut egui::Ui)) {
            for pressed in [true, false] {
                let ev = egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                self.frame(vec![ev], run);
            }
            self.frame(Vec::new(), run);
        }

        /// Clicks the primary button at `at`.
        pub(crate) fn click(&self, at: egui::Pos2, run: &mut dyn FnMut(&mut egui::Ui)) {
            for pressed in [true, false] {
                self.frame(
                    super::super::grid::tests::click_frame(at, pressed).events,
                    run,
                );
            }
            self.frame(Vec::new(), run);
        }

        /// Where the keyboard focus is, as of the last frame.
        pub(crate) fn focused_rect(&self) -> Option<egui::Rect> {
            let id = self.ctx.memory(|m| m.focused())?;
            self.ctx.read_response(id).map(|r| r.rect)
        }

        /// Presses Tab once.
        pub(crate) fn tab(&self, run: &mut dyn FnMut(&mut egui::Ui)) {
            self.key(egui::Key::Tab, run);
        }

        /// Presses Tab `n` times and returns the rect of the widget that has the focus.
        pub(crate) fn tab_to(
            &self,
            n: usize,
            run: &mut dyn FnMut(&mut egui::Ui),
        ) -> Option<egui::Rect> {
            for _ in 0..n {
                self.tab(run);
            }
            self.focused_rect()
        }

        /// Presses Tab until the focus leaves, repeats a widget or `limit` is reached; returns
        /// the rects of the stops in the order Tab visited them.
        pub(crate) fn tab_walk(
            &self,
            run: &mut dyn FnMut(&mut egui::Ui),
            limit: usize,
        ) -> Vec<egui::Rect> {
            let mut stops: Vec<egui::Rect> = Vec::new();
            for _ in 0..limit {
                self.tab(run);
                match self.focused_rect() {
                    Some(r) if !stops.contains(&r) => stops.push(r),
                    _ => break,
                }
            }
            stops
        }
    }

    /// On a fresh screen: Tab to the `n`-th stop, press Enter, and return what the shell emitted
    /// on the way (the buffer is cleared right before Enter).
    fn enter_on(n: usize, run: &mut dyn FnMut(&mut egui::Ui), got: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let d = Driver::default();
        d.settle(run);
        d.tab_to(n, run);
        got.borrow_mut().clear();
        d.key(egui::Key::Enter, run);
        std::mem::take(&mut *got.borrow_mut())
    }

    /// The tracking story button (feature `story-preview`) is one more rail stop, right after Add.
    const STORY: usize = if cfg!(feature = "story-preview") {
        1
    } else {
        0
    };

    fn rail_rect() -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(0.0, space::SM),
            egui::vec2(size::RAIL_W, SCREEN.y - 2.0 * space::SM),
        )
    }

    fn list_rect() -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(size::RAIL_W, 0.0),
            egui::vec2(size::LIST_W, SCREEN.y),
        )
        .shrink(space::MD)
    }

    fn header_rect() -> egui::Rect {
        let left = size::RAIL_W + size::LIST_W;
        egui::Rect::from_min_size(egui::pos2(left, 0.0), egui::vec2(SCREEN.x - left, HEADER_H))
    }

    fn rail_run<'a>(
        st: &'a AppState,
        got: &'a RefCell<Vec<Msg>>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        move |ui| {
            let mut open = true;
            let msgs = in_rect(ui, rail_rect(), |ui| {
                rail(ui, st, &NoTiles, &[], &mut open, &mut None, &mut false)
            });
            got.borrow_mut().extend(msgs);
        }
    }

    /// Like `rail_run`, but the caller owns the list-open flag so a test can read what the toggle did.
    fn rail_run_with<'a>(
        st: &'a AppState,
        open: &'a std::cell::Cell<bool>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        move |ui| {
            let mut flag = open.get();
            in_rect(ui, rail_rect(), |ui| {
                rail(ui, st, &NoTiles, &[], &mut flag, &mut None, &mut false)
            });
            open.set(flag);
        }
    }

    fn list_run<'a>(
        st: &'a AppState,
        selected: &'a RefCell<Option<DeviceId>>,
        query: &'a RefCell<ListState>,
        got: &'a RefCell<Vec<Msg>>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        move |ui| {
            let mut sel = selected.borrow_mut();
            let mut ls = query.borrow_mut();
            let msgs = in_rect(ui, list_rect(), |ui| {
                list(
                    ui,
                    st,
                    &NoTiles,
                    &HashSet::new(),
                    &mut sel,
                    &mut ls,
                    &[],
                    &|_| None,
                )
            });
            got.borrow_mut().extend(msgs);
        }
    }

    fn header_run<'a>(
        st: &'a AppState,
        got: &'a RefCell<Vec<Msg>>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        move |ui| {
            let msgs = in_rect(ui, header_rect(), |ui| content_header(ui, st, None));
            got.borrow_mut().extend(msgs);
        }
    }

    pub(crate) fn playback_of(device: &DeviceId) -> PlaybackState {
        PlaybackState {
            device: device.clone(),
            day: (2026, 1, 2),
            day_start_unix: 0,
            status: PlaybackStatus::Ready,
            segments: Vec::new(),
            playing: None,
            request_id: 1,
            cloud_segments: Vec::new(),
            alarm_unix: None,
            paused: None,
            selection: None,
            open_gen: 0,
        }
    }

    fn two_cameras() -> (DeviceId, DeviceId) {
        (DeviceId::lan("cam-1"), DeviceId::lan("cam-2"))
    }

    // -----------------------------------------------------------------------------------------
    // Pure helpers
    // -----------------------------------------------------------------------------------------

    #[test]
    fn grid_side_is_the_smallest_square_that_holds_the_cells() {
        assert_eq!(grid_side(0), 1);
        assert_eq!(grid_side(1), 1);
        assert_eq!(grid_side(4), 2);
        assert_eq!(grid_side(5), 3);
        assert_eq!(grid_side(9), 3);
        assert_eq!(grid_side(16), 4);
        assert_eq!(grid_side(17), 4, "more than 16 cells is still a 4 x 4 grid");
    }

    #[test]
    fn the_list_search_ignores_case_and_surrounding_blanks() {
        assert!(matches_query("Front door", ""));
        assert!(matches_query("Front door", "   "));
        assert!(matches_query("Front door", "DOOR"));
        assert!(matches_query("Front door", " front "));
        assert!(!matches_query("Front door", "garage"));
        assert!(matches_query("Cổng chính", "chính"));
    }

    #[test]
    fn the_defence_button_cycles_off_home_away_sleep() {
        let mut mode = DefenceMode::Off;
        let mut seen = Vec::new();
        for _ in 0..4 {
            mode = next_defence_mode(mode);
            seen.push(mode);
        }
        assert_eq!(
            seen,
            [
                DefenceMode::Home,
                DefenceMode::Away,
                DefenceMode::Sleep,
                DefenceMode::Off
            ]
        );
    }

    #[test]
    fn the_schedule_button_works_on_playback_then_selection_then_the_first_camera() {
        let (a, b) = two_cameras();
        let mut st = state_with(&[(&a, "Front"), (&b, "Back")], false);
        assert_eq!(schedule_target(&st, None), Some(a.clone()));
        assert_eq!(schedule_target(&st, Some(&b)), Some(b.clone()));
        assert_eq!(
            schedule_target(&st, Some(&DeviceId::lan("gone"))),
            Some(a.clone()),
            "a selection that is no longer a camera falls back to the first one"
        );
        st.playback = Some(playback_of(&b));
        assert_eq!(schedule_target(&st, Some(&a)), Some(b));
        let none = state_with(&[], false);
        assert_eq!(schedule_target(&none, None), None);
    }

    #[test]
    fn the_unread_badge_caps_at_ninety_nine_plus() {
        assert_eq!(badge_text(1), "1");
        assert_eq!(badge_text(99), "99");
        assert_eq!(badge_text(100), "99+");
    }

    #[test]
    fn the_grid_button_leaves_playback_or_fullscreen_and_otherwise_does_nothing() {
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Front")], false);
        assert!(grid_button_msg(&st).is_none());
        st.fullscreen = Some(2);
        assert!(matches!(
            grid_button_msg(&st),
            Some(Msg::ToggleFullscreen(2))
        ));
        st.playback = Some(playback_of(&a));
        assert!(
            matches!(grid_button_msg(&st), Some(Msg::ClosePlayback)),
            "playback wins over fullscreen"
        );
    }

    // -----------------------------------------------------------------------------------------
    // Rail
    // -----------------------------------------------------------------------------------------

    #[test]
    fn each_rail_button_sends_its_message() {
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Front")], false);
        st.fullscreen = Some(3);
        let got = RefCell::new(Vec::new());
        let mut run = rail_run(&st, &got);
        for n in 1..=5 + STORY {
            let msgs = enter_on(n, &mut run, &got);
            let ok = match (n, msgs.as_slice()) {
                (1, []) => true, // the list toggle flips a flag and sends nothing
                (2, [Msg::ToggleFullscreen(3)]) => true,
                (3, [Msg::OpenAddCamera]) => true,
                (4, []) if STORY == 1 => true, // the story button opens its window, no message
                (k, [Msg::OpenSettings]) if k == 4 + STORY => true,
                (k, [Msg::OpenAbout]) if k == 5 + STORY => true,
                _ => false,
            };
            assert!(ok, "rail stop {n} sent {msgs:?}");
        }
    }

    #[test]
    fn the_rail_grid_button_closes_playback() {
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Front")], false);
        st.playback = Some(playback_of(&a));
        let got = RefCell::new(Vec::new());
        let mut run = rail_run(&st, &got);
        let msgs = enter_on(2, &mut run, &got);
        assert!(matches!(msgs.as_slice(), [Msg::ClosePlayback]), "{msgs:?}");
    }

    #[test]
    fn the_rail_grid_button_is_quiet_on_the_grid() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let got = RefCell::new(Vec::new());
        let mut run = rail_run(&st, &got);
        let msgs = enter_on(2, &mut run, &got);
        assert!(msgs.is_empty(), "{msgs:?}");
    }

    #[test]
    fn the_top_slot_of_the_rail_toggles_the_camera_list() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let open = std::cell::Cell::new(true);
        let mut run = rail_run_with(&st, &open);
        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 12);
        assert!(
            stops[0].center().y < stops[1].center().y,
            "the toggle is the first stop, above the grid button"
        );
        assert!(
            stops[0].min.y < rail_rect().min.y + space::MD + size::RAIL_BUTTON,
            "the toggle takes the slot the old app mark had"
        );
        let d = Driver::default();
        d.settle(&mut run);
        d.tab_to(1, &mut run);
        d.key(egui::Key::Enter, &mut run);
        assert!(!open.get(), "Enter on the top slot closes the open list");
        d.key(egui::Key::Enter, &mut run);
        assert!(open.get(), "and opens it again");
    }

    #[test]
    fn the_rail_has_no_bell_or_schedule_button() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let got = RefCell::new(Vec::new());
        let mut run = rail_run(&st, &got);
        for n in 1..=5 {
            let msgs = enter_on(n, &mut run, &got);
            assert!(
                !msgs.iter().any(|m| matches!(
                    m,
                    Msg::ToggleNotificationCenter | Msg::OpenPresetSchedule(_)
                )),
                "rail stop {n} sent {msgs:?}"
            );
        }
    }

    #[test]
    fn tab_walks_the_rail_from_top_to_bottom() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let got = RefCell::new(Vec::new());
        let mut run = rail_run(&st, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 12);
        assert_eq!(
            stops.len(),
            5 + STORY,
            "toggle, grid, add, (story,) settings, about"
        );
        assert!(
            stops.windows(2).all(|w| w[0].center().y < w[1].center().y),
            "Tab goes down the rail: {stops:?}"
        );
        assert!(
            stops[2 + STORY].center().y < stops[3 + STORY].center().y - size::RAIL_BUTTON,
            "settings and about sit apart from the top group"
        );
    }

    // -----------------------------------------------------------------------------------------
    // Camera list
    // -----------------------------------------------------------------------------------------

    #[test]
    fn tab_walks_the_list_search_rows_then_actions() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 12);
        assert_eq!(
            stops.len(),
            8,
            "List view, Card view, search, Area map, two rows, import, add camera: {stops:?}"
        );
        // The two view toggles sit side by side in the header; below them Tab goes down.
        assert_eq!(stops[0].center().y, stops[1].center().y);
        assert!(stops[0].center().x < stops[1].center().x);
        assert!(
            stops[1..]
                .windows(2)
                .all(|w| w[0].center().y < w[1].center().y),
            "Tab goes down the list: {stops:?}"
        );
        assert_eq!(stops[4].height(), ROW_H);
    }

    #[test]
    fn the_list_ends_with_a_full_width_add_camera_button() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 12);
        let add = *stops.last().expect("stops");
        assert_eq!(add.width(), stops[2].width(), "as wide as the search");
        assert!(add.bottom() <= list_rect().bottom(), "inside the list");
        let msgs = enter_on(8, &mut run, &got);
        assert!(matches!(msgs.as_slice(), [Msg::OpenAddCamera]), "{msgs:?}");
    }

    #[test]
    fn the_add_camera_button_sits_on_the_list_s_bottom_padding() {
        // The panel's MD padding is the only space under the button, the same as at its sides:
        // the reserved footer must match what is drawn, or the gap grows by a phantom row.
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let add = *d.tab_walk(&mut run, 12).last().expect("stops");
        let gap = list_rect().bottom() - add.bottom();
        assert!(gap.abs() < 0.5, "gap under Add camera: {gap}");
    }

    #[test]
    fn a_group_header_puts_its_count_right_after_the_name() {
        let (st, _) = grouped_state();
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let texts = d.texts(&mut run);
        let find = |want: &str| {
            texts
                .iter()
                .find(|(t, _)| t == want)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("no {want:?} in {texts:?}"))
        };
        let name = find("Trong nhà");
        let count = texts
            .iter()
            .find(|(t, r)| t == "2" && (r.center().y - name.center().y).abs() < 2.0)
            .map(|(_, r)| *r)
            .expect("the count sits on the header's line");
        let gap = count.left() - name.right();
        assert!(
            (0.0..=10.0).contains(&gap),
            "count follows the name: gap {gap}"
        );
        assert!(
            count.right() < list_rect().right() - 40.0,
            "not pushed to the right edge: {count:?}"
        );
    }

    #[test]
    fn list_rows_show_no_lan_chip_and_name_the_source_on_hover() {
        let (st, _) = grouped_state();
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let texts = d.texts(&mut run);
        assert!(
            !texts.iter().any(|(t, _)| t == "LAN" || t == "Cloud"),
            "no source chip on the rows: {texts:?}"
        );
        assert_eq!(row_tooltip(tile::Source::Lan, true), "LAN");
        let off = row_tooltip(tile::Source::Lan, false);
        assert!(
            off.starts_with(
                "LAN
"
            ) && off.ends_with(i18n::not_in_grid()),
            "{off}"
        );
    }

    /// A tile source whose live sessions say every camera is opening.
    struct OpeningTiles;

    impl TileSource for OpeningTiles {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            Some(TileView {
                state: StateKind::Opening,
                path: None,
                decoder: None,
                hint: None,
                stream: StreamId::Main,
                retry: None,
            })
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            None
        }
    }

    #[test]
    fn a_list_row_shows_the_same_state_as_its_tile() {
        // The app state has no view yet (offline), but the live session is opening: the tile
        // reads the session, so the row must too.
        let (st, [a, ..]) = grouped_state();
        assert_eq!(row_state(&st, &NoTiles, &a), TileState::Offline);
        assert_eq!(row_state(&st, &OpeningTiles, &a), TileState::Connecting);
        let grid_view = tile::view_now(&st, &OpeningTiles, &a);
        assert_eq!(
            row_state(&st, &OpeningTiles, &a),
            TileState::of(grid_view.as_ref(), false),
            "row and tile read one source"
        );
        let mut sel = None;
        let mut ls = ListState::default();
        let mut run = |ui: &mut egui::Ui| {
            in_rect(ui, list_rect(), |ui| {
                list(
                    ui,
                    &st,
                    &OpeningTiles,
                    &HashSet::new(),
                    &mut sel,
                    &mut ls,
                    &[],
                    &|_| None,
                )
            });
        };
        let d = Driver::default();
        d.settle(&mut run);
        let texts = d.texts(&mut run);
        let connecting = TileState::Connecting.label();
        let offline = TileState::Offline.label();
        assert_eq!(
            texts.iter().filter(|(t, _)| t == connecting).count(),
            4,
            "every row says connecting: {texts:?}"
        );
        assert!(!texts.iter().any(|(t, _)| t == offline), "{texts:?}");
    }

    /// Cameras Alpha (no group), Bep and Khach (Trong nha) and San (Ngoai troi), all fake.
    fn grouped_state() -> (AppState, [DeviceId; 4]) {
        let ids = [1, 2, 3, 4].map(|n| DeviceId::lan(&format!("cam-{n}")));
        let mut st = state_with(
            &[
                (&ids[0], "Alpha"),
                (&ids[1], "Bep"),
                (&ids[2], "Khach"),
                (&ids[3], "San"),
            ],
            false,
        );
        st.groups.insert(ids[1].clone(), "Trong nhà".into());
        st.groups.insert(ids[2].clone(), "Trong nhà".into());
        st.groups.insert(ids[3].clone(), "Ngoài trời".into());
        (st, ids)
    }

    #[test]
    fn the_list_puts_ungrouped_cameras_first_then_each_group_with_its_count() {
        let (st, [a, b, c, d]) = grouped_state();
        let cams = vec![a.clone(), b.clone(), c.clone(), d.clone()];
        let group = |name: &str, count, open| ListEntry::Group {
            key: name.to_lowercase(),
            name: name.into(),
            count,
            open,
        };
        assert_eq!(
            list_entries(&st, &cams, "", &HashSet::new()),
            vec![
                ListEntry::Camera(a.clone()),
                group("Ngoài trời", 1, true),
                ListEntry::Camera(d.clone()),
                group("Trong nhà", 2, true),
                ListEntry::Camera(b.clone()),
                ListEntry::Camera(c.clone()),
            ]
        );
        // A folded group keeps its header and count but hides its cameras.
        let folded: HashSet<String> = ["trong nhà".to_owned()].into();
        assert_eq!(
            list_entries(&st, &cams, "", &folded),
            vec![
                ListEntry::Camera(a.clone()),
                group("Ngoài trời", 1, true),
                ListEntry::Camera(d.clone()),
                group("Trong nhà", 2, false),
            ]
        );
        // A search opens every group, counts the matches and drops groups without one.
        assert_eq!(
            list_entries(&st, &cams, "khach", &folded),
            vec![group("Trong nhà", 1, true), ListEntry::Camera(c.clone())]
        );
        // Without groups there are no headers at all.
        let plain = state_with(&[(&a, "Alpha"), (&b, "Bep")], false);
        assert_eq!(
            list_entries(&plain, &[a.clone(), b.clone()], "", &HashSet::new()),
            vec![ListEntry::Camera(a), ListEntry::Camera(b)]
        );
    }

    #[test]
    fn a_group_header_is_one_tab_stop_that_folds_and_opens_by_keyboard() {
        let (st, _) = grouped_state();
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let open = d.tab_walk(&mut run, 20).len();
        // Stops: List view, Card view, search, Area map, Alpha, the "Ngoài trời" header, San, then
        // the "Trong nhà" header.
        let _ = enter_on(8, &mut run, &got);
        assert!(ls.borrow().collapsed.contains("trong nhà"), "folded");
        d.settle(&mut run);
        assert_eq!(
            d.tab_walk(&mut run, 20).len(),
            open - 2,
            "its two rows are gone"
        );
        let _ = enter_on(8, &mut run, &got);
        assert!(ls.borrow().collapsed.is_empty(), "opened again");
    }

    #[test]
    fn the_search_narrows_the_rows_that_tab_visits() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        for (query, rows) in [("back", 1), ("r", 2), ("zzz", 0)] {
            let (sel, got) = (RefCell::new(None), RefCell::new(Vec::new()));
            let ls = RefCell::new(ListState {
                query: query.to_owned(),
                ..ListState::default()
            });
            let mut run = list_run(&st, &sel, &ls, &got);
            let d = Driver::default();
            d.settle(&mut run);
            assert_eq!(
                d.tab_walk(&mut run, 12).len(),
                2 + 1 + 1 + rows + 2,
                "query {query:?}"
            );
        }
    }

    #[test]
    fn clicking_a_row_selects_the_camera_and_goes_to_its_page() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], true);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let rows = d.tab_walk(&mut run, 12);
        let row_b = rows[5];
        got.borrow_mut().clear();
        d.click(row_b.center(), &mut run);
        assert_eq!(*sel.borrow(), Some(b));
        assert!(
            matches!(got.borrow().as_slice(), [Msg::NextPage]),
            "camera 2 is on page 2: {:?}",
            got.borrow()
        );
    }

    #[test]
    fn a_row_can_be_chosen_with_the_keyboard() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        d.tab_to(6, &mut run);
        d.key(egui::Key::Enter, &mut run);
        assert_eq!(
            *sel.borrow(),
            Some(b),
            "the sixth stop is the second camera"
        );
        assert!(got.borrow().is_empty(), "same page: nothing to send");
    }

    #[test]
    fn a_row_during_playback_opens_that_camera_s_playback() {
        let (a, b) = two_cameras();
        let mut st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        st.playback = Some(playback_of(&a));
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let msgs = {
            let d = Driver::default();
            d.settle(&mut run);
            d.tab_to(6, &mut run);
            got.borrow_mut().clear();
            d.key(egui::Key::Enter, &mut run);
            std::mem::take(&mut *got.borrow_mut())
        };
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::OpenPlayback { device, day: (2026, 1, 2), day_start_unix: 0 }] if *device == b
            ),
            "{msgs:?}"
        );
    }

    // -----------------------------------------------------------------------------------------
    // Content header
    // -----------------------------------------------------------------------------------------

    /// A running tile in `kind`, for the refresh tests.
    fn tile_view(kind: StateKind) -> TileView {
        TileView {
            state: kind,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        }
    }

    /// One frame with a key press and release carrying `modifiers`, then an empty frame.
    fn chord(d: &Driver, key: egui::Key, run: &mut dyn FnMut(&mut egui::Ui)) {
        for pressed in [true, false] {
            let ev = egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            d.frame(vec![ev], run);
        }
        d.frame(Vec::new(), run);
    }

    #[test]
    fn the_layout_switch_sends_set_grid_for_the_other_layouts_only() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        assert!(matches!(st.layout.grid, Grid::G9));
        let got = RefCell::new(Vec::new());
        let mut run = header_run(&st, &got);
        for n in 1..=4 {
            let msgs = enter_on(n, &mut run, &got);
            let ok = matches!(
                (n, msgs.as_slice()),
                (1, [Msg::SetGrid(Grid::G1)])
                    | (2, [Msg::SetGrid(Grid::G4)])
                    | (3, [])
                    | (4, [Msg::SetGrid(Grid::G16)])
            );
            assert!(ok, "switch stop {n} sent {msgs:?}");
        }
    }

    #[test]
    fn the_layout_switch_draws_grid_icons_and_keeps_its_names() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut track = egui::Rect::NOTHING;
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 80.0),
                )),
                ..egui::RawInput::default()
            };
            out.textures_delta.clear();
            out = ctx.run_ui(input, |ui| {
                let at = ui.cursor().min;
                let _ = layout_switch(ui, &st);
                track = egui::Rect::from_min_size(at, egui::vec2(SWITCH_W, SWITCH_H));
            });
        }
        out.textures_delta.clear();
        let inside: Vec<_> = out
            .shapes
            .iter()
            .filter(|c| track.intersects(c.shape.visual_bounding_rect()))
            .map(|c| &c.shape)
            .collect();
        assert!(
            !inside.iter().any(|s| matches!(s, egui::Shape::Text(_))),
            "the layout switch shows icons, not numbers"
        );
        let cells = inside
            .iter()
            .filter(|s| matches!(s, egui::Shape::Rect(r) if r.stroke.is_empty() && r.rect.width() < SEGMENT_W / 2.0))
            .count();
        assert_eq!(
            cells,
            1 + 4 + 9 + 16,
            "one small square per tile of each layout"
        );
        let names: Vec<String> = out
            .platform_output
            .accesskit_update
            .expect("accesskit is on")
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        for n in [1u8, 4, 9, 16] {
            let want = i18n::grid_layout(n);
            assert!(
                names.contains(&want),
                "{want:?} is still the accessible name"
            );
        }
    }

    /// The grid cells the layout switch paints at `zoom`, one list per segment from left to
    /// right, with each segment's rect.
    fn switch_glyphs(st: &AppState, zoom: f32) -> Vec<(egui::Rect, Vec<egui::Rect>)> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.set_zoom_factor(zoom);
        let mut track = egui::Rect::NOTHING;
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 80.0),
                )),
                ..egui::RawInput::default()
            };
            out.textures_delta.clear();
            out = ctx.run_ui(input, |ui| {
                ui.add_space(3.3);
                ui.horizontal(|ui| {
                    ui.add_space(5.7);
                    let at = ui.cursor().min;
                    let _ = layout_switch(ui, st);
                    track = egui::Rect::from_min_size(at, egui::vec2(SWITCH_W, SWITCH_H));
                });
            });
        }
        out.textures_delta.clear();
        let h = SWITCH_H - 2.0 * SWITCH_PAD;
        (0..GRIDS.len())
            .map(|i| {
                let seg = egui::Rect::from_min_size(
                    track.min
                        + egui::vec2(SWITCH_PAD + i as f32 * (SEGMENT_W + SWITCH_GAP), SWITCH_PAD),
                    egui::vec2(SEGMENT_W, h),
                );
                let cells = out
                    .shapes
                    .iter()
                    .filter_map(|c| match &c.shape {
                        egui::Shape::Rect(r)
                            if r.stroke.is_empty()
                                && r.rect.width() < SEGMENT_W / 2.0
                                && seg.contains(r.rect.center()) =>
                        {
                            Some(r.rect)
                        }
                        _ => None,
                    })
                    .collect();
                (seg, cells)
            })
            .collect()
    }

    #[test]
    fn the_layout_glyphs_sit_on_whole_pixels_and_only_the_chosen_one_is_raised() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let chosen = GRIDS.iter().position(|&g| g == st.layout.grid).unwrap();
        for zoom in [1.0, 1.25, 1.5] {
            let segs = switch_glyphs(&st, zoom);
            for (i, (seg, cells)) in segs.iter().enumerate() {
                assert_eq!(
                    cells.len(),
                    usize::from(tiles_of(GRIDS[i])),
                    "zoom {zoom}, segment {i}"
                );
                let whole = |v: f32| ((v * zoom) - (v * zoom).round()).abs() < 1e-3;
                for c in cells {
                    assert!(
                        whole(c.min.x) && whole(c.min.y) && whole(c.max.x) && whole(c.max.y),
                        "zoom {zoom}, segment {i}: cell {c:?} is not on whole pixels"
                    );
                    assert!(
                        (c.size() - cells[0].size()).length() < 1e-3,
                        "zoom {zoom}, segment {i}: cells differ in size {c:?} vs {:?}",
                        cells[0]
                    );
                }
                let glyph = cells.iter().fold(egui::Rect::NOTHING, |a, c| a.union(*c));
                let lift = seg.center().y - glyph.center().y;
                let want = if i == chosen { space::XXS } else { 0.0 };
                assert!(
                    (lift - want).abs() <= 0.5 / zoom + 1e-3,
                    "zoom {zoom}, segment {i}: the glyph is lifted {lift}, want {want}"
                );
            }
        }
    }

    #[test]
    fn the_header_tools_follow_the_switch_from_left_to_right() {
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let got = RefCell::new(Vec::new());
        let mut run = header_run(&st, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 12);
        assert_eq!(
            stops.len(),
            6,
            "four layouts, Eco and fullscreen; refresh has nothing to do"
        );
        assert!(
            stops.windows(2).all(|w| w[0].center().x < w[1].center().x),
            "{stops:?}"
        );
        assert!(
            stops[5].right() <= header_rect().right(),
            "the tools end at the right edge"
        );
    }

    #[test]
    fn the_page_buttons_come_before_the_switch_and_only_the_usable_one_is_a_stop() {
        let (a, b) = two_cameras();
        let mut st = state_with(&[(&a, "Front"), (&b, "Back")], true);
        let got = RefCell::new(Vec::new());
        {
            let mut run = header_run(&st, &got);
            let d = Driver::default();
            d.settle(&mut run);
            let stops = d.tab_walk(&mut run, 12);
            assert_eq!(stops.len(), 7, "next page, four layouts, Eco, fullscreen");
            assert!(stops.windows(2).all(|w| w[0].center().x < w[1].center().x));
            let msgs = enter_on(1, &mut run, &got);
            assert!(matches!(msgs.as_slice(), [Msg::NextPage]), "{msgs:?}");
        }
        st.page = 1;
        let mut run = header_run(&st, &got);
        let d = Driver::default();
        d.settle(&mut run);
        assert_eq!(
            d.tab_walk(&mut run, 12).len(),
            7,
            "previous page and the rest"
        );
        let msgs = enter_on(1, &mut run, &got);
        assert!(matches!(msgs.as_slice(), [Msg::PrevPage]), "{msgs:?}");
    }

    /// Paints the real Eco toggle at (10, 10), with the pointer on it when `hover` is set, and
    /// returns its square fill and the colours of the leaf strokes and fills.
    fn painted_eco(eco: bool, hover: bool) -> (egui::Color32, Vec<egui::Color32>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let at = egui::pos2(10.0, 10.0);
        let mut out = egui::FullOutput::default();
        for _ in 0..3 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(200.0, 80.0),
                )),
                ..egui::RawInput::default()
            };
            let c = at + egui::Vec2::splat(size::ICON_BUTTON / 2.0);
            let away = egui::pos2(190.0, 70.0);
            input
                .events
                .push(egui::Event::PointerMoved(if hover { c } else { away }));
            out.textures_delta.clear();
            out = ctx.run_ui(input, |ui| {
                let r = egui::Rect::from_min_size(at, egui::Vec2::splat(size::ICON_BUTTON));
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                    let _ = eco_toggle(ui, eco);
                });
            });
        }
        out.textures_delta.clear();
        let mut fill = None;
        let mut leaf = Vec::new();
        for c in &out.shapes {
            match &c.shape {
                egui::Shape::Rect(r) if fill.is_none() => fill = Some(r.fill),
                egui::Shape::Path(p) => {
                    leaf.push(p.fill);
                    if let egui::epaint::ColorMode::Solid(col) = p.stroke.color {
                        leaf.push(col);
                    }
                }
                egui::Shape::LineSegment { stroke, .. } => leaf.push(stroke.color),
                _ => {}
            }
        }
        leaf.retain(|c| c.a() > 0);
        (fill.expect("the toggle paints its square"), leaf)
    }

    /// The owner's report (0.5.5): Eco on was painted with the app accent. The painted toggle
    /// must use the green eco tokens, and neutral chrome when off.
    #[test]
    fn the_eco_leaf_is_filled_with_the_green_eco_tokens_when_on() {
        let (fill, leaf) = painted_eco(true, false);
        let p = theme::palette();
        assert_eq!(fill, p.eco_soft, "eco on: square");
        assert!(!leaf.is_empty(), "eco on: the leaf is painted");
        assert!(leaf.iter().all(|c| *c == p.eco), "eco on: leaf {leaf:?}");
        let (fill, leaf) = painted_eco(true, true);
        assert_eq!(fill, p.eco_soft_hover, "eco on, hovered: a stronger tint");
        assert!(
            leaf.iter().all(|c| *c == p.eco),
            "eco on, hovered: {leaf:?}"
        );
        let (fill, leaf) = painted_eco(false, false);
        assert_eq!(fill, p.transparent, "eco off: square");
        assert!(!leaf.is_empty(), "eco off: the leaf is painted");
        assert!(
            leaf.iter().all(|c| *c == p.text_muted),
            "eco off: leaf {leaf:?}"
        );
        let (fill, leaf) = painted_eco(false, true);
        assert_eq!(fill, p.bg_hover, "eco off, hovered: square");
        assert!(
            leaf.iter().all(|c| *c == p.text),
            "eco off, hovered: {leaf:?}"
        );
    }

    #[test]
    fn the_eco_leaf_flips_the_saved_eco_setting_by_keyboard_and_by_click() {
        let a = DeviceId::lan("cam-1");
        for on in [false, true] {
            let mut st = state_with(&[(&a, "Front")], false);
            st.settings.eco = on;
            let got = RefCell::new(Vec::new());
            let mut run = header_run(&st, &got);
            let msgs = enter_on(5, &mut run, &got);
            assert!(
                matches!(msgs.as_slice(), [Msg::SetEco(next)] if *next == !on),
                "Enter with eco {on}: {msgs:?}"
            );
            let d = Driver::default();
            d.settle(&mut run);
            let leaf = d.tab_to(5, &mut run).expect("the leaf is a Tab stop");
            assert_eq!(leaf.width(), size::ICON_BUTTON);
            got.borrow_mut().clear();
            d.click(leaf.center(), &mut run);
            assert!(
                matches!(got.borrow().as_slice(), [Msg::SetEco(next)] if *next == !on),
                "click with eco {on}: {:?}",
                got.borrow()
            );
        }
    }

    #[test]
    fn screen_readers_hear_the_eco_leaf_as_a_checked_or_unchecked_check_box() {
        use egui::accesskit::Toggled;
        let a = DeviceId::lan("cam-1");
        for on in [false, true] {
            let mut st = state_with(&[(&a, "Front")], false);
            st.settings.eco = on;
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let mut found = None;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                    ..egui::RawInput::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    in_rect(ui, header_rect(), |ui| content_header(ui, &st, None));
                });
                out.textures_delta.clear();
                let update = out
                    .platform_output
                    .accesskit_update
                    .expect("accesskit is on");
                found = update
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == egui::Role::CheckBox)
                    .map(|(_, n)| (n.label().map(str::to_owned), n.toggled()));
            }
            let (label, toggled) = found.expect("the leaf is a check box");
            assert_eq!(label.as_deref(), Some(i18n::t(Key::SettingsEco)));
            let want = if on { Toggled::True } else { Toggled::False };
            assert_eq!(toggled, Some(want), "eco {on}");
        }
    }

    #[test]
    fn refresh_reconnects_only_the_failed_or_closed_cameras_on_this_page() {
        let (a, b) = two_cameras();
        let c = DeviceId::lan("cam-3");
        let d = DeviceId::lan("cam-4");
        let mut st = state_with(&[(&a, "A"), (&b, "B"), (&c, "C"), (&d, "D")], false);
        st.tiles.insert(a.clone(), tile_view(StateKind::Closed));
        st.tiles.insert(b.clone(), tile_view(StateKind::Live));
        st.tiles.insert(c.clone(), tile_view(StateKind::AuthFailed));
        // `d` has not started: there is nothing to reconnect yet.
        assert_eq!(refresh_targets(&st), vec![a.clone(), c.clone()]);

        let got = RefCell::new(Vec::new());
        {
            let mut run = header_run(&st, &got);
            let msgs = enter_on(6, &mut run, &got);
            assert!(
                matches!(msgs.as_slice(), [Msg::Retry(x), Msg::Retry(y)] if *x == a && *y == c),
                "{msgs:?}"
            );
        }

        st.tiles.insert(a.clone(), tile_view(StateKind::Live));
        st.tiles.insert(c.clone(), tile_view(StateKind::Live));
        assert!(refresh_targets(&st).is_empty());
    }

    #[test]
    fn the_fullscreen_button_picks_the_selected_tile_and_leaves_fullscreen() {
        let (a, b) = two_cameras();
        let mut st = state_with(&[(&a, "Front"), (&b, "Back")], false);
        assert_eq!(fullscreen_slot(&st, None), Some(0));
        assert_eq!(fullscreen_slot(&st, Some(&b)), Some(1));
        assert_eq!(
            fullscreen_slot(&st, Some(&DeviceId::lan("elsewhere"))),
            Some(0),
            "a camera that is not on this page falls back to the first tile"
        );
        let empty = state_with(&[], false);
        assert_eq!(fullscreen_slot(&empty, None), None);

        let got = RefCell::new(Vec::new());
        {
            let mut run = header_run(&st, &got);
            let msgs = enter_on(6, &mut run, &got);
            assert!(
                matches!(msgs.as_slice(), [Msg::ToggleFullscreen(0)]),
                "{msgs:?}"
            );
        }
        st.fullscreen = Some(1);
        assert_eq!(fullscreen_slot(&st, Some(&a)), Some(1));
        let mut run = header_run(&st, &got);
        let msgs = enter_on(6, &mut run, &got);
        assert!(
            matches!(msgs.as_slice(), [Msg::ToggleFullscreen(1)]),
            "{msgs:?}"
        );
    }

    // -----------------------------------------------------------------------------------------
    // Shortcuts
    // -----------------------------------------------------------------------------------------

    #[test]
    fn ctrl_e_flips_eco_and_ctrl_k_opens_the_list_search() {
        let a = DeviceId::lan("cam-1");
        for on in [false, true] {
            let mut st = state_with(&[(&a, "Front")], false);
            st.settings.eco = on;
            let (open, ls, got) = (
                RefCell::new(false),
                RefCell::new(ListState::default()),
                RefCell::new(Vec::new()),
            );
            let mut run = |ui: &mut egui::Ui| {
                let msgs = shortcuts(
                    ui.ctx(),
                    &st,
                    &mut open.borrow_mut(),
                    &mut ls.borrow_mut(),
                    &mut Default::default(),
                    &mut None,
                );
                got.borrow_mut().extend(msgs);
            };
            let d = Driver::default();
            d.settle(&mut run);
            chord(&d, egui::Key::E, &mut run);
            assert!(
                matches!(got.borrow().as_slice(), [Msg::SetEco(next)] if *next == !on),
                "Ctrl+E with eco {on}: {:?}",
                got.borrow()
            );
            got.borrow_mut().clear();
            chord(&d, egui::Key::K, &mut run);
            assert!(*open.borrow(), "Ctrl+K opens the list");
            assert!(ls.borrow().focus_search, "and asks for the search focus");
            assert!(got.borrow().is_empty());
            d.key(egui::Key::E, &mut run);
            assert!(got.borrow().is_empty(), "E alone is not the shortcut");
        }
    }

    #[test]
    fn the_shortcuts_stay_quiet_behind_a_dialog() {
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Front")], false);
        st.dialogs.open = Some(Dialog::About);
        let (open, ls, got) = (
            RefCell::new(false),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = |ui: &mut egui::Ui| {
            let msgs = shortcuts(
                ui.ctx(),
                &st,
                &mut open.borrow_mut(),
                &mut ls.borrow_mut(),
                &mut Default::default(),
                &mut None,
            );
            got.borrow_mut().extend(msgs);
        };
        let d = Driver::default();
        d.settle(&mut run);
        chord(&d, egui::Key::E, &mut run);
        chord(&d, egui::Key::K, &mut run);
        assert!(got.borrow().is_empty());
        assert!(!*open.borrow());
        assert!(!ls.borrow().focus_search);
    }

    /// A key event as the shortcut tests send it.
    fn key_event(
        key: egui::Key,
        modifiers: egui::Modifiers,
        pressed: bool,
        repeat: bool,
    ) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers,
        }
    }

    /// Runs `shortcuts` over one frame per entry of `frames`, on a state whose Eco and Search
    /// chords are `eco` and `search` when given. Returns the messages and how many frames
    /// opened the list and asked it for the search focus. (egui itself marks a key event as a
    /// repeat only when the key is already down, so a repeat has to follow a press.)
    fn shortcut_frames(
        eco: Option<&str>,
        search: Option<&str>,
        frames: Vec<Vec<egui::Event>>,
    ) -> (Vec<Msg>, usize) {
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Front")], false);
        for (id, chord) in [("app.eco", eco), ("view.search", search)] {
            if let Some(chord) = chord {
                st.settings
                    .shortcuts
                    .bindings
                    .insert(id.to_string(), vec![chord.to_string()]);
            }
        }
        let (open, ls, got) = (
            RefCell::new(false),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = |ui: &mut egui::Ui| {
            let msgs = shortcuts(
                ui.ctx(),
                &st,
                &mut open.borrow_mut(),
                &mut ls.borrow_mut(),
                &mut Default::default(),
                &mut None,
            );
            got.borrow_mut().extend(msgs);
        };
        let d = Driver::default();
        d.settle(&mut run);
        let mut searches = 0;
        for events in frames {
            *open.borrow_mut() = false;
            ls.borrow_mut().focus_search = false;
            d.frame(events, &mut run);
            if *open.borrow() && ls.borrow().focus_search {
                searches += 1;
            }
        }
        let msgs = got.take();
        (msgs, searches)
    }

    #[test]
    fn eco_and_search_match_their_chord_exactly_and_ignore_key_repeats() {
        use egui::{Key, Modifiers as M};
        let ctrl = M::COMMAND;
        let ctrl_shift = M::COMMAND | M::SHIFT;
        let down = |key, m| vec![key_event(key, m, true, false)];
        let held = |key, m| vec![key_event(key, m, true, true)];

        // The default chord fires once, however long the key is held.
        let (msgs, _) = shortcut_frames(
            None,
            None,
            vec![down(Key::E, ctrl), held(Key::E, ctrl), held(Key::E, ctrl)],
        );
        assert!(
            matches!(msgs.as_slice(), [Msg::SetEco(_)]),
            "held Ctrl+E flips Eco once: {msgs:?}"
        );
        let (_, searches) = shortcut_frames(
            None,
            None,
            vec![down(Key::K, ctrl), held(Key::K, ctrl), held(Key::K, ctrl)],
        );
        assert_eq!(searches, 1, "held Ctrl+K searches once");

        // An extra Shift makes another chord, which is not bound.
        let (msgs, _) = shortcut_frames(None, None, vec![down(Key::E, ctrl_shift)]);
        assert!(msgs.is_empty(), "Ctrl+Shift+E is not Eco: {msgs:?}");
        let (_, searches) = shortcut_frames(None, None, vec![down(Key::K, ctrl_shift)]);
        assert_eq!(searches, 0, "Ctrl+Shift+K is not Search");

        // A rebound chord replaces the default.
        let (msgs, _) = shortcut_frames(Some("F6"), None, vec![down(Key::F6, M::NONE)]);
        assert!(
            matches!(msgs.as_slice(), [Msg::SetEco(_)]),
            "F6 flips Eco once rebound: {msgs:?}"
        );
        let (msgs, _) = shortcut_frames(Some("F6"), None, vec![down(Key::E, ctrl)]);
        assert!(msgs.is_empty(), "the old Ctrl+E is free: {msgs:?}");
        let (_, searches) = shortcut_frames(None, Some("F7"), vec![down(Key::F7, M::NONE)]);
        assert_eq!(searches, 1, "F7 searches once rebound");
        let (_, searches) = shortcut_frames(None, Some("F7"), vec![down(Key::K, ctrl)]);
        assert_eq!(searches, 0, "the old Ctrl+K is free");
    }

    #[test]
    fn ctrl_e_typed_in_the_search_box_leaves_eco_alone() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, listed, open, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
            RefCell::new(true),
            RefCell::new(Vec::new()),
        );
        let mut list = list_run(&st, &sel, &ls, &listed);
        let mut run = |ui: &mut egui::Ui| {
            let msgs = shortcuts(
                ui.ctx(),
                &st,
                &mut open.borrow_mut(),
                &mut ls.borrow_mut(),
                &mut Default::default(),
                &mut None,
            );
            got.borrow_mut().extend(msgs);
            list(ui);
        };
        let d = Driver::default();
        d.settle(&mut run);
        ls.borrow_mut().focus_search = true;
        d.settle(&mut run);
        assert!(d.focused_rect().is_some(), "the search box has the focus");
        chord(&d, egui::Key::E, &mut run);
        chord(&d, egui::Key::K, &mut run);
        assert!(got.borrow().is_empty(), "{:?}", got.borrow());
        assert!(
            !ls.borrow().focus_search,
            "no new search request while typing"
        );
    }

    #[test]
    fn a_search_request_puts_the_focus_in_the_list_search() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let search = d
            .tab_to(3, &mut run)
            .expect("the search follows the two view toggles");
        let d = Driver::default();
        d.settle(&mut run);
        assert_eq!(d.focused_rect(), None);
        ls.borrow_mut().focus_search = true;
        d.settle(&mut run);
        assert_eq!(d.focused_rect(), Some(search));
        assert!(!ls.borrow().focus_search, "the request is used once");
    }

    // -----------------------------------------------------------------------------------------
    // Idle
    // -----------------------------------------------------------------------------------------

    #[test]
    fn the_idle_shell_asks_for_no_repaint() {
        let (a, b) = two_cameras();
        let st = state_with(&[(&a, "Front door"), (&b, "Back yard")], true);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut rail = rail_run(&st, &got);
        let mut list = list_run(&st, &sel, &ls, &got);
        let mut header = header_run(&st, &got);
        let mut run = |ui: &mut egui::Ui| {
            rail(ui);
            list(ui);
            header(ui);
        };
        let d = Driver::default();
        d.settle(&mut run);
        assert_eq!(
            d.frame(Vec::new(), &mut run),
            Duration::MAX,
            "an idle rail, list and header must not schedule frames"
        );
        assert!(got.borrow().is_empty(), "idle frames send nothing");
    }

    #[test]
    fn the_hover_tint_starts_at_zero_and_stays_within_the_unit_range() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut seen = Vec::new();
        for hovered in [false, true, true, false] {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                seen.push(hover_fade(ui, ui.scope_id(), hovered));
            });
        }
        assert_eq!(seen[0], 0.0, "a row that was never hovered has no tint");
        assert!(seen.iter().all(|v| (0.0..=1.0).contains(v)), "{seen:?}");
    }

    // -----------------------------------------------------------------------------------------
    // UI DNA (docs/reviews/ui-dna-gaps-2026-12.md P0-1, P0-5 to P0-8)
    // -----------------------------------------------------------------------------------------

    /// The galley of every text shape one frame paints.
    fn galleys(
        d: &Driver,
        run: &mut dyn FnMut(&mut egui::Ui),
    ) -> Vec<std::sync::Arc<egui::Galley>> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
            ..egui::RawInput::default()
        };
        d.ctx
            .run_ui(input, run)
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.clone()),
                _ => None,
            })
            .collect()
    }

    /// How many times `text` is painted once the pointer rests on `at`: the label itself, plus
    /// a tooltip when one opens.
    fn painted_on_hover(
        d: &Driver,
        at: egui::Pos2,
        text: &str,
        run: &mut dyn FnMut(&mut egui::Ui),
    ) -> usize {
        hover_texts(d, at, run)
            .iter()
            .filter(|(t, _)| t == text)
            .count()
    }

    /// Every text painted after the pointer rested at `at` long enough to open a tooltip.
    fn hover_texts(
        d: &Driver,
        at: egui::Pos2,
        run: &mut dyn FnMut(&mut egui::Ui),
    ) -> Vec<(String, egui::Rect)> {
        d.ctx.all_styles_mut(|s| s.interaction.tooltip_delay = 0.0);
        for _ in 0..4 {
            d.frame(vec![egui::Event::PointerMoved(at)], run);
        }
        d.texts(run)
    }

    /// The AccessKit nodes one `run` frame hands to a screen reader.
    fn kit_nodes(run: &mut dyn FnMut(&mut egui::Ui)) -> Vec<egui::accesskit::Node> {
        let d = Driver::default();
        d.ctx.enable_accesskit();
        let mut nodes = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                ..egui::RawInput::default()
            };
            let mut out = d.ctx.run_ui(input, &mut *run);
            out.textures_delta.clear();
            nodes = out
                .platform_output
                .accesskit_update
                .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
                .unwrap_or_default();
        }
        nodes
    }

    #[test]
    fn the_layout_switch_is_a_radio_group_of_four_buttons_each_at_least_28_px_tall() {
        use egui::accesskit::{Role, Toggled};
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, "Front")], false);
        let nodes = kit_nodes(&mut |ui| {
            let _ = layout_switch(ui, &st);
        });
        let groups = nodes
            .iter()
            .filter(|n| n.role() == Role::RadioGroup)
            .count();
        assert_eq!(groups, 1, "the four segments are one radio group");
        let radios: Vec<_> = nodes
            .iter()
            .filter(|n| n.role() == Role::RadioButton)
            .collect();
        assert_eq!(radios.len(), 4, "one radio button per layout");
        for n in &radios {
            let b = n.bounds().expect("a radio button has bounds");
            assert!(b.y1 - b.y0 >= 28.0, "hit target {} px tall", b.y1 - b.y0);
            assert!(b.x1 - b.x0 >= 28.0, "hit target {} px wide", b.x1 - b.x0);
        }
        let chosen = radios
            .iter()
            .filter(|n| n.toggled() == Some(Toggled::True))
            .count();
        assert_eq!(chosen, 1, "exactly one layout is selected");
        assert!(
            !nodes
                .iter()
                .any(|n| n.role() == Role::Button && n.label() == Some(&*i18n::grid_layout(4))),
            "no segment is announced as a plain button"
        );
    }

    #[test]
    fn the_layout_switch_spacing_comes_from_the_space_tokens() {
        assert_eq!(SWITCH_PAD, space::XXS);
        assert_eq!(SWITCH_GAP, space::XXS);
        const { assert!(SWITCH_H - 2.0 * SWITCH_PAD >= 28.0) };
    }

    #[test]
    fn a_group_header_keeps_the_name_as_typed_with_no_letter_spacing() {
        let (st, _) = grouped_state();
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let all = galleys(&d, &mut run);
        let name = all
            .iter()
            .find(|g| g.job.text == "Trong nhà")
            .unwrap_or_else(|| panic!("the name is not upper-cased"));
        assert!(
            name.job
                .sections
                .iter()
                .all(|s| s.format.extra_letter_spacing == 0.0),
            "no letter spacing on the name"
        );
        assert!(
            !all.iter().any(|g| g.job.text == "TRONG NHÀ"),
            "no capitals"
        );
    }

    #[test]
    fn a_cut_group_name_shows_in_full_on_hover() {
        let long = "Khu vực phía sau nhà kho và bãi đậu xe của công ty";
        let a = DeviceId::lan("cam-1");
        let mut st = state_with(&[(&a, "Alpha")], false);
        st.groups.insert(a, long.into());
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let at = d
            .texts(&mut run)
            .into_iter()
            .find(|(t, _)| t == long)
            .map(|(_, r)| r.left_center() + egui::vec2(8.0, 0.0))
            .expect("the group name is painted");
        assert!(
            galleys(&d, &mut run)
                .iter()
                .any(|g| g.job.text == long && g.elided),
            "the name is cut to the row"
        );
        assert!(
            painted_on_hover(&d, at, long, &mut run) >= 2,
            "the whole name opens in a tooltip"
        );
    }

    #[test]
    fn a_cut_camera_name_shows_in_full_on_hover() {
        let long = "Front garden camera with the very long name that cannot fit";
        let a = DeviceId::lan("cam-1");
        let st = state_with(&[(&a, long)], false);
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut run = list_run(&st, &sel, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let at = d
            .texts(&mut run)
            .into_iter()
            .find(|(t, _)| t == long)
            .map(|(_, r)| r.left_center() + egui::vec2(8.0, 0.0))
            .expect("the camera name is painted");
        let tip = format!(
            "{long}
"
        );
        assert!(
            hover_texts(&d, at, &mut run)
                .iter()
                .any(|(t, _)| t.starts_with(&tip)),
            "the whole name opens the tooltip, above the source"
        );
    }

    #[test]
    fn a_short_camera_name_adds_no_name_to_its_tooltip() {
        assert_eq!(with_full_name("Front", false, "LAN".into()), "LAN");
        assert_eq!(
            with_full_name("Front gate", true, "LAN".into()),
            "Front gate\nLAN"
        );
    }

    #[test]
    fn a_side_action_cuts_a_long_label_to_its_row_and_shows_it_in_full_on_hover() {
        let long = "Accounts and bridges with a label far too long for the narrow list";
        let rect =
            egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(size::LIST_W / 2.0, 80.0));
        let mut run = |ui: &mut egui::Ui| {
            in_rect(ui, rect, |ui| {
                let _ = side_action(ui, Icon::Link, long);
            });
        };
        let d = Driver::default();
        d.settle(&mut run);
        let painted = d.texts(&mut run);
        let (_, label) = painted
            .iter()
            .find(|(t, _)| t == long)
            .expect("the label is painted");
        assert!(
            label.right() <= rect.right() + 0.5,
            "the label stays inside its row: {label:?} vs {rect:?}"
        );
        let at = label.left_center() + egui::vec2(8.0, 0.0);
        assert!(
            painted_on_hover(&d, at, long, &mut run) >= 2,
            "the whole label opens in a tooltip"
        );
    }

    #[test]
    fn the_unread_badge_text_is_on_the_caption_size_and_fits_its_disc() {
        for n in [3usize, 42, 150] {
            let d = Driver::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                ..egui::RawInput::default()
            };
            let mut out = d.ctx.run_ui(input, |ui| {
                paint_badge(ui.painter(), egui::pos2(100.0, 100.0), 8.0, n);
            });
            out.textures_delta.clear();
            let label = badge_text(n);
            let mut text = None;
            let mut disc = None;
            for c in &out.shapes {
                match &c.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        text = Some((
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                            t.galley.job.sections[0].format.font_id.clone(),
                        ));
                    }
                    s => disc = disc.or(Some(s.visual_bounding_rect())),
                }
            }
            let (text, font) = text.expect("the count is painted");
            assert_eq!(font, theme::font(text::CAPTION), "no raw 10 px font");
            let disc = disc.expect("the red disc is painted");
            assert!(
                disc.contains_rect(text.shrink(0.5)),
                "the {label:?} fits its disc: {text:?} vs {disc:?}"
            );
        }
    }

    #[test]
    fn the_page_headings_are_semibold_not_just_strong() {
        let (st, _) = grouped_state();
        let (sel, ls, got) = (
            RefCell::new(None),
            RefCell::new(ListState::default()),
            RefCell::new(Vec::new()),
        );
        let mut list = list_run(&st, &sel, &ls, &got);
        let mut head = header_run(&st, &got);
        let d = Driver::default();
        d.settle(&mut list);
        d.settle(&mut head);
        let want = theme::font_semibold(text::HEADING);
        for (title, all) in [
            (i18n::t(Key::ListTitle), galleys(&d, &mut list)),
            (i18n::content_title(), galleys(&d, &mut head)),
        ] {
            let g = all
                .iter()
                .find(|g| g.job.text == title)
                .unwrap_or_else(|| panic!("no {title:?} heading"));
            assert_eq!(g.job.sections[0].format.font_id, want, "{title:?}");
        }
    }

    // --- Providers on the rail, list filter and card view (ADR-0058) ------------------------

    use super::super::side_bridges::{LinkStatus, SideKey};
    use crate::state::AccountOp;
    use camdeck_config::model::ListMode;

    fn side_rows() -> Vec<SideBridge> {
        vec![
            SideBridge {
                key: SideKey::Lan,
                name: "LAN / ONVIF".into(),
                status: LinkStatus::Connected,
                cameras: 1,
                alerts: 0,
                accounts: Vec::new(),
            },
            SideBridge {
                key: SideKey::Bridge("ezviz".into()),
                name: "EZVIZ".into(),
                status: LinkStatus::Connected,
                cameras: 1,
                alerts: 2,
                accounts: vec!["acc".into()],
            },
        ]
    }

    fn list_run_bridges<'a>(
        st: &'a AppState,
        bridges: &'a [SideBridge],
        ls: &'a RefCell<ListState>,
        got: &'a RefCell<Vec<Msg>>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        let sel = RefCell::new(None);
        move |ui| {
            let (mut sel, mut ls) = (sel.borrow_mut(), ls.borrow_mut());
            let msgs = in_rect(ui, list_rect(), |ui| {
                list(
                    ui,
                    st,
                    &NoTiles,
                    &HashSet::new(),
                    &mut sel,
                    &mut ls,
                    bridges,
                    &|_| None,
                )
            });
            got.borrow_mut().extend(msgs);
        }
    }

    fn rail_run_bridges<'a>(
        st: &'a AppState,
        bridges: &'a [SideBridge],
        open: &'a std::cell::Cell<bool>,
        filter: &'a RefCell<Option<SideKey>>,
        got: &'a RefCell<Vec<Msg>>,
    ) -> impl FnMut(&mut egui::Ui) + 'a {
        move |ui| {
            let mut flag = open.get();
            let mut f = filter.borrow_mut();
            let msgs = in_rect(ui, rail_rect(), |ui| {
                rail(ui, st, &NoTiles, bridges, &mut flag, &mut f, &mut false)
            });
            open.set(flag);
            got.borrow_mut().extend(msgs);
        }
    }

    /// Presses Shift+F10 on whatever has the focus, then lets the menu settle.
    fn shift_f10(d: &Driver, run: &mut dyn FnMut(&mut egui::Ui)) {
        for pressed in [true, false] {
            let key = egui::Event::Key {
                key: egui::Key::F10,
                physical_key: Some(egui::Key::F10),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            };
            // egui reads the held modifiers only from ModifiersChanged events.
            let events = if pressed {
                vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT), key]
            } else {
                vec![key, egui::Event::ModifiersChanged(egui::Modifiers::NONE)]
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                events,
                ..egui::RawInput::default()
            };
            let mut out = d.ctx.run_ui(input, &mut *run);
            out.textures_delta.clear();
        }
        d.settle(run);
    }

    fn two_cams_state() -> AppState {
        let (a, b) = two_cameras();
        state_with(&[(&a, "Front door"), (&b, "Back yard")], false)
    }

    #[test]
    fn reconnect_on_lan_retries_only_the_cameras_that_are_down() {
        use super::super::side_bridges::reconnect_msgs;
        let (a, b) = two_cameras();
        let c = DeviceId::lan("cam-3");
        let mut st = state_with(&[(&a, "Front"), (&b, "Back"), (&c, "Side")], false);
        // Never opened: nothing to reconnect.
        assert!(reconnect_msgs(&st, &NoTiles, &SideKey::Lan).is_empty());
        // The device dropped off, the user closed one, and paused the third.
        st.tiles
            .insert(a.clone(), tile_view(StateKind::DeviceOffline));
        st.tiles.insert(b.clone(), tile_view(StateKind::Closed));
        st.tiles.insert(c.clone(), tile_view(StateKind::Paused));
        let msgs = reconnect_msgs(&st, &NoTiles, &SideKey::Lan);
        assert!(
            matches!(msgs.as_slice(), [Msg::Retry(id)] if *id == a),
            "{msgs:?}"
        );
        // A failed sign-in is down too.
        st.tiles.insert(c.clone(), tile_view(StateKind::AuthFailed));
        let msgs = reconnect_msgs(&st, &NoTiles, &SideKey::Lan);
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::Retry(id) if *id == b)),
            "a closed tile is never reopened: {msgs:?}"
        );
        let msgs = reconnect_msgs(&st, &NoTiles, &SideKey::Bridge("imou".into()));
        assert!(matches!(msgs.as_slice(), [Msg::BridgeRetry(id)] if id == "imou"));
    }

    #[test]
    fn collect_lists_lan_then_each_enabled_bridge_with_its_cameras() {
        use super::super::side_bridges::{BridgeInfo, collect};
        use camdeck_bridge::host::supervisor::BridgeState;
        use camdeck_config::model::{AccountMeta, BridgeConfig};
        let (a, b) = two_cameras();
        let mut st = state_with(&[(&a, "Front door"), (&b, "Back yard")], false);
        st.cameras[1].provider = ProviderId::bridge("ezviz");
        st.settings.bridges.insert(
            "ezviz".into(),
            BridgeConfig {
                enabled: true,
                accounts: vec![AccountMeta {
                    account_id: "acc".into(),
                    display_name: None,
                    credential_refs: Vec::new(),
                }],
            },
        );
        st.settings.bridges.insert(
            "imou".into(),
            BridgeConfig {
                enabled: true,
                accounts: Vec::new(),
            },
        );
        // Enabled but its program is gone.
        st.settings.bridges.insert(
            "tapo".into(),
            BridgeConfig {
                enabled: true,
                accounts: Vec::new(),
            },
        );
        st.settings.bridges.insert(
            "off".into(),
            BridgeConfig {
                enabled: false,
                accounts: Vec::new(),
            },
        );
        let info = vec![
            BridgeInfo {
                id: "ezviz".into(),
                name: "EZVIZ".into(),
                needs_account: true,
            },
            BridgeInfo {
                id: "imou".into(),
                name: "Imou".into(),
                needs_account: true,
            },
        ];
        let lookup = |id: &str| (id == "ezviz").then_some(BridgeState::Running);
        let got = collect(&st, &NoTiles, &lookup, &info);
        let keys: Vec<_> = got
            .iter()
            .map(|b| (b.name.as_str(), b.status, b.cameras))
            .collect();
        assert_eq!(
            keys,
            vec![
                // No LAN camera ever opened: idle, not an error.
                (i18n::t(Key::SideLanName), LinkStatus::Idle, 1),
                ("EZVIZ", LinkStatus::Connected, 1),
                ("Imou", LinkStatus::SignedOut, 0),
                ("Tapo", LinkStatus::NotInstalled, 0),
            ]
        );
    }

    /// Front door on LAN, Back yard on EZVIZ.
    fn mixed_state() -> AppState {
        let mut st = two_cams_state();
        st.cameras[1].provider = ProviderId::bridge("ezviz");
        st
    }

    fn find_text(texts: &[(String, egui::Rect)], want: &str) -> egui::Rect {
        texts
            .iter()
            .find(|(t, _)| t == want)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("no {want:?} in {texts:?}"))
    }

    #[test]
    fn each_provider_is_a_rail_button_whether_the_sidebar_is_open_or_folded() {
        use egui::accesskit::Role;
        let st = mixed_state();
        let rows = side_rows();
        let got = RefCell::new(Vec::new());
        let filter = RefCell::new(None);
        for open in [true, false] {
            let open = std::cell::Cell::new(open);
            let nodes = kit_nodes(&mut rail_run_bridges(&st, &rows, &open, &filter, &got));
            let named = |want: &str| {
                nodes
                    .iter()
                    .any(|n| n.role() == Role::Button && n.label() == Some(want))
            };
            for b in &rows {
                assert!(named(&b.a11y()), "no rail button {:?}", b.a11y());
            }
            assert!(named(i18n::t(Key::SideAllCameras)), "no All cameras");
        }
        if i18n::current() == i18n::Lang::En {
            assert_eq!(
                rows[1].a11y(),
                "EZVIZ, Connected, 1 camera, 2 unread alerts"
            );
        }
    }

    #[test]
    fn the_list_no_longer_carries_provider_rows() {
        use egui::accesskit::Role;
        let st = mixed_state();
        let rows = side_rows();
        let ls = RefCell::new(ListState::default());
        let got = RefCell::new(Vec::new());
        let nodes = kit_nodes(&mut list_run_bridges(&st, &rows, &ls, &got));
        for b in &rows {
            let want = b.a11y();
            assert!(
                !nodes
                    .iter()
                    .any(|n| n.role() == Role::Button && n.label() == Some(want.as_str())),
                "provider row {want:?} still in the list"
            );
        }
    }

    #[test]
    fn a_rail_provider_click_filters_the_list_and_a_second_click_or_all_clears_it() {
        let st = mixed_state();
        let rows = side_rows();
        let got = RefCell::new(Vec::new());
        let filter = RefCell::new(None);
        let open = std::cell::Cell::new(false);
        let mut run = rail_run_bridges(&st, &rows, &open, &filter, &got);
        let d = Driver::default();
        d.settle(&mut run);
        // toggle, grid, add, (story,) All, LAN, EZVIZ, settings, about: top to bottom.
        let stops = d.tab_walk(&mut run, 16);
        assert_eq!(stops.len(), 8 + STORY, "{stops:?}");
        assert!(
            stops.windows(2).all(|w| w[0].top() < w[1].top()),
            "{stops:?}"
        );
        let (all, ezviz) = (stops[3 + STORY], stops[5 + STORY]);
        d.click(ezviz.center(), &mut run);
        assert_eq!(*filter.borrow(), Some(SideKey::Bridge("ezviz".into())));
        assert!(open.get(), "filtering opens the folded sidebar");
        d.click(ezviz.center(), &mut run);
        assert_eq!(*filter.borrow(), None, "a second click clears the filter");
        d.click(ezviz.center(), &mut run);
        d.click(all.center(), &mut run);
        assert_eq!(*filter.borrow(), None, "All cameras clears the filter");
    }

    #[test]
    fn the_rail_marks_the_filtered_provider_selected_for_screen_readers() {
        use egui::accesskit::Role;
        let st = mixed_state();
        let rows = side_rows();
        let got = RefCell::new(Vec::new());
        let filter = RefCell::new(Some(SideKey::Bridge("ezviz".into())));
        let open = std::cell::Cell::new(true);
        let nodes = kit_nodes(&mut rail_run_bridges(&st, &rows, &open, &filter, &got));
        let selected = |want: &str| {
            nodes
                .iter()
                .find(|n| n.role() == Role::Button && n.label() == Some(want))
                .map(|n| n.toggled() == Some(egui::accesskit::Toggled::True))
        };
        assert_eq!(selected(&rows[1].a11y()), Some(true));
        assert_eq!(selected(&rows[0].a11y()), Some(false));
        assert_eq!(selected(i18n::t(Key::SideAllCameras)), Some(false));
    }

    #[test]
    fn a_filtered_list_shows_only_that_provider_and_show_all_clears_it() {
        let st = mixed_state();
        let rows = side_rows();
        let ls = RefCell::new(ListState {
            filter: Some(SideKey::Bridge("ezviz".into())),
            ..ListState::default()
        });
        let got = RefCell::new(Vec::new());
        let mut run = list_run_bridges(&st, &rows, &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        let texts = d.texts(&mut run);
        assert!(texts.iter().any(|(t, _)| t == "Back yard"), "{texts:?}");
        assert!(!texts.iter().any(|(t, _)| t == "Front door"), "{texts:?}");
        find_text(&texts, &i18n::side_filter_showing("EZVIZ"));
        let clear = find_text(&texts, i18n::t(Key::SideFilterClear));
        d.click(clear.center(), &mut run);
        assert_eq!(ls.borrow().filter, None);
        d.settle(&mut run);
        let texts = d.texts(&mut run);
        assert!(texts.iter().any(|(t, _)| t == "Front door"), "{texts:?}");
    }

    #[test]
    fn prune_filter_drops_a_provider_that_left_the_rail() {
        let rows = side_rows();
        let mut f = Some(SideKey::Bridge("imou".into()));
        prune_filter(&mut f, &rows);
        assert_eq!(f, None);
        let mut f = Some(SideKey::Bridge("ezviz".into()));
        prune_filter(&mut f, &rows);
        assert_eq!(f, Some(SideKey::Bridge("ezviz".into())));
    }

    #[test]
    fn shift_f10_on_a_rail_provider_offers_reconnect_settings_and_a_confirmed_sign_out() {
        let st = mixed_state();
        let rows = side_rows();
        let got = RefCell::new(Vec::new());
        let filter = RefCell::new(None);
        let open = std::cell::Cell::new(true);
        let mut run = rail_run_bridges(&st, &rows, &open, &filter, &got);
        let d = Driver::default();
        d.settle(&mut run);
        d.tab_to(6 + STORY, &mut run)
            .expect("the EZVIZ button has the focus");
        shift_f10(&d, &mut run);
        let texts = d.texts(&mut run);
        let reconnect = find_text(&texts, i18n::t(Key::SideBridgeReconnect));
        let settings = find_text(&texts, i18n::t(Key::SideBridgeOpenSettings));
        let sign_out = find_text(&texts, i18n::t(Key::BridgeSignOut));
        assert!(reconnect.top() < settings.top() && settings.top() < sign_out.top());

        // Sign out only asks first.
        got.borrow_mut().clear();
        d.click(sign_out.center(), &mut run);
        d.settle(&mut run);
        assert!(
            !got.borrow()
                .iter()
                .any(|m| matches!(m, Msg::BridgeAccount(..))),
            "signed out without asking"
        );
        let texts = d.texts(&mut run);
        let yes = find_text(&texts, &i18n::side_bridge_sign_out_confirm("EZVIZ"));
        find_text(&texts, i18n::t(Key::Cancel));
        d.click(yes.center(), &mut run);
        let msgs = std::mem::take(&mut *got.borrow_mut());
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::BridgeAccount(b, a, AccountOp::Logout) if b == "ezviz" && a == "acc"
            )),
            "{msgs:?}"
        );
    }

    #[test]
    fn cancel_in_the_sign_out_confirm_keeps_the_account() {
        let st = mixed_state();
        let rows = side_rows();
        let got = RefCell::new(Vec::new());
        let filter = RefCell::new(None);
        let open = std::cell::Cell::new(true);
        let mut run = rail_run_bridges(&st, &rows, &open, &filter, &got);
        let d = Driver::default();
        d.settle(&mut run);
        d.tab_to(6 + STORY, &mut run);
        shift_f10(&d, &mut run);
        let sign_out = find_text(&d.texts(&mut run), i18n::t(Key::BridgeSignOut));
        d.click(sign_out.center(), &mut run);
        d.settle(&mut run);
        let cancel = find_text(&d.texts(&mut run), i18n::t(Key::Cancel));
        got.borrow_mut().clear();
        d.click(cancel.center(), &mut run);
        d.settle(&mut run);
        assert!(
            !got.borrow()
                .iter()
                .any(|m| matches!(m, Msg::BridgeAccount(..))),
            "{:?}",
            got.borrow()
        );
    }

    fn many_bridges(n: usize) -> Vec<SideBridge> {
        (0..n)
            .map(|i| SideBridge {
                key: SideKey::Bridge(format!("b{i}")),
                name: format!("Bridge {i}"),
                status: LinkStatus::Connected,
                cameras: 0,
                alerts: 0,
                accounts: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn a_rail_with_many_providers_keeps_settings_and_about_and_folds_the_rest_into_more() {
        use egui::accesskit::Role;
        let st = two_cams_state();
        let rows = many_bridges(12);
        let open = std::cell::Cell::new(false);
        let filter = RefCell::new(None);
        let rect = egui::Rect::from_min_size(rail_rect().min, egui::vec2(size::RAIL_W, 460.0));
        let mut run = |ui: &mut egui::Ui| {
            let mut flag = open.get();
            let mut f = filter.borrow_mut();
            in_rect(ui, rect, |ui| {
                rail(ui, &st, &NoTiles, &rows, &mut flag, &mut f, &mut false)
            });
            open.set(flag);
        };
        let nodes = kit_nodes(&mut run);
        let named = |want: &str| {
            nodes
                .iter()
                .any(|n| n.role() == Role::Button && n.label() == Some(want))
        };
        assert!(named(i18n::settings()), "no Settings button");
        let shown = rows.iter().filter(|b| named(&b.a11y())).count();
        assert!(shown < rows.len(), "every provider drawn: {shown}");
        let (_, more) = i18n::side_bridges_more(rows.len() - shown);
        assert!(named(&more), "no {more:?} button");

        let d = Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 24);
        // toggle, grid, add, (story,) All, the providers that fit, +N, settings, about.
        assert_eq!(stops.len(), 4 + STORY + shown + 3, "{stops:?}");
        for r in &stops {
            assert!(r.bottom() <= rect.bottom() + 0.5, "{r:?} below {rect:?}");
        }
        // +N lists the rest; picking one filters to it.
        d.click(stops[4 + STORY + shown].center(), &mut run);
        d.settle(&mut run);
        // The first provider that did not fit is the menu's first row.
        let last = &rows[shown];
        let label = format!("{} · {}", last.name, last.status.label());
        let item = find_text(&d.texts(&mut run), &label);
        d.click(item.center(), &mut run);
        assert_eq!(*filter.borrow(), Some(last.key.clone()));
        assert!(open.get(), "filtering opens the sidebar");
    }

    #[test]
    fn the_list_header_switches_between_list_and_card_view() {
        use egui::accesskit::Role;
        let mut st = two_cams_state();
        let ls = RefCell::new(ListState::default());
        let got = RefCell::new(Vec::new());
        let nodes = kit_nodes(&mut list_run_bridges(&st, &[], &ls, &got));
        let toggle = |nodes: &[egui::accesskit::Node], want: &str| {
            nodes
                .iter()
                .find(|n| n.role() == Role::Button && n.label() == Some(want))
                .map(|n| n.toggled() == Some(egui::accesskit::Toggled::True))
        };
        let (list_k, cards_k) = (i18n::t(Key::ListViewList), i18n::t(Key::ListViewCards));
        assert_eq!(toggle(&nodes, list_k), Some(true));
        assert_eq!(toggle(&nodes, cards_k), Some(false));

        // Tab meets List view, then Card view, then the search box; Enter switches.
        let msgs = enter_on(2, &mut list_run_bridges(&st, &[], &ls, &got), &got);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::SetListMode(ListMode::Cards))),
            "{msgs:?}"
        );
        // The view already on sends nothing.
        let msgs = enter_on(1, &mut list_run_bridges(&st, &[], &ls, &got), &got);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::SetListMode(_))),
            "{msgs:?}"
        );

        st.settings.list_mode = ListMode::Cards;
        let nodes = kit_nodes(&mut list_run_bridges(&st, &[], &ls, &got));
        assert_eq!(toggle(&nodes, cards_k), Some(true));
        assert_eq!(toggle(&nodes, list_k), Some(false));
    }

    #[test]
    fn card_view_keeps_selection_groups_and_the_context_menu() {
        use egui::accesskit::Role;
        let mut st = two_cams_state();
        st.settings.list_mode = ListMode::Cards;
        let ls = RefCell::new(ListState::default());
        let got = RefCell::new(Vec::new());
        let nodes = kit_nodes(&mut list_run_bridges(&st, &[], &ls, &got));
        let cards: Vec<_> = nodes
            .iter()
            .filter(|n| n.role() == Role::ListItem)
            .filter_map(|n| n.label())
            .collect();
        assert_eq!(cards.len(), 2, "{cards:?}");
        assert!(
            cards.iter().any(|l| l.starts_with("Front door, ")),
            "{cards:?}"
        );

        // Shift+F10 on a focused card offers Set group, as on a row.
        let mut run = list_run_bridges(&st, &[], &ls, &got);
        let d = Driver::default();
        d.settle(&mut run);
        // List view, Card view, search, Area map, then the first card.
        let card = d.tab_to(5, &mut run).expect("a card has the focus");
        assert!(
            card.height() > ROW_H,
            "a card is taller than a row: {card:?}"
        );
        got.borrow_mut().clear();
        shift_f10(&d, &mut run);
        assert!(
            got.borrow()
                .iter()
                .any(|m| matches!(m, Msg::OpenCameraGroup(_))),
            "{:?}",
            got.borrow()
        );
        // Search still filters the cards.
        ls.borrow_mut().query = "back".into();
        let nodes = kit_nodes(&mut list_run_bridges(&st, &[], &ls, &got));
        let cards = nodes.iter().filter(|n| n.role() == Role::ListItem).count();
        assert_eq!(cards, 1);
    }

    #[test]
    fn list_entries_groups_by_area_preserves_order_and_folds_by_area_id() {
        use camdeck_config::areas::Area;

        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let c = DeviceId::lan("c");
        let d = DeviceId::lan("d");
        let mut st = state_with(
            &[
                (&a, "Porch"),
                (&b, "Garden 1"),
                (&c, "Garden 2"),
                (&d, "Front Gate"),
            ],
            false,
        );
        // Legacy group is ignored once areas exist.
        st.groups.insert(a.clone(), "Legacy".into());
        st.settings.areas = vec![
            Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                // Explicit area camera order differs from config order (c before b).
                cameras: vec![c.clone(), b.clone()],
                map_rect: None,
            },
            Area {
                id: "area:front".into(),
                name: "Front".into(),
                cameras: vec![d.clone()],
                map_rect: None,
            },
            Area {
                id: "area:empty".into(),
                name: "Empty".into(),
                cameras: vec![],
                map_rect: None,
            },
        ];
        let cams = vec![a.clone(), b.clone(), c.clone(), d.clone()];
        let area_hdr = |key: &str, name: &str, count, open| ListEntry::Group {
            key: key.into(),
            name: name.into(),
            count,
            open,
        };

        assert_eq!(
            list_entries(&st, &cams, "", &HashSet::new()),
            vec![
                ListEntry::Camera(a.clone()),
                area_hdr("area:garden", "Garden", 2, true),
                ListEntry::Camera(c.clone()),
                ListEntry::Camera(b.clone()),
                area_hdr("area:front", "Front", 1, true),
                ListEntry::Camera(d.clone()),
            ]
        );

        // Collapse state is keyed by area.id and survives renaming the area.
        let folded: HashSet<String> = ["area:garden".to_owned()].into();
        st.settings.areas[0].name = "Backyard".into();
        assert_eq!(
            list_entries(&st, &cams, "", &folded),
            vec![
                ListEntry::Camera(a.clone()),
                area_hdr("area:garden", "Backyard", 2, false),
                area_hdr("area:front", "Front", 1, true),
                ListEntry::Camera(d.clone()),
            ]
        );

        // Search expands folded areas and shows only matching cameras and counts.
        assert_eq!(
            list_entries(&st, &cams, "garden 2", &folded),
            vec![
                area_hdr("area:garden", "Backyard", 1, true),
                ListEntry::Camera(c.clone()),
            ]
        );

        // Filtering visible cameras (for example via provider filter) omits areas with no visible
        // cameras.
        let only_front = vec![d.clone()];
        assert_eq!(
            list_entries(&st, &only_front, "", &HashSet::new()),
            vec![
                area_hdr("area:front", "Front", 1, true),
                ListEntry::Camera(d),
            ]
        );
    }
}
