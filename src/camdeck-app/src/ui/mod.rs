//! Owner: T20a (entry point), then T21; V2 UI layout. egui UI: `ui::draw` and the screens.
//!
//! Layout A: a slim toolbar on top, a collapsible camera list on the left, the grid in the
//! centre, toasts bottom-right and dialogs centred. See `docs/design/ui-redesign.md`.

pub mod add_camera;
pub mod bridges;
pub mod grid;
pub mod icons;
pub mod import;
pub mod playback;
pub mod ptz;
pub mod settings;
pub mod snapshot;
pub mod theme;
pub mod tile;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Align2, Color32, Layout, RichText, Sense, Stroke};

use camdeck_bridge::proto::methods::LoginStep;
use camdeck_config::model::{Grid, Layout as GridLayout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{SecretStore, SecretString};
use camdeck_core::traits::Discovery;
use camdeck_media::path::TileView;

use crate::i18n;
use crate::state::{AppState, BannerKind, Dialog, Msg};
use icons::Icon;
use theme::{color, radius, size, space, text};

/// Services provided by the composition root to the dialog screens.
pub struct DialogContext<'a> {
    pub data_dir: &'a DataDir,
    pub store: &'a Arc<dyn SecretStore>,
    pub discovery: Option<&'a Arc<dyn Discovery>>,
    pub runtime_handle: &'a tokio::runtime::Handle,
    pub bridges_root: &'a Path,
    pub bridge_states: &'a bridges::StateLookup,
    pub login_steps: &'a Arc<Mutex<HashMap<String, LoginStep>>>,
}

/// What the UI reads from the running tiles. Implemented by the composition root.
pub trait TileSource {
    fn view(&self, id: &DeviceId) -> Option<TileView>;
    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame>;
    fn set_visible(&self, id: &DeviceId, visible: bool);
    fn set_target(&self, id: &DeviceId, size: TileSize);
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities>;
    /// The last capability probe of the device failed before it could detect PTZ.
    fn ptz_probe_failed(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The PTZ of this LAN tile goes to the matching cloud device.
    fn ptz_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The vendor serial of a LAN camera or cloud device, once known.
    fn serial(&self, _id: &DeviceId) -> Option<String> {
        None
    }
    /// The devices of the running bridges and the LAN cameras, for the bridges dialog.
    fn cloud(&self) -> bridges::CloudSnapshot {
        bridges::CloudSnapshot::default()
    }
    /// Current state of the playback tile, if one is running.
    fn playback_view(&self) -> Option<TileView> {
        None
    }
    /// Next decoded frame of the playback tile, if ready.
    fn take_playback_frame(&self) -> Option<DecodedFrame> {
        None
    }
    /// Physical pixel size of the playback video viewport.
    fn set_playback_target(&self, _size: TileSize) {}
    /// Playback of this LAN camera goes through its matching cloud device.
    fn playback_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
}

/// Gap between tiles, in points.
pub(crate) const GAP: f32 = size::TILE_GAP;

const GRIDS: [(Grid, u8); 4] = [(Grid::G1, 1), (Grid::G4, 4), (Grid::G9, 9), (Grid::G16, 16)];

/// Side of the icon buttons in a tile's hover bar.
const TILE_ACTION: f32 = 26.0;

/// The filled accent button: one per surface, for the main action.
pub(crate) fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(color::ON_ACCENT).strong())
        .fill(color::ACCENT_FILL)
        .stroke(Stroke::NONE)
        .corner_radius(radius::MD)
        .min_size(egui::vec2(0.0, size::ICON_BUTTON))
}

/// Draws one frame of the UI and returns the user's messages.
pub fn draw(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    tiles: &dyn TileSource,
    dialogs: &DialogContext<'_>,
) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    let mut msgs = Vec::new();
    let hidden = grid::hidden_bridge_cameras(state, tiles);

    egui::Panel::top("camdeck.toolbar")
        .exact_size(size::TOOLBAR_H)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(color::BG_PANEL)
                .stroke(Stroke::new(1.0, color::BORDER))
                .inner_margin(egui::Margin::symmetric(space::SM as i8, 0)),
        )
        .show(ui, |ui| msgs.extend(toolbar(ui, state)));

    if sidebar_open(&ctx) {
        egui::Panel::left("camdeck.sidebar")
            .exact_size(size::SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(color::BG_PANEL)
                    .stroke(Stroke::new(1.0, color::BORDER))
                    .inner_margin(egui::Margin::same(space::SM as i8)),
            )
            .show(ui, |ui| msgs.extend(sidebar(ui, state, &hidden)));
    }

    msgs.extend(dialog(&ctx, state, tiles, dialogs));
    msgs.extend(toasts(&ctx, state));

    egui::CentralPanel::no_frame()
        .frame(
            egui::Frame::new()
                .fill(color::BG_APP)
                .inner_margin(egui::Margin::same(GAP as i8)),
        )
        .show(ui, |ui| {
            if let Some(pb) = &state.playback {
                for cam in &state.cameras {
                    tiles.set_visible(&cam.id, false);
                }
                ctx.data_mut(|d| d.insert_temp(was_playback_id(), true));
                msgs.extend(playback::show(ui, frame, state, pb, tiles));
                return;
            }
            let returning = ctx
                .data(|d| d.get_temp::<bool>(was_playback_id()))
                .unwrap_or(false);
            if returning {
                ctx.data_mut(|d| d.insert_temp(was_playback_id(), false));
                let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
                let vis = grid::visibility(&state.layout, state.page, state.fullscreen, minimized);
                for cam in &state.cameras {
                    let v = vis.get(&cam.id).copied().unwrap_or(false) && !hidden.contains(&cam.id);
                    tiles.set_visible(&cam.id, v);
                }
            }
            if state.cameras.is_empty() {
                msgs.extend(empty_state(ui));
                return;
            }
            let mut overlay = |ui: &mut egui::Ui,
                               id: &DeviceId,
                               tile: &grid::OverlayCtx,
                               caps: Option<&Capabilities>| {
                let mut out = Vec::new();
                if tile.hovered {
                    out.extend(tile_actions(ui, state, id, tile));
                }
                out.extend(ptz::show(ui, state, id, caps, tile));
                out
            };
            msgs.extend(grid::show_with(ui, frame, state, tiles, &mut overlay));
        });
    msgs
}

fn was_playback_id() -> egui::Id {
    egui::Id::unique("camdeck.was_playback")
}

/// Playback, snapshot and fullscreen, top-right of a hovered tile, inside its name bar.
fn tile_actions(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    tile: &grid::OverlayCtx,
) -> Vec<Msg> {
    let mut out = Vec::new();
    let bar = egui::Rect::from_min_max(
        egui::pos2(tile.rect.right() - 102.0, tile.rect.top()),
        egui::pos2(tile.rect.right(), tile.rect.top() + size::TILE_BAR_H),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(bar.shrink2(egui::vec2(space::XS, 2.0)))
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let full = state.fullscreen == Some(tile.slot);
            let (icon, tip) = if full {
                (Icon::ExitFullscreen, i18n::exit_fullscreen())
            } else {
                (Icon::Fullscreen, i18n::fullscreen())
            };
            if icons::button_sized(ui, icon, tip, true, false, TILE_ACTION).clicked() {
                out.push(Msg::ToggleFullscreen(tile.slot));
            }
            out.extend(snapshot::show_sized(ui, state, id, TILE_ACTION));
            if icons::button_sized(
                ui,
                Icon::Playback,
                i18n::playback(),
                true,
                false,
                TILE_ACTION,
            )
            .clicked()
            {
                let (day, day_start_unix) = playback::today_local();
                out.push(Msg::OpenPlayback {
                    device: id.clone(),
                    day,
                    day_start_unix,
                });
            }
        },
    );
    out
}

fn sidebar_id() -> egui::Id {
    egui::Id::unique("camdeck.sidebar.open")
}

fn sidebar_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(sidebar_id()))
        .unwrap_or(true)
}

fn toolbar(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let open = sidebar_open(&ctx);
        if icons::button(ui, Icon::Sidebar, i18n::toggle_sidebar(), true, open).clicked() {
            ctx.data_mut(|d| d.insert_temp(sidebar_id(), !open));
        }
        ui.add_space(space::XS);
        ui.label(
            RichText::new("CamDeck")
                .font(theme::font(text::TITLE))
                .color(color::TEXT)
                .strong(),
        );
        ui.add_space(space::LG);

        segment(ui, |ui| {
            for (grid, cells) in GRIDS {
                let on = state.layout.grid == grid;
                let tip = i18n::grid_layout(cells);
                if icons::button(ui, Icon::Grid(cells), &tip, true, on).clicked() && !on {
                    msgs.push(Msg::SetGrid(grid));
                }
            }
        });
        ui.add_space(space::SM);

        let pages = state.layout.pages.len().max(1);
        if pages > 1 {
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
                RichText::new(i18n::page_of(state.page + 1, pages))
                    .color(color::TEXT_MUTED)
                    .font(theme::font(text::CAPTION)),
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
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if ui.add(primary_button(i18n::add_camera())).clicked() {
                msgs.push(Msg::OpenAddCamera);
            }
            ui.add_space(space::XS);
            if icons::button(ui, Icon::Gear, i18n::settings(), true, false).clicked() {
                msgs.push(Msg::OpenSettings);
            }
            if icons::button(ui, Icon::Link, i18n::accounts_and_bridges(), true, false).clicked() {
                msgs.push(Msg::OpenBridges);
            }
            divider(ui);
            if state.playback.is_some() {
                if icons::button(
                    ui,
                    Icon::Playback,
                    i18n::playback_back_to_live(),
                    true,
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::ClosePlayback);
                }
            } else if let Some(id) = grid::selected(&ctx).filter(|id| state.camera(id).is_some()) {
                if icons::button(ui, Icon::Playback, i18n::playback(), true, false).clicked() {
                    let (day, day_start_unix) = playback::today_local();
                    msgs.push(Msg::OpenPlayback {
                        device: id,
                        day,
                        day_start_unix,
                    });
                }
            } else {
                icons::button(
                    ui,
                    Icon::Playback,
                    i18n::playback_select_tile(),
                    false,
                    false,
                );
            }
            icons::button(ui, Icon::Record, i18n::record_soon(), false, false);
            match grid::selected(&ctx).filter(|id| state.camera(id).is_some()) {
                Some(id) => msgs.extend(snapshot::show(ui, state, &id)),
                None => {
                    icons::button(ui, Icon::Camera, i18n::snapshot_select_tile(), false, false);
                }
            }
        });
    });
    msgs
}

/// A group of icon buttons on a sunken track (the grid switch).
fn segment(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(color::BG_INPUT)
        .corner_radius(radius::MD + 2)
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(add);
        });
}

fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, color::BORDER),
    );
}

/// The page that shows `id`, if it is in the layout.
pub fn page_of(layout: &GridLayout, id: &DeviceId) -> Option<usize> {
    layout
        .pages
        .iter()
        .position(|p| p.iter().flatten().any(|d| d == id))
}

/// The page messages that move from `from` to `to`.
pub fn page_steps(from: usize, to: usize) -> Vec<Msg> {
    if to >= from {
        (from..to).map(|_| Msg::NextPage).collect()
    } else {
        (to..from).map(|_| Msg::PrevPage).collect()
    }
}

fn sidebar(
    ui: &mut egui::Ui,
    state: &AppState,
    hidden: &std::collections::HashSet<DeviceId>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    let selected = grid::selected(&ctx);
    let cams: Vec<_> = state
        .cameras
        .iter()
        .filter(|c| !hidden.contains(&c.id))
        .collect();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(i18n::cameras())
                .font(theme::font(text::CAPTION))
                .color(color::TEXT_FAINT)
                .strong(),
        );
        ui.label(
            RichText::new(cams.len().to_string())
                .font(theme::font(text::CAPTION))
                .color(color::TEXT_FAINT),
        );
    });
    ui.add_space(space::XS);

    let footer = 3.0 * (size::ICON_BUTTON + space::XS) + space::SM;
    egui::ScrollArea::vertical()
        .max_height((ui.available_height() - footer).max(0.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for cam in &cams {
                let page = page_of(&state.layout, &cam.id);
                let is_selected = match &state.playback {
                    Some(pb) => pb.device == cam.id,
                    None => selected.as_ref() == Some(&cam.id),
                };
                let row = camera_row(
                    ui,
                    &cam.name,
                    tile::Source::of(cam.provider.as_str()),
                    tile::status_tone(state.tiles.get(&cam.id)).color(),
                    is_selected,
                    page.is_some(),
                );
                if row.clicked() {
                    grid::select(&ctx, &cam.id);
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
        });

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = space::XS;
        for (icon, label, msg) in [
            (Icon::Link, i18n::accounts_and_bridges(), Msg::OpenBridges),
            (Icon::Import, i18n::import_cameras(), Msg::OpenImport),
            (Icon::Plus, i18n::add_camera(), Msg::OpenAddCamera),
        ] {
            if side_action(ui, icon, label).clicked() {
                msgs.push(msg);
            }
        }
    });
    msgs
}

/// One camera in the sidebar: status dot, name, LAN/Cloud badge.
fn camera_row(
    ui: &mut egui::Ui,
    name: &str,
    source: tile::Source,
    dot: Color32,
    selected: bool,
    in_grid: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, name));
    let resp = if in_grid {
        resp
    } else {
        resp.on_hover_text(i18n::not_in_grid())
    };
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::MD);
    if selected {
        p.rect_filled(rect, r, color::BG_ACTIVE);
        p.rect_filled(
            egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 7.0), egui::vec2(3.0, 18.0)),
            1,
            color::ACCENT,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, r, color::BG_HOVER);
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(2.0, color::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    p.circle_filled(egui::pos2(rect.left() + 14.0, rect.center().y), 4.0, dot);

    let badge_text = p.layout_no_wrap(
        source.label().to_owned(),
        theme::font(10.5),
        color::TEXT_MUTED,
    );
    let badge = egui::Rect::from_center_size(
        egui::pos2(
            rect.right() - 8.0 - (badge_text.size().x + 10.0) / 2.0,
            rect.center().y,
        ),
        badge_text.size() + egui::vec2(10.0, 4.0),
    );
    p.rect_stroke(
        badge,
        radius::SM,
        Stroke::new(1.0, color::BORDER_STRONG),
        egui::StrokeKind::Inside,
    );
    p.galley(
        badge.center() - badge_text.size() / 2.0,
        badge_text,
        color::TEXT_MUTED,
    );

    let name_left = rect.left() + 26.0;
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(
            theme::font(text::BODY),
            if in_grid {
                color::TEXT
            } else {
                color::TEXT_MUTED
            },
        ),
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((badge.left() - 8.0 - name_left).max(0.0));
    let galley = p.layout_job(job);
    p.galley(
        egui::pos2(name_left, rect.center().y - galley.size().y / 2.0),
        galley,
        color::TEXT,
    );
    resp
}

/// A full-width quiet action at the bottom of the sidebar.
fn side_action(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::ICON_BUTTON), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if resp.hovered() {
            p.rect_filled(rect, r, color::BG_HOVER);
        }
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() {
            color::TEXT
        } else {
            color::TEXT_MUTED
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::vec2(15.0, 15.0),
        );
        icons::paint(p, icon_rect, icon, fg);
        p.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::font(text::BODY),
            fg,
        );
    }
    resp
}

/// First run: no camera yet. Three ways in, the LAN one first.
fn empty_state(ui: &mut egui::Ui) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let area = ui.available_rect_before_wrap();
    let card = egui::Rect::from_center_size(
        area.center(),
        egui::vec2(420.0_f32.min(area.width()), 260.0),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(card)
            .layout(Layout::top_down(Align::Center)),
        |ui| {
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
            icons::paint(ui.painter(), icon_rect, Icon::Video, color::TEXT_FAINT);
            ui.add_space(space::MD);
            ui.label(
                RichText::new(i18n::empty_title())
                    .font(theme::font(text::HEADING))
                    .color(color::TEXT)
                    .strong(),
            );
            ui.add_space(space::XS);
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::empty_detail())
                        .font(theme::font(text::BODY))
                        .color(color::TEXT_MUTED),
                )
                .halign(Align::Center)
                .wrap(),
            );
            ui.add_space(space::LG);
            ui.horizontal(|ui| {
                // Centre the row: measure once, pad the left.
                let id = ui.scope_id().with("empty.row");
                let w: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                let start = ui.cursor().left();
                if ui.add(primary_button(i18n::add_camera())).clicked() {
                    msgs.push(Msg::OpenAddCamera);
                }
                let quiet = |label: &str| {
                    egui::Button::new(RichText::new(label).color(color::TEXT))
                        .corner_radius(radius::MD)
                        .min_size(egui::vec2(0.0, size::ICON_BUTTON))
                };
                if ui.add(quiet(i18n::import_cameras())).clicked() {
                    msgs.push(Msg::OpenImport);
                }
                if ui.add(quiet(i18n::sign_in_ezviz())).clicked() {
                    msgs.push(Msg::OpenBridges);
                }
                let used = ui.min_rect().right() - start;
                ui.data_mut(|d| d.insert_temp(id, used));
            });
        },
    );
    msgs
}

/// Banners as toasts, newest at the bottom, in the bottom-right corner.
fn toasts(ctx: &egui::Context, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if state.banners.is_empty() {
        return msgs;
    }
    egui::Area::new(egui::Id::unique("camdeck.toasts"))
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-space::LG, -space::LG))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.spacing_mut().item_spacing.y = space::SM;
            for (i, b) in state.banners.iter().enumerate() {
                let (bg, edge) = toast_colors(b.kind);
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0, edge))
                    .corner_radius(radius::LG)
                    .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                    .show(ui, |ui| {
                        ui.set_width(356.0);
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, edge);
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(i18n::dismiss()).color(color::TEXT),
                                        )
                                        .small(),
                                    )
                                    .clicked()
                                {
                                    msgs.push(Msg::DismissBanner(i));
                                }
                                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&b.text).color(color::TEXT))
                                            .wrap(),
                                    );
                                });
                            });
                        });
                    });
            }
        });
    msgs
}

fn toast_colors(kind: BannerKind) -> (Color32, Color32) {
    match kind {
        BannerKind::Info => (color::INFO_BG, color::ACCENT),
        BannerKind::Warning => (color::WARNING_BG, color::WARNING),
        BannerKind::Error => (color::DANGER_BG, color::DANGER),
    }
}

fn verify_code_buf_id() -> egui::Id {
    egui::Id::unique("camdeck.verify_code.buf")
}

/// Moves the typed verification code into a message, clearing `buf` immediately.
fn submit_verify_code(id: &DeviceId, buf: &mut String) -> Option<Msg> {
    let typed = std::mem::take(buf);
    let trimmed = typed.trim();
    (!trimmed.is_empty())
        .then(|| Msg::SubmitVerificationCode(id.clone(), SecretString::from(trimmed.to_owned())))
}

fn verify_code_dialog(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    let mut buf: String = ctx
        .data(|d| d.get_temp::<String>(verify_code_buf_id()))
        .unwrap_or_default();
    let cam_name = state.camera(id).map_or(id.as_str(), |c| c.name.as_str());

    ui.set_max_width(360.0);
    ui.label(
        RichText::new(cam_name)
            .font(theme::font(text::BODY))
            .color(color::TEXT)
            .strong(),
    );
    ui.add_space(space::XS);
    ui.add(
        egui::Label::new(
            RichText::new(i18n::verify_code_detail())
                .font(theme::font(text::BODY))
                .color(color::TEXT_MUTED),
        )
        .wrap(),
    );
    ui.add_space(space::MD);
    let edit = ui.add(
        egui::TextEdit::singleline(&mut buf)
            .password(true)
            .hint_text(i18n::verify_code_hint())
            .desired_width(f32::INFINITY),
    );
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let can_submit = !buf.trim().is_empty();
    ui.add_space(space::LG);

    let mut clear_buf = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let submit_clicked = ui
            .add_enabled(can_submit, primary_button(i18n::verify_code_submit()))
            .clicked();
        if submit_clicked || (enter && can_submit) {
            if let Some(msg) = submit_verify_code(id, &mut buf) {
                msgs.push(msg);
            }
            clear_buf = true;
        }
        if ui
            .add(
                egui::Button::new(RichText::new(i18n::cancel()).color(color::TEXT))
                    .corner_radius(radius::MD)
                    .min_size(egui::vec2(0.0, size::ICON_BUTTON)),
            )
            .clicked()
        {
            buf.clear();
            clear_buf = true;
            msgs.push(Msg::CloseDialog);
        }
    });

    ctx.data_mut(|d| {
        if clear_buf {
            d.remove_temp::<String>(verify_code_buf_id());
        } else {
            d.insert_temp(verify_code_buf_id(), buf);
        }
    });
    msgs
}

fn dialog(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    dialogs: &DialogContext<'_>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let Some(which) = state.dialogs.open.clone() else {
        return msgs;
    };
    let title = match which {
        Dialog::Settings => i18n::settings(),
        Dialog::AddCamera => i18n::add_camera(),
        Dialog::Import => i18n::import_cameras(),
        Dialog::Bridges => i18n::accounts_and_bridges(),
        Dialog::VerifyCode(_) => i18n::verify_code_title(),
    };
    let mut open = true;
    egui::Window::new(RichText::new(title).font(theme::font(text::TITLE)).strong())
        .id(egui::Id::unique(("camdeck.dialog", title)))
        .collapsible(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(color::BG_RAISED)
                .inner_margin(egui::Margin::same(space::LG as i8)),
        )
        .open(&mut open)
        .show(ctx, |ui| {
            msgs.extend(match &which {
                Dialog::Settings => settings::show(ui, state, dialogs),
                Dialog::AddCamera => add_camera::show(ui, state, dialogs),
                Dialog::Import => import::show(ui, state, dialogs),
                Dialog::Bridges => {
                    let cloud = tiles.cloud();
                    bridges::show(ui, state, dialogs, &cloud)
                }
                Dialog::VerifyCode(id) => verify_code_dialog(ui, state, id),
            });
        });
    // Esc closes the dialog unless a text field is using the keyboard.
    if !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        open = false;
    }
    if !open {
        if matches!(which, Dialog::VerifyCode(_)) {
            ctx.data_mut(|d| d.remove_temp::<String>(verify_code_buf_id()));
        }
        msgs.push(Msg::CloseDialog);
    }
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_steps_walk_to_the_target() {
        assert!(page_steps(1, 1).is_empty());
        let fwd = page_steps(0, 2);
        assert_eq!(fwd.len(), 2);
        assert!(fwd.iter().all(|m| matches!(m, Msg::NextPage)));
        let back = page_steps(3, 1);
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|m| matches!(m, Msg::PrevPage)));
    }

    #[test]
    fn page_of_finds_the_camera() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let layout = GridLayout {
            pages: vec![vec![None, Some(a.clone())], vec![Some(b.clone()), None]],
            ..GridLayout::default()
        };
        assert_eq!(page_of(&layout, &a), Some(0));
        assert_eq!(page_of(&layout, &b), Some(1));
        assert_eq!(page_of(&layout, &DeviceId::lan("c")), None);
    }

    #[test]
    fn toasts_use_the_status_palette() {
        assert_eq!(toast_colors(BannerKind::Error).1, color::DANGER);
        assert_eq!(toast_colors(BannerKind::Warning).1, color::WARNING);
        assert_eq!(toast_colors(BannerKind::Info).1, color::ACCENT);
    }

    #[test]
    fn submit_verify_code_trims_and_clears_buffer() {
        use secrecy::ExposeSecret;
        let id = DeviceId::bridge("ezviz", "CAM1");
        let mut buf = "  ABCDEF  ".to_owned();
        let msg = submit_verify_code(&id, &mut buf);
        assert!(buf.is_empty());
        assert!(matches!(
            msg,
            Some(Msg::SubmitVerificationCode(d, s)) if d == id && s.expose_secret() == "ABCDEF"
        ));
        let mut blank = "   ".to_owned();
        assert!(submit_verify_code(&id, &mut blank).is_none());
        assert!(blank.is_empty());
    }
}
