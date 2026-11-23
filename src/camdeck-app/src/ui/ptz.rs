//! Owner: T22. UI: PTZ overlay of one tile.
//!
//! Arrow buttons and the keyboard (arrows, `+`/`-` for zoom) drive continuous PTZ. A press
//! sends `Move`, holding repeats it every [`REPEAT`] (each repeat is one bounded
//! `continuous_move` in wiring), and release sends `Stop`. If the app loses focus egui clears
//! the held keys, which sends `Stop`; the move timeout stops the camera otherwise.

use std::time::Duration;

use eframe::egui;

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::{Preset, PtzVelocity};

use crate::state::{AppState, Msg, PtzCmd};

/// How often a held direction is sent again.
pub const REPEAT: Duration = Duration::from_millis(500);

/// Fixed speed on every axis.
pub const SPEED: f32 = 0.5;

/// Directions held by the keyboard or the arrow buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldKeys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub zoom_in: bool,
    pub zoom_out: bool,
}

impl HeldKeys {
    fn union(self, o: HeldKeys) -> HeldKeys {
        HeldKeys {
            up: self.up || o.up,
            down: self.down || o.down,
            left: self.left || o.left,
            right: self.right || o.right,
            zoom_in: self.zoom_in || o.zoom_in,
            zoom_out: self.zoom_out || o.zoom_out,
        }
    }
}

/// Which PTZ controls a tile shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtzControls {
    pub arrows: bool,
    pub presets: bool,
}

/// Arrows only with continuous PTZ; presets only with presets.
pub fn ptz_controls(caps: &Capabilities) -> PtzControls {
    caps.ptz.map_or_else(PtzControls::default, |p| PtzControls {
        arrows: p.continuous,
        presets: p.presets,
    })
}

/// The velocity for the held keys, or `None` when nothing (or only opposite keys) is held.
pub fn velocity_for(keys: HeldKeys) -> Option<PtzVelocity> {
    fn axis(neg: bool, pos: bool) -> f32 {
        match (neg, pos) {
            (true, false) => -SPEED,
            (false, true) => SPEED,
            _ => 0.0,
        }
    }
    let v = PtzVelocity {
        pan: axis(keys.left, keys.right),
        tilt: axis(keys.down, keys.up),
        zoom: axis(keys.zoom_out, keys.zoom_in),
    };
    (v != PtzVelocity::default()).then_some(v)
}

/// What to send this frame: `Move` on press and every [`REPEAT`] while held, `Stop` once
/// on release (`last_sent` is the time of the last `Move`, `None` after a `Stop`).
pub fn ptz_tick(held: HeldKeys, last_sent: Option<Duration>, now: Duration) -> Option<PtzCmd> {
    match (velocity_for(held), last_sent) {
        (Some(v), None) => Some(PtzCmd::Move(v)),
        (Some(v), Some(last)) if now.saturating_sub(last) >= REPEAT => Some(PtzCmd::Move(v)),
        (Some(_), Some(_)) => None,
        (None, Some(_)) => Some(PtzCmd::Stop),
        (None, None) => None,
    }
}

/// Per-tile PTZ state kept in egui memory between frames.
#[derive(Clone, Copy, Debug, Default)]
struct PtzMemory {
    held: HeldKeys,
    last_sent: Option<Duration>,
}

/// PTZ overlay of one tile, drawn over the tile rect.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    caps: Option<&Capabilities>,
) -> Vec<Msg> {
    let controls = caps.map(ptz_controls).unwrap_or_default();
    let mut msgs = Vec::new();
    if controls.presets {
        let list = state.presets.get(id).map_or(&[][..], Vec::as_slice);
        if let Some(p) = presets(ui, id, list) {
            msgs.push(preset_goto(id, p));
        }
    }
    if !controls.arrows {
        return msgs;
    }

    let ctx = ui.ctx().clone();
    let hovered = ui.rect_contains_pointer(ui.max_rect());
    let keys = if hovered && !ctx.egui_wants_keyboard_input() {
        keyboard(&ctx)
    } else {
        HeldKeys::default()
    };
    let held = keys.union(arrows(ui, id));

    let mem_id = egui::Id::unique(("camdeck.ptz", id));
    let mut mem: PtzMemory = ctx.data(|d| d.get_temp(mem_id)).unwrap_or_default();
    if held != mem.held && velocity_for(held).is_some() {
        // A new direction is sent at once, not at the next repeat.
        mem.last_sent = None;
    }
    let now = Duration::from_secs_f64(ctx.input(|i| i.time).max(0.0));
    match ptz_tick(held, mem.last_sent, now) {
        Some(PtzCmd::Move(v)) => {
            mem.last_sent = Some(now);
            msgs.push(Msg::Ptz(id.clone(), PtzCmd::Move(v)));
        }
        Some(cmd) => {
            mem.last_sent = None;
            msgs.push(Msg::Ptz(id.clone(), cmd));
        }
        None => {}
    }
    mem.held = held;
    if mem.last_sent.is_some() {
        ctx.request_repaint_after(REPEAT);
    }
    ctx.data_mut(|d| d.insert_temp(mem_id, mem));
    msgs
}

fn keyboard(ctx: &egui::Context) -> HeldKeys {
    use egui::Key;
    ctx.input(|i| HeldKeys {
        up: i.key_down(Key::ArrowUp),
        down: i.key_down(Key::ArrowDown),
        left: i.key_down(Key::ArrowLeft),
        right: i.key_down(Key::ArrowRight),
        zoom_in: i.key_down(Key::Plus) || i.key_down(Key::Equals),
        zoom_out: i.key_down(Key::Minus),
    })
}

/// The arrow pad (bottom-right of the tile); returns the buttons held this frame.
fn arrows(ui: &mut egui::Ui, id: &DeviceId) -> HeldKeys {
    let mut held = HeldKeys::default();
    egui::Frame::new()
        .fill(egui::Color32::from_black_alpha(120))
        .corner_radius(4.0)
        .inner_margin(4.0)
        .show(ui, |ui| {
            egui::Grid::new(("camdeck.ptz.pad", id))
                .spacing([2.0, 2.0])
                .show(ui, |ui| {
                    let pad = |ui: &mut egui::Ui, label: &str, tip: &str| {
                        ui.add(
                            egui::Button::new(label)
                                .min_size(egui::vec2(24.0, 24.0))
                                .sense(egui::Sense::click_and_drag()),
                        )
                        .on_hover_text(tip)
                        .is_pointer_button_down_on()
                    };
                    held.zoom_in = pad(ui, "+", "Phóng to (+)");
                    held.up = pad(ui, "▲", "Lên (↑)");
                    held.zoom_out = pad(ui, "−", "Thu nhỏ (-)");
                    ui.end_row();
                    held.left = pad(ui, "◀", "Trái (←)");
                    ui.label("");
                    held.right = pad(ui, "▶", "Phải (→)");
                    ui.end_row();
                    ui.label("");
                    held.down = pad(ui, "▼", "Xuống (↓)");
                    ui.end_row();
                });
        });
    held
}

/// The message that moves a camera to a preset picked in the dropdown.
pub fn preset_goto(id: &DeviceId, preset: &Preset) -> Msg {
    Msg::Ptz(id.clone(), PtzCmd::Goto(preset.id.clone()))
}

/// The presets dropdown, filled by wiring when the tile goes live; returns the preset
/// picked this frame. A disabled placeholder shows while the list is empty.
fn presets<'a>(ui: &mut egui::Ui, id: &DeviceId, list: &'a [Preset]) -> Option<&'a Preset> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(("camdeck.ptz.presets", id))
        .selected_text("Điểm đặt")
        .show_ui(ui, |ui| {
            if list.is_empty() {
                ui.add_enabled(false, egui::Label::new("Chưa có điểm đặt"));
            }
            for p in list {
                if ui.selectable_label(false, &p.name).clicked() {
                    picked = Some(p);
                }
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::PtzCaps;
    use camdeck_core::ids::PresetId;

    fn moved(cmd: Option<PtzCmd>) -> bool {
        matches!(cmd, Some(PtzCmd::Move(_)))
    }

    #[test]
    fn velocity_for_diagonal() {
        let keys = HeldKeys {
            up: true,
            left: true,
            ..HeldKeys::default()
        };
        assert_eq!(
            velocity_for(keys),
            Some(PtzVelocity {
                pan: -0.5,
                tilt: 0.5,
                zoom: 0.0
            })
        );
    }

    #[test]
    fn velocity_zoom_keys() {
        let zin = HeldKeys {
            zoom_in: true,
            ..HeldKeys::default()
        };
        let zout = HeldKeys {
            zoom_out: true,
            ..HeldKeys::default()
        };
        assert_eq!(velocity_for(zin).map(|v| v.zoom), Some(SPEED));
        assert_eq!(velocity_for(zout).map(|v| v.zoom), Some(-SPEED));
    }

    #[test]
    fn velocity_none_when_released() {
        assert_eq!(velocity_for(HeldKeys::default()), None);
        let opposite = HeldKeys {
            left: true,
            right: true,
            ..HeldKeys::default()
        };
        assert_eq!(velocity_for(opposite), None);
    }

    #[test]
    fn ptz_hidden_without_capability() {
        assert_eq!(
            ptz_controls(&Capabilities::default()),
            PtzControls {
                arrows: false,
                presets: false
            }
        );
        let presets_only = Capabilities {
            ptz: Some(PtzCaps {
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert_eq!(
            ptz_controls(&presets_only),
            PtzControls {
                arrows: false,
                presets: true
            }
        );
        let full = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert_eq!(
            ptz_controls(&full),
            PtzControls {
                arrows: true,
                presets: true
            }
        );
    }

    #[test]
    fn picking_a_preset_sends_goto() {
        let id = DeviceId::new("cam-1");
        let p = Preset {
            id: PresetId::new("7"),
            name: "Cổng".into(),
        };
        assert!(matches!(
            preset_goto(&id, &p),
            Msg::Ptz(d, PtzCmd::Goto(t)) if d == id && t == PresetId::new("7")
        ));
    }

    #[test]
    fn repeat_every_500ms_while_held() {
        let ms = Duration::from_millis;
        let held = HeldKeys {
            right: true,
            ..HeldKeys::default()
        };
        assert!(moved(ptz_tick(held, None, ms(0))));
        assert_eq!(ptz_tick(held, Some(ms(0)), ms(250)), None);
        assert!(moved(ptz_tick(held, Some(ms(0)), ms(500))));
        assert_eq!(ptz_tick(held, Some(ms(500)), ms(999)), None);
        assert!(moved(ptz_tick(held, Some(ms(500)), ms(1000))));
        assert_eq!(
            ptz_tick(HeldKeys::default(), Some(ms(1000)), ms(1100)),
            Some(PtzCmd::Stop)
        );
        assert_eq!(ptz_tick(HeldKeys::default(), None, ms(1200)), None);
    }
}
