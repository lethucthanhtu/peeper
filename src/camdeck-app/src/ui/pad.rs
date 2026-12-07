//! Gamepad glue (ADR-0022): each frame polls the source, runs the
//! [`Controller`](crate::gamepad::controller::Controller) and turns its commands into app
//! messages. [`apply`] is pure so the mapping to messages is tested without egui. The settings
//! section lives in `pad_settings.rs`.

use std::time::Duration;

use eframe::egui;

use camdeck_config::model::GamepadConfig;
use camdeck_core::ids::DeviceId;

use super::grid::cols;
use super::toast::{self, ToastKind};
use super::{GRIDS, TileSource, UiState, ptz};
use crate::gamepad::PadSource;
use crate::gamepad::controller::{Command, Controller, Live, TickCtx};
use crate::gamepad::mapping::Action;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, PtzCmd};

/// Digital zoom speed at a full trigger, in e-folds per second.
const ZOOM_RATE: f32 = 1.5;
/// Pan speed of the zoomed view at full right stick, in points per second.
const PAN_RATE: f32 = 600.0;
/// Repaint interval while a stick or trigger is held, so the controller keeps ticking.
const BUSY_REPAINT: Duration = Duration::from_millis(33);

/// The gamepad's UI-side state, kept in [`UiState`].
#[derive(Default)]
pub struct PadUi {
    source: Option<Box<dyn PadSource>>,
    controller: Controller,
    cfg_seen: Option<GamepadConfig>,
}

impl PadUi {
    /// Starts reading `source` (the composition root passes the gilrs source).
    pub fn attach(&mut self, source: Box<dyn PadSource>) {
        self.source = Some(source);
    }

    pub fn live(&self) -> Live {
        self.controller.live()
    }

    pub fn capturing(&self) -> Option<Action> {
        self.controller.capturing()
    }

    pub fn capture(&mut self, action: Option<Action>) {
        self.controller.capture(action);
    }
}

/// Runs one frame of gamepad input and returns the messages it produced.
pub fn frame(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut UiState,
    focused: bool,
) -> Vec<Msg> {
    let pad = &mut ui_state.pad;
    if pad.cfg_seen.as_ref() != Some(&state.settings.gamepad) {
        pad.controller.set_config(state.settings.gamepad.clone());
        pad.cfg_seen = Some(state.settings.gamepad.clone());
    }
    let events = pad.source.as_mut().map(|s| s.poll()).unwrap_or_default();
    let modal = state.dialogs.open.is_some() || state.playback.is_some();
    let camera = if modal {
        None
    } else {
        current(state, ui_state.grid.selected.as_ref()).map(|(_, id)| id)
    };
    let controls = camera
        .as_ref()
        .and_then(|id| tiles.capabilities(id))
        .map(|c| ptz::ptz_controls(&c))
        .unwrap_or_default();
    let (now, dt) = ctx.input(|i| (i.time, i.stable_dt.min(0.1)));
    let tick = TickCtx {
        now: Duration::from_secs_f64(now.max(0.0)),
        focused,
        camera,
        ptz: controls.arrows,
    };
    let cmds = pad.controller.update(events, &tick);
    let mut saved = state.settings.gamepad.clone();
    saved.bindings = pad.controller.bindings().to_config();
    let out = apply(
        &cmds,
        &View {
            state,
            selected: ui_state.grid.selected.as_ref(),
            menu: ui_state.tile_menus.iter().next(),
            presets: controls.presets,
            modal,
            dt,
            saved: &saved,
        },
    );
    post_notice(ctx, out.notice);
    if pad.controller.busy() {
        ctx.request_repaint_after(BUSY_REPAINT);
    }
    if out.close_menu {
        for id in ui_state.tile_menus.drain() {
            egui::Popup::close_id(ctx, super::audio::more_popup_id(&id));
        }
    }
    if let Some(id) = out.more {
        egui::Popup::toggle_id(ctx, super::audio::more_popup_id(&id));
        ui_state.tile_menus.insert(id);
    }
    if let Some(id) = out.select {
        ui_state.grid.selected = Some(id);
    }
    if out.nudge.is_some() {
        ui_state.grid.pad_nudge = out.nudge;
    }
    out.msgs
}

/// What [`apply`] reads.
pub struct View<'a> {
    pub state: &'a AppState,
    pub selected: Option<&'a DeviceId>,
    /// A tile whose More menu is open.
    pub menu: Option<&'a DeviceId>,
    /// The target camera has presets.
    pub presets: bool,
    /// A dialog or playback covers the grid: only Back acts.
    pub modal: bool,
    /// Frame time in seconds.
    pub dt: f32,
    /// The gamepad config with the controller's current bindings.
    pub saved: &'a GamepadConfig,
}

/// What a frame of commands does.
#[derive(Debug, Default)]
pub struct Out {
    pub msgs: Vec<Msg>,
    pub select: Option<DeviceId>,
    /// Digital zoom factor and screen pan for one tile.
    pub nudge: Option<(DeviceId, f32, egui::Vec2)>,
    pub notice: Option<String>,
    /// Toggle this tile's More menu.
    pub more: Option<DeviceId>,
    pub close_menu: bool,
}

/// Turns controller commands into messages and UI changes.
pub fn apply(cmds: &[Command], v: &View<'_>) -> Out {
    let mut out = Out::default();
    let target = if v.modal {
        None
    } else {
        current(v.state, v.selected)
    };
    let (mut zoom, mut pan) = (0.0f32, egui::Vec2::ZERO);
    for cmd in cmds {
        match cmd {
            Command::PtzMove(id, vel) => out.msgs.push(Msg::Ptz(id.clone(), PtzCmd::Move(*vel))),
            Command::PtzStop(id) => out.msgs.push(Msg::Ptz(id.clone(), PtzCmd::Stop)),
            Command::Zoom(z) => zoom += z,
            Command::Pan(x, y) => pan += egui::vec2(-x, *y),
            Command::Action(Action::Back) => back(v, &mut out),
            Command::Action(_) if v.modal => {}
            Command::Action(a) => action(*a, v, target.as_ref(), &mut out),
            Command::Preset(n) => preset(*n, v, target.as_ref(), &mut out),
            Command::NoPtz => out.notice = Some(i18n::t(Key::PadNoPtz).to_owned()),
            Command::Connected { name, .. } => out.notice = Some(i18n::pad_connected(name)),
            Command::Disconnected { name } => out.notice = Some(i18n::pad_disconnected(name)),
            Command::Bound(..) => out.msgs.push(Msg::SetGamepadConfig(v.saved.clone())),
        }
    }
    if let Some((_, id)) = target
        && (zoom != 0.0 || pan != egui::Vec2::ZERO)
    {
        let factor = (zoom * ZOOM_RATE * v.dt).exp();
        out.nudge = Some((id, factor, pan * PAN_RATE * v.dt));
    }
    out
}

/// The camera the pad acts on: the fullscreen tile, else the selected tile on this page.
pub(crate) fn current(state: &AppState, selected: Option<&DeviceId>) -> Option<(usize, DeviceId)> {
    let slots = state.page_slots();
    if let Some(fs) = state.fullscreen {
        return slots.get(fs).cloned().flatten().map(|id| (fs, id));
    }
    let sel = selected?;
    slots
        .iter()
        .position(|s| s.as_ref() == Some(sel))
        .map(|i| (i, sel.clone()))
}

pub(crate) fn first(slots: &[Option<DeviceId>]) -> Option<(usize, DeviceId)> {
    slots
        .iter()
        .enumerate()
        .find_map(|(i, s)| s.clone().map(|id| (i, id)))
}

fn back(v: &View<'_>, out: &mut Out) {
    if v.menu.is_some() {
        out.close_menu = true;
    } else if v.state.dialogs.open.is_some() {
        out.msgs.push(Msg::CloseDialog);
    } else if v.state.playback.is_some() {
        out.msgs.push(Msg::ClosePlayback);
    } else if let Some(fs) = v.state.fullscreen {
        out.msgs.push(Msg::ToggleFullscreen(fs));
    }
}

pub(crate) fn action(a: Action, v: &View<'_>, target: Option<&(usize, DeviceId)>, out: &mut Out) {
    let state = v.state;
    let slots = state.page_slots();
    match a {
        Action::Fullscreen => {
            if let Some(fs) = state.fullscreen {
                out.msgs.push(Msg::ToggleFullscreen(fs));
            } else if let Some((slot, id)) = target.cloned().or_else(|| first(slots)) {
                out.msgs.push(Msg::ToggleFullscreen(slot));
                out.select = Some(id);
            }
        }
        Action::Snapshot => {
            if let Some((_, id)) = target {
                out.msgs.push(Msg::Snapshot(id.clone()));
            }
        }
        Action::Audio => {
            if let Some((_, id)) = target {
                out.msgs.push(Msg::ToggleAudio(id.clone()));
            }
        }
        Action::More => {
            if let Some((_, id)) = target {
                out.more = Some(id.clone());
            }
        }
        Action::Layout => {
            let at = GRIDS.iter().position(|g| *g == state.layout.grid);
            let next = at.map_or(0, |i| (i + 1) % GRIDS.len());
            out.msgs.push(Msg::SetGrid(GRIDS[next]));
        }
        Action::Prev | Action::Next => {
            let fwd = a == Action::Next;
            match (state.fullscreen, target) {
                (Some(_), Some((slot, _))) => {
                    if let Some(to) = cycle(slots, *slot, fwd) {
                        out.msgs.push(Msg::ToggleFullscreen(to));
                        out.select = slots[to].clone();
                    }
                }
                _ if fwd => out.msgs.push(Msg::NextPage),
                _ => out.msgs.push(Msg::PrevPage),
            }
        }
        Action::Up | Action::Down | Action::Left | Action::Right => {
            let Some((from, _)) = target else {
                out.select = first(slots).map(|(_, id)| id);
                return;
            };
            let cols = cols(state.layout.grid.tiles());
            if let Some(to) = step(slots, cols, *from, a) {
                out.select = slots[to].clone();
                if state.fullscreen.is_some() {
                    out.msgs.push(Msg::ToggleFullscreen(to));
                }
            }
        }
        Action::Back => back(v, out),
    }
}

fn preset(n: u8, v: &View<'_>, target: Option<&(usize, DeviceId)>, out: &mut Out) {
    let Some((_, id)) = target else { return };
    let found = v
        .state
        .presets
        .get(id)
        .and_then(|list| list.get(usize::from(n).wrapping_sub(1)));
    match found {
        Some(p) if v.presets => out.msgs.push(ptz::preset_goto(id, p)),
        _ => out.notice = Some(i18n::pad_no_preset(n)),
    }
}

/// The next occupied slot from `from` in direction `dir`, skipping empty cells.
fn step(slots: &[Option<DeviceId>], cols: usize, from: usize, dir: Action) -> Option<usize> {
    let (dr, dc): (isize, isize) = match dir {
        Action::Up => (-1, 0),
        Action::Down => (1, 0),
        Action::Left => (0, -1),
        Action::Right => (0, 1),
        _ => return None,
    };
    let cols = cols.max(1) as isize;
    let rows = slots.len().div_ceil(cols as usize) as isize;
    let (mut r, mut c) = (from as isize / cols, from as isize % cols);
    loop {
        r += dr;
        c += dc;
        if r < 0 || c < 0 || r >= rows || c >= cols {
            return None;
        }
        let i = (r * cols + c) as usize;
        if slots.get(i).is_some_and(Option::is_some) {
            return Some(i);
        }
    }
}

/// The next (or previous) occupied slot after `from`, wrapping.
pub(crate) fn cycle(slots: &[Option<DeviceId>], from: usize, fwd: bool) -> Option<usize> {
    let n = slots.len();
    (1..n)
        .map(|k| {
            if fwd {
                (from + k) % n
            } else {
                (from + n - k) % n
            }
        })
        .find(|&i| slots[i].is_some())
}

/// Hands a gamepad note (hot-plug, no PTZ, missing preset) to the shared toast stack, which
/// times it, dedupes a repeat and announces it as a polite status.
fn post_notice(ctx: &egui::Context, notice: Option<String>) {
    if let Some(text) = notice {
        toast::notify(ctx, ToastKind::Info, text);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use camdeck_config::model::{Config, Grid, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{Preset, PtzVelocity};

    use super::super::theme;
    use super::*;
    use crate::gamepad::{FakeSource, PadButton, PadEvent, PadKind};

    fn state(dir: &tempfile::TempDir, cams: &[&str]) -> AppState {
        let data = DataDir::resolve(Some(dir.path().join("data").into()), dir.path());
        let layout = Layout {
            grid: Grid::G4,
            ..Layout::default()
        };
        let mut st = AppState::new(&data, &Config::default(), layout);
        // Set after `new`, which drops unknown cameras; `apply` reads only the slots.
        st.layout.pages = vec![
            cams.iter()
                .map(|c| (!c.is_empty()).then(|| DeviceId::lan(c)))
                .collect(),
        ];
        st
    }

    fn view<'a>(
        state: &'a AppState,
        selected: Option<&'a DeviceId>,
        cfg: &'a GamepadConfig,
    ) -> View<'a> {
        View {
            state,
            selected,
            menu: None,
            presets: true,
            modal: false,
            dt: 0.1,
            saved: cfg,
        }
    }

    #[test]
    fn dpad_moves_the_selection_over_empty_cells() {
        let dir = tempfile::tempdir().unwrap();
        let st = state(&dir, &["a", "", "c", "d"]);
        let cfg = GamepadConfig::default();
        let a = DeviceId::lan("a");
        let out = apply(
            &[Command::Action(Action::Right)],
            &view(&st, Some(&a), &cfg),
        );
        assert_eq!(out.select, None, "b is empty and nothing lies past it");
        let out = apply(&[Command::Action(Action::Down)], &view(&st, Some(&a), &cfg));
        assert_eq!(out.select, Some(DeviceId::lan("c")));
        let out = apply(&[Command::Action(Action::Down)], &view(&st, None, &cfg));
        assert_eq!(
            out.select,
            Some(a),
            "with nothing selected the first camera is picked"
        );
    }

    #[test]
    fn camera_buttons_act_on_the_selected_tile() {
        let dir = tempfile::tempdir().unwrap();
        let st = state(&dir, &["a", "b"]);
        let cfg = GamepadConfig::default();
        let b = DeviceId::lan("b");
        let out = apply(
            &[
                Command::Action(Action::Snapshot),
                Command::Action(Action::Audio),
                Command::Action(Action::Fullscreen),
                Command::Action(Action::Layout),
                Command::Action(Action::More),
            ],
            &view(&st, Some(&b), &cfg),
        );
        assert!(matches!(&out.msgs[0], Msg::Snapshot(id) if *id == b));
        assert!(matches!(&out.msgs[1], Msg::ToggleAudio(id) if *id == b));
        assert!(matches!(out.msgs[2], Msg::ToggleFullscreen(1)));
        assert!(matches!(out.msgs[3], Msg::SetGrid(Grid::G9)));
        assert_eq!(out.more, Some(b));
    }

    #[test]
    fn fullscreen_bumpers_cycle_cameras_and_back_exits() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = state(&dir, &["a", "", "c"]);
        st.fullscreen = Some(2);
        let cfg = GamepadConfig::default();
        let out = apply(&[Command::Action(Action::Next)], &view(&st, None, &cfg));
        assert!(matches!(out.msgs[0], Msg::ToggleFullscreen(0)));
        assert_eq!(out.select, Some(DeviceId::lan("a")));
        let out = apply(&[Command::Action(Action::Back)], &view(&st, None, &cfg));
        assert!(matches!(out.msgs[0], Msg::ToggleFullscreen(2)));
        st.fullscreen = None;
        let out = apply(&[Command::Action(Action::Prev)], &view(&st, None, &cfg));
        assert!(matches!(out.msgs[0], Msg::PrevPage));
    }

    #[test]
    fn a_modal_lets_only_back_through_and_still_stops_ptz() {
        let dir = tempfile::tempdir().unwrap();
        let st = state(&dir, &["a"]);
        let cfg = GamepadConfig::default();
        let a = DeviceId::lan("a");
        let mut v = view(&st, Some(&a), &cfg);
        v.modal = true;
        let out = apply(
            &[
                Command::Action(Action::Snapshot),
                Command::PtzStop(a.clone()),
                Command::Zoom(1.0),
            ],
            &v,
        );
        assert_eq!(out.msgs.len(), 1);
        assert!(matches!(&out.msgs[0], Msg::Ptz(id, PtzCmd::Stop) if *id == a));
        assert!(out.nudge.is_none());
        v.menu = Some(&a);
        assert!(apply(&[Command::Action(Action::Back)], &v).close_menu);
    }

    #[test]
    fn presets_recall_or_say_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = state(&dir, &["a"]);
        let a = DeviceId::lan("a");
        st.presets.insert(
            a.clone(),
            vec![Preset {
                id: PresetId::new("p1"),
                name: "Gate".into(),
                position: None,
            }],
        );
        let cfg = GamepadConfig::default();
        let out = apply(&[Command::Preset(1)], &view(&st, Some(&a), &cfg));
        assert!(matches!(&out.msgs[0], Msg::Ptz(_, PtzCmd::Goto(p)) if *p == PresetId::new("p1")));
        let out = apply(&[Command::Preset(3)], &view(&st, Some(&a), &cfg));
        assert!(out.msgs.is_empty());
        assert!(out.notice.is_some());
    }

    #[test]
    fn triggers_and_right_stick_nudge_the_digital_zoom() {
        let dir = tempfile::tempdir().unwrap();
        let st = state(&dir, &["a"]);
        let cfg = GamepadConfig::default();
        let a = DeviceId::lan("a");
        let out = apply(
            &[Command::Zoom(1.0), Command::Pan(1.0, 1.0)],
            &view(&st, Some(&a), &cfg),
        );
        let (id, factor, pan) = out.nudge.expect("nudge");
        assert_eq!(id, a);
        assert!(factor > 1.0);
        assert!(
            pan.x < 0.0 && pan.y > 0.0,
            "view moves right and up: {pan:?}"
        );
    }

    /// One frame of the toast host after `post_notice(notice)`, twice (egui sizes an `Area` on
    /// its first pass). Returns the host and the last frame's output.
    fn toasts_after(
        notices: &[Option<&str>],
    ) -> (super::super::toast::ToastHost, egui::FullOutput) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        let mut host = super::super::toast::ToastHost::default();
        for n in notices {
            post_notice(&ctx, n.map(str::to_owned));
        }
        let mut last = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                time: Some(0.0),
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                host.show(ui.ctx(), &[]);
            });
            out.textures_delta.clear();
            last = Some(out);
        }
        (host, last.expect("two frames ran"))
    }

    #[test]
    fn a_gamepad_notice_is_an_info_toast_in_the_shared_host() {
        use super::super::toast::ToastKind;
        let (host, _) = toasts_after(&[Some("Controller connected")]);
        let shown: Vec<_> = host
            .queue()
            .visible()
            .map(|t| (t.kind, t.text.as_str()))
            .collect();
        assert_eq!(shown, [(ToastKind::Info, "Controller connected")]);
    }

    #[test]
    fn no_notice_posts_no_toast_and_a_repeated_one_is_not_stacked() {
        let (host, _) = toasts_after(&[None]);
        assert!(host.queue().is_empty());
        let (host, _) = toasts_after(&[Some("No PTZ"), Some("No PTZ")]);
        assert_eq!(host.queue().len(), 1, "the toast queue dedupes");
    }

    #[test]
    fn a_gamepad_notice_is_a_polite_status_region() {
        use egui::accesskit::{Live, Role};
        let (_, out) = toasts_after(&[Some("No PTZ on this camera")]);
        let update = out.platform_output.accesskit_update.expect("accesskit on");
        let node = update
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.label() == Some("No PTZ on this camera"))
            .expect("the notice has a node");
        assert_eq!(node.role(), Role::Status);
        assert_eq!(node.live(), Some(Live::Polite));
    }

    #[test]
    fn fake_pad_drives_ptz_and_hot_plug_through_the_ui_glue() {
        let dir = tempfile::tempdir().unwrap();
        let st = state(&dir, &["a"]);
        let a = DeviceId::lan("a");
        let mut src = FakeSource(VecDeque::from([
            vec![
                PadEvent::Connected {
                    id: 0,
                    name: "Xbox Controller".into(),
                    kind: PadKind::Xbox,
                },
                PadEvent::Axis {
                    id: 0,
                    axis: crate::gamepad::PadAxis::LeftX,
                    value: 1.0,
                },
            ],
            vec![PadEvent::Axis {
                id: 0,
                axis: crate::gamepad::PadAxis::LeftX,
                value: 0.0,
            }],
            vec![PadEvent::Button {
                id: 0,
                button: PadButton::West,
                pressed: true,
            }],
        ]));
        let mut c = Controller::new(GamepadConfig::default());
        let cfg = GamepadConfig::default();
        let tick = |ms| TickCtx {
            now: Duration::from_millis(ms),
            focused: true,
            camera: Some(a.clone()),
            ptz: true,
        };
        let out = apply(&c.update(src.poll(), &tick(0)), &view(&st, Some(&a), &cfg));
        assert!(out.notice.is_some_and(|n| n.contains("Xbox Controller")));
        assert!(
            matches!(&out.msgs[0], Msg::Ptz(_, PtzCmd::Move(v)) if v.pan > 0.0 && *v != PtzVelocity::default())
        );
        let out = apply(&c.update(src.poll(), &tick(50)), &view(&st, Some(&a), &cfg));
        assert!(matches!(&out.msgs[0], Msg::Ptz(_, PtzCmd::Stop)));
        let out = apply(
            &c.update(src.poll(), &tick(100)),
            &view(&st, Some(&a), &cfg),
        );
        assert!(matches!(&out.msgs[0], Msg::Snapshot(_)));
    }
}
