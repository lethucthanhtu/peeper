//! Owner: T20a (entry point), then T21. egui UI: `ui::draw` and the screens.

pub mod add_camera;
pub mod bridges;
pub mod grid;
pub mod import;
pub mod ptz;
pub mod settings;
pub mod snapshot;
pub mod tile;

use eframe::egui;

use camdeck_config::model::Grid;
use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use crate::state::{AppState, BannerKind, Dialog, Msg};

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
}

/// Gap between tiles, in points.
pub(crate) const GAP: f32 = 4.0;

const GRIDS: [(Grid, &str); 4] = [
    (Grid::G1, "1"),
    (Grid::G4, "4"),
    (Grid::G9, "9"),
    (Grid::G16, "16"),
];

/// Draws one frame of the UI and returns the user's messages.
pub fn draw(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    tiles: &dyn TileSource,
) -> Vec<Msg> {
    let mut msgs = top_bar(ui, state);
    msgs.extend(banners(ui, state));
    if state.dialogs.open == Some(Dialog::Bridges) {
        bridges::provide_cloud(ui.ctx(), tiles.cloud());
    }
    msgs.extend(dialog(ui.ctx(), state));
    let mut overlay =
        |ui: &mut egui::Ui, id: &DeviceId, rect: egui::Rect, caps: Option<&Capabilities>| {
            let mut out = Vec::new();
            let inner = rect.shrink(6.0);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::right_to_left(egui::Align::Min)),
                |ui| out.extend(snapshot::show(ui, state, id)),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::bottom_up(egui::Align::Max)),
                |ui| out.extend(ptz::show(ui, state, id, caps)),
            );
            out
        };
    msgs.extend(grid::show_with(ui, frame, state, tiles, &mut overlay));
    msgs
}

fn top_bar(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    ui.horizontal(|ui| {
        for (grid, label) in GRIDS {
            if ui
                .selectable_label(state.layout.grid == grid, label)
                .clicked()
                && state.layout.grid != grid
            {
                msgs.push(Msg::SetGrid(grid));
            }
        }
        ui.separator();
        let pages = state.layout.pages.len().max(1);
        if ui
            .add_enabled(state.page > 0, egui::Button::new("Trang trước"))
            .clicked()
        {
            msgs.push(Msg::PrevPage);
        }
        ui.label(format!("Trang {}/{}", state.page + 1, pages));
        if ui
            .add_enabled(state.page + 1 < pages, egui::Button::new("Trang sau"))
            .clicked()
        {
            msgs.push(Msg::NextPage);
        }
        ui.separator();
        for (label, msg) in [
            ("Thêm camera", Msg::OpenAddCamera),
            ("Nhập", Msg::OpenImport),
            ("Cầu nối", Msg::OpenBridges),
            ("Cài đặt", Msg::OpenSettings),
        ] {
            if ui.button(label).clicked() {
                msgs.push(msg);
            }
        }
    });
    msgs
}

fn banners(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    for (i, b) in state.banners.iter().enumerate() {
        let color = match b.kind {
            BannerKind::Info => egui::Color32::from_rgb(40, 70, 110),
            BannerKind::Warning => egui::Color32::from_rgb(110, 85, 20),
            BannerKind::Error => egui::Color32::from_rgb(120, 30, 30),
        };
        egui::Frame::new()
            .fill(color)
            .inner_margin(6.0)
            .corner_radius(3.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(egui::Color32::WHITE, &b.text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Đóng").clicked() {
                            msgs.push(Msg::DismissBanner(i));
                        }
                    });
                });
            });
    }
    msgs
}

fn dialog(ctx: &egui::Context, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let Some(which) = state.dialogs.open else {
        return msgs;
    };
    let title = match which {
        Dialog::Settings => "Cài đặt",
        Dialog::AddCamera => "Thêm camera",
        Dialog::Import => "Nhập camera",
        Dialog::Bridges => "Cầu nối",
    };
    let mut open = true;
    egui::Window::new(title)
        .collapsible(false)
        .open(&mut open)
        .show(ctx, |ui| {
            msgs.extend(match which {
                Dialog::Settings => settings::show(ui, state),
                Dialog::AddCamera => add_camera::show(ui, state),
                Dialog::Import => import::show(ui, state),
                Dialog::Bridges => bridges::show(ui, state),
            });
        });
    if !open {
        msgs.push(Msg::CloseDialog);
    }
    msgs
}
