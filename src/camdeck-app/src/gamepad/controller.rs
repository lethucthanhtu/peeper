//! Turns pad events into commands: a pure state machine with no clock and no I/O, so every
//! rule (deadzone, rate limit, stop on release, gating) is tested with plain values.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use camdeck_config::model::GamepadConfig;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::PtzVelocity;

use super::mapping::{Action, Bindings};
use super::{PadAxis, PadButton, PadEvent, PadId, PadKind};

/// The shortest gap between two PTZ `Move`s: at most 5 per second.
pub const MIN_GAP: Duration = Duration::from_millis(200);
/// How often a held stick resends the same `Move`; each one is a bounded move on the camera.
pub const KEEPALIVE: Duration = Duration::from_millis(500);
/// Triggers below this count as released.
const TRIGGER_DEADZONE: f32 = 0.1;

/// What the app knows this frame.
#[derive(Clone, Debug, Default)]
pub struct TickCtx {
    /// Time since an arbitrary start; only differences matter.
    pub now: Duration,
    /// The app window has keyboard focus.
    pub focused: bool,
    /// The selected (or fullscreen) camera.
    pub camera: Option<DeviceId>,
    /// That camera has continuous PTZ.
    pub ptz: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    PtzMove(DeviceId, PtzVelocity),
    PtzStop(DeviceId),
    /// Digital zoom speed, `-1..=1` (in is positive). The UI scales it by frame time.
    Zoom(f32),
    /// Right stick after the deadzone, `-1..=1`, right and up positive.
    Pan(f32, f32),
    Action(Action),
    /// Preset 1–4 (the mute button held with a D-pad direction).
    Preset(u8),
    /// The stick moved but the camera has no PTZ. Sent once per push.
    NoPtz,
    Connected {
        name: String,
        kind: PadKind,
    },
    Disconnected {
        name: String,
    },
    /// A press-to-bind finished.
    Bound(Action, PadButton),
}

/// A connected controller.
#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub name: String,
    pub kind: PadKind,
}

/// Raw state for the settings page test view, all pads merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub pads: Vec<Pad>,
    /// Indexed by [`PadAxis::index`].
    pub axes: [f32; 6],
    pub pressed: BTreeSet<PadButton>,
}

#[derive(Default)]
struct PtzState {
    camera: Option<DeviceId>,
    sent: Option<PtzVelocity>,
    at: Duration,
    hinted: bool,
}

#[derive(Default)]
pub struct Controller {
    cfg: GamepadConfig,
    bindings: Bindings,
    pads: BTreeMap<PadId, Pad>,
    axes: BTreeMap<PadId, [f32; 6]>,
    pressed: BTreeSet<(PadId, PadButton)>,
    /// Presses whose release must be ignored (gated or used for binding).
    swallowed: BTreeSet<(PadId, PadButton)>,
    capture: Option<Action>,
    /// A preset fired while the mute button was held, so its release does not mute.
    chord_used: bool,
    ptz: PtzState,
}

impl Controller {
    pub fn new(cfg: GamepadConfig) -> Controller {
        let mut c = Controller::default();
        c.set_config(cfg);
        c
    }

    pub fn set_config(&mut self, cfg: GamepadConfig) {
        self.bindings = Bindings::from_config(&cfg.bindings);
        self.cfg = cfg;
    }

    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Waits for the next button press and binds it to `action` (`None` cancels).
    pub fn capture(&mut self, action: Option<Action>) {
        self.capture = action;
    }

    pub fn capturing(&self) -> Option<Action> {
        self.capture
    }

    pub fn live(&self) -> Live {
        let mut axes = [0.0f32; 6];
        for pad in self.axes.values() {
            for (i, v) in pad.iter().enumerate() {
                if v.abs() > axes[i].abs() {
                    axes[i] = *v;
                }
            }
        }
        Live {
            pads: self.pads.values().cloned().collect(),
            axes,
            pressed: self.pressed.iter().map(|(_, b)| *b).collect(),
        }
    }

    /// True while a stick or trigger is pushed or a move is running, so the UI keeps
    /// repainting to drive [`Controller::update`].
    pub fn busy(&self) -> bool {
        let live = self.live();
        self.ptz.sent.is_some()
            || stick(live.axes[0], live.axes[1], self.cfg.deadzone).is_some()
            || stick(live.axes[2], live.axes[3], self.cfg.deadzone).is_some()
            || live.axes[4] > TRIGGER_DEADZONE
            || live.axes[5] > TRIGGER_DEADZONE
    }

    /// Applies `events` and returns what to do this frame.
    pub fn update(&mut self, events: Vec<PadEvent>, ctx: &TickCtx) -> Vec<Command> {
        let active = self.cfg.enabled && (ctx.focused || self.cfg.background);
        let mut out = Vec::new();
        for event in events {
            self.event(event, active, &mut out);
        }
        self.tick_ptz(active, ctx, &mut out);
        if active {
            self.tick_view(&mut out);
        }
        out
    }

    fn event(&mut self, event: PadEvent, active: bool, out: &mut Vec<Command>) {
        match event {
            PadEvent::Connected { id, name, kind } => {
                let known = self.pads.contains_key(&id);
                if self.cfg.enabled && !known {
                    out.push(Command::Connected {
                        name: name.clone(),
                        kind,
                    });
                }
                self.pads.insert(id, Pad { name, kind });
            }
            PadEvent::Disconnected { id } => {
                let pad = self.pads.remove(&id);
                self.axes.remove(&id);
                self.pressed.retain(|(p, _)| *p != id);
                self.swallowed.retain(|(p, _)| *p != id);
                if let (true, Some(pad)) = (self.cfg.enabled, pad) {
                    out.push(Command::Disconnected { name: pad.name });
                }
            }
            PadEvent::Axis { id, axis, value } => {
                self.axes.entry(id).or_default()[axis.index()] = value;
            }
            PadEvent::Button {
                id,
                button,
                pressed,
            } => {
                let key = (id, button);
                if pressed {
                    if !self.pressed.insert(key) {
                        return; // repeat
                    }
                } else if !self.pressed.remove(&key) {
                    return;
                }
                if !pressed && self.swallowed.remove(&key) {
                    return;
                }
                if pressed && let Some(action) = self.capture.take() {
                    self.bindings.bind(action, button);
                    self.swallowed.insert(key);
                    out.push(Command::Bound(action, button));
                    return;
                }
                if !active {
                    if pressed {
                        self.swallowed.insert(key);
                    }
                    return;
                }
                if let Some(action) = self.bindings.action(button) {
                    self.button(action, pressed, out);
                }
            }
        }
    }

    fn button(&mut self, action: Action, pressed: bool, out: &mut Vec<Command>) {
        let mute = self.bindings.button(Action::Audio);
        let mute_held = self.pressed.iter().any(|(_, b)| *b == mute);
        match (action, pressed) {
            (Action::Audio, true) => self.chord_used = false,
            (Action::Audio, false) => {
                if !self.chord_used {
                    out.push(Command::Action(Action::Audio));
                }
            }
            (_, false) => {}
            (a, true) => match a.preset() {
                Some(n) if mute_held => {
                    self.chord_used = true;
                    out.push(Command::Preset(n));
                }
                _ => out.push(Command::Action(a)),
            },
        }
    }

    fn tick_ptz(&mut self, active: bool, ctx: &TickCtx, out: &mut Vec<Command>) {
        if self.ptz.camera != ctx.camera {
            if let (Some(old), Some(_)) = (self.ptz.camera.take(), self.ptz.sent.take()) {
                out.push(Command::PtzStop(old));
            }
            self.ptz.camera = ctx.camera.clone();
            self.ptz.hinted = false;
        }
        let live = self.live();
        let want = if active {
            self.velocity(live.axes[0], live.axes[1])
        } else {
            None
        };
        let Some(camera) = self.ptz.camera.clone() else {
            return;
        };
        let Some(v) = want else {
            self.ptz.hinted = false;
            if self.ptz.sent.take().is_some() {
                out.push(Command::PtzStop(camera));
            }
            return;
        };
        if !ctx.ptz {
            if !self.ptz.hinted {
                self.ptz.hinted = true;
                out.push(Command::NoPtz);
            }
            return;
        }
        let since = ctx.now.saturating_sub(self.ptz.at);
        let send = match self.ptz.sent {
            None => true,
            Some(prev) if prev != v => since >= MIN_GAP,
            Some(_) => since >= KEEPALIVE,
        };
        if send {
            self.ptz.sent = Some(v);
            self.ptz.at = ctx.now;
            out.push(Command::PtzMove(camera, v));
        }
    }

    fn tick_view(&self, out: &mut Vec<Command>) {
        let live = self.live();
        let trig = |v: f32| if v > TRIGGER_DEADZONE { v } else { 0.0 };
        let zoom = trig(live.axes[PadAxis::RightTrigger.index()])
            - trig(live.axes[PadAxis::LeftTrigger.index()]);
        if zoom != 0.0 {
            out.push(Command::Zoom(zoom.clamp(-1.0, 1.0)));
        }
        if let Some((x, y)) = stick(live.axes[2], live.axes[3], self.cfg.deadzone) {
            out.push(Command::Pan(x, self.flip(y)));
        }
    }

    fn flip(&self, y: f32) -> f32 {
        if self.cfg.invert_y { -y } else { y }
    }

    /// The PTZ velocity for the left stick, in 0.1 steps so small wobble is not a change.
    fn velocity(&self, x: f32, y: f32) -> Option<PtzVelocity> {
        let (x, y) = stick(x, y, self.cfg.deadzone)?;
        let speed = self.cfg.ptz_speed.clamp(0.1, 1.0);
        let q = |v: f32| (v * speed * 10.0).round() / 10.0;
        let v = PtzVelocity::clamped(q(x), q(self.flip(y)), 0.0);
        (v != PtzVelocity::default()).then_some(v)
    }
}

/// A stick past a radial deadzone, rescaled so the edge of the deadzone is 0 and full tilt
/// is 1. `None` inside the deadzone.
pub fn stick(x: f32, y: f32, deadzone: f32) -> Option<(f32, f32)> {
    let dz = deadzone.clamp(0.0, 0.9);
    let mag = x.hypot(y);
    if !mag.is_finite() || mag <= dz {
        return None;
    }
    let scaled = ((mag.min(1.0) - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    Some((x / mag * scaled, y / mag * scaled))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(s: &str) -> Option<DeviceId> {
        Some(DeviceId::lan(s))
    }

    fn ctx(ms: u64) -> TickCtx {
        TickCtx {
            now: Duration::from_millis(ms),
            focused: true,
            camera: cam("a"),
            ptz: true,
        }
    }

    fn axis(axis: PadAxis, value: f32) -> PadEvent {
        PadEvent::Axis { id: 0, axis, value }
    }

    fn left(x: f32, y: f32) -> Vec<PadEvent> {
        vec![axis(PadAxis::LeftX, x), axis(PadAxis::LeftY, y)]
    }

    fn btn(button: PadButton, pressed: bool) -> PadEvent {
        PadEvent::Button {
            id: 0,
            button,
            pressed,
        }
    }

    fn tap(c: &mut Controller, button: PadButton, t: &TickCtx) -> Vec<Command> {
        c.update(vec![btn(button, true), btn(button, false)], t)
    }

    fn moves(out: &[Command]) -> usize {
        out.iter()
            .filter(|c| matches!(c, Command::PtzMove(..)))
            .count()
    }

    #[test]
    fn deadzone_and_speed_shape_the_velocity() {
        let mut c = Controller::new(GamepadConfig {
            ptz_speed: 1.0,
            ..Default::default()
        });
        assert!(c.update(left(0.15, 0.0), &ctx(0)).is_empty());
        let out = c.update(left(1.0, 0.0), &ctx(10));
        assert_eq!(
            out,
            vec![Command::PtzMove(
                DeviceId::lan("a"),
                PtzVelocity::clamped(1.0, 0.0, 0.0)
            )]
        );
        assert_eq!(stick(0.2, 0.0, 0.2), None);
        let (x, _) = stick(0.6, 0.0, 0.2).unwrap();
        assert!((x - 0.5).abs() < 1e-6);
    }

    #[test]
    fn speed_setting_scales_and_invert_y_flips_tilt() {
        let cfg = GamepadConfig {
            ptz_speed: 0.5,
            invert_y: true,
            ..Default::default()
        };
        let mut c = Controller::new(cfg);
        let out = c.update(left(0.0, 1.0), &ctx(0));
        assert_eq!(
            out,
            vec![Command::PtzMove(
                DeviceId::lan("a"),
                PtzVelocity::clamped(0.0, -0.5, 0.0)
            )]
        );
    }

    #[test]
    fn moves_are_rate_limited_and_sent_only_on_change() {
        let mut c = Controller::new(GamepadConfig::default());
        let mut sent = 0;
        for i in 0..20u64 {
            // A new direction every 50 ms for one second.
            let x = if i % 2 == 0 { 1.0 } else { -1.0 };
            sent += moves(&c.update(left(x, 0.0), &ctx(i * 50)));
        }
        assert!(sent <= 5, "sent {sent} moves in one second");
        let mut c = Controller::new(GamepadConfig::default());
        let mut sent = 0;
        for i in 0..5u64 {
            sent += moves(&c.update(left(1.0, 0.0), &ctx(i * 80)));
        }
        assert_eq!(sent, 1, "a steady stick sends once until the keepalive");
        assert_eq!(moves(&c.update(vec![], &ctx(500))), 1, "keepalive resends");
    }

    #[test]
    fn release_stops_at_once() {
        let mut c = Controller::new(GamepadConfig::default());
        c.update(left(1.0, 0.0), &ctx(0));
        let out = c.update(left(0.0, 0.0), &ctx(20));
        assert_eq!(out, vec![Command::PtzStop(DeviceId::lan("a"))]);
        assert!(c.update(vec![], &ctx(40)).is_empty(), "stop is sent once");
    }

    #[test]
    fn camera_change_stops_the_old_camera() {
        let mut c = Controller::new(GamepadConfig::default());
        c.update(left(1.0, 0.0), &ctx(0));
        let out = c.update(
            vec![],
            &TickCtx {
                camera: cam("b"),
                ..ctx(20)
            },
        );
        assert_eq!(out[0], Command::PtzStop(DeviceId::lan("a")));
        assert!(matches!(&out[1], Command::PtzMove(id, _) if *id == DeviceId::lan("b")));
    }

    #[test]
    fn focus_loss_stops_and_gates_buttons() {
        let mut c = Controller::new(GamepadConfig::default());
        c.update(left(1.0, 0.0), &ctx(0));
        let away = TickCtx {
            focused: false,
            ..ctx(20)
        };
        assert_eq!(
            c.update(vec![], &away),
            vec![Command::PtzStop(DeviceId::lan("a"))]
        );
        assert!(tap(&mut c, PadButton::West, &away).is_empty());
        // A press while away is not finished by a release after focus returns.
        c.update(vec![btn(PadButton::North, true)], &away);
        let back = c.update(
            vec![btn(PadButton::North, false), axis(PadAxis::LeftX, 0.0)],
            &ctx(40),
        );
        assert!(back.is_empty());
    }

    #[test]
    fn background_option_keeps_working_unfocused() {
        let mut c = Controller::new(GamepadConfig {
            background: true,
            ..Default::default()
        });
        let away = TickCtx {
            focused: false,
            ..ctx(0)
        };
        assert_eq!(
            tap(&mut c, PadButton::West, &away),
            vec![Command::Action(Action::Snapshot)]
        );
    }

    #[test]
    fn camera_without_ptz_hints_once_and_never_moves() {
        let mut c = Controller::new(GamepadConfig::default());
        let flat = TickCtx {
            ptz: false,
            ..ctx(0)
        };
        assert_eq!(c.update(left(1.0, 0.0), &flat), vec![Command::NoPtz]);
        assert!(
            c.update(
                vec![],
                &TickCtx {
                    now: Duration::from_secs(2),
                    ..flat.clone()
                }
            )
            .is_empty()
        );
        assert!(c.update(left(0.0, 0.0), &flat).is_empty());
        assert_eq!(c.update(left(0.0, 1.0), &flat), vec![Command::NoPtz]);
    }

    #[test]
    fn buttons_map_to_actions() {
        let mut c = Controller::new(GamepadConfig::default());
        let t = ctx(0);
        assert_eq!(
            tap(&mut c, PadButton::South, &t),
            vec![Command::Action(Action::Fullscreen)]
        );
        assert_eq!(
            tap(&mut c, PadButton::East, &t),
            vec![Command::Action(Action::Back)]
        );
        assert_eq!(
            tap(&mut c, PadButton::RightBumper, &t),
            vec![Command::Action(Action::Next)]
        );
        assert_eq!(
            tap(&mut c, PadButton::DPadUp, &t),
            vec![Command::Action(Action::Up)]
        );
        assert_eq!(
            tap(&mut c, PadButton::North, &t),
            vec![Command::Action(Action::Audio)]
        );
        assert!(tap(&mut c, PadButton::LeftStick, &t).is_empty());
    }

    #[test]
    fn mute_held_with_dpad_recalls_presets() {
        let mut c = Controller::new(GamepadConfig::default());
        let t = ctx(0);
        assert!(c.update(vec![btn(PadButton::North, true)], &t).is_empty());
        assert_eq!(
            tap(&mut c, PadButton::DPadRight, &t),
            vec![Command::Preset(2)]
        );
        assert_eq!(
            tap(&mut c, PadButton::DPadLeft, &t),
            vec![Command::Preset(4)]
        );
        assert!(
            c.update(vec![btn(PadButton::North, false)], &t).is_empty(),
            "no mute after a chord"
        );
    }

    #[test]
    fn triggers_zoom_and_right_stick_pans() {
        let mut c = Controller::new(GamepadConfig::default());
        let out = c.update(
            vec![axis(PadAxis::RightTrigger, 1.0), axis(PadAxis::RightX, 1.0)],
            &TickCtx {
                camera: None,
                ..ctx(0)
            },
        );
        assert_eq!(out, vec![Command::Zoom(1.0), Command::Pan(1.0, 0.0)]);
        let out = c.update(
            vec![
                axis(PadAxis::RightTrigger, 0.05),
                axis(PadAxis::RightX, 0.0),
            ],
            &ctx(10),
        );
        assert!(out.is_empty());
    }

    #[test]
    fn hot_plug_reports_and_resets_the_pad() {
        let mut c = Controller::new(GamepadConfig::default());
        let joined = PadEvent::Connected {
            id: 3,
            name: "Xbox Controller".into(),
            kind: PadKind::Xbox,
        };
        let out = c.update(vec![joined], &ctx(0));
        assert_eq!(
            out,
            vec![Command::Connected {
                name: "Xbox Controller".into(),
                kind: PadKind::Xbox
            }]
        );
        assert_eq!(c.live().pads.len(), 1);
        let again = PadEvent::Connected {
            id: 3,
            name: "Xbox Controller".into(),
            kind: PadKind::Xbox,
        };
        assert!(c.update(vec![again], &ctx(5)).is_empty(), "no second toast");
        let push = PadEvent::Axis {
            id: 3,
            axis: PadAxis::LeftX,
            value: 1.0,
        };
        assert_eq!(moves(&c.update(vec![push], &ctx(10))), 1);
        let out = c.update(vec![PadEvent::Disconnected { id: 3 }], &ctx(20));
        assert_eq!(
            out,
            vec![
                Command::Disconnected {
                    name: "Xbox Controller".into()
                },
                Command::PtzStop(DeviceId::lan("a")),
            ]
        );
        assert!(c.live().pads.is_empty());
    }

    #[test]
    fn disabled_is_silent_but_still_tracks_the_live_view() {
        let mut c = Controller::new(GamepadConfig {
            enabled: false,
            ..Default::default()
        });
        let joined = PadEvent::Connected {
            id: 0,
            name: "DualSense".into(),
            kind: PadKind::PlayStation,
        };
        let mut events = vec![joined, btn(PadButton::South, true)];
        events.extend(left(1.0, 0.0));
        assert!(c.update(events, &ctx(0)).is_empty());
        let live = c.live();
        assert_eq!(live.pads.len(), 1);
        assert!(live.pressed.contains(&PadButton::South));
        assert_eq!(live.axes[0], 1.0);
    }

    #[test]
    fn capture_binds_the_next_press() {
        let mut c = Controller::new(GamepadConfig::default());
        c.capture(Some(Action::Snapshot));
        let t = ctx(0);
        assert_eq!(
            tap(&mut c, PadButton::RightStick, &t),
            vec![Command::Bound(Action::Snapshot, PadButton::RightStick)]
        );
        assert_eq!(c.capturing(), None);
        assert_eq!(
            tap(&mut c, PadButton::RightStick, &t),
            vec![Command::Action(Action::Snapshot)]
        );
        assert!(tap(&mut c, PadButton::West, &t).is_empty());
    }
}
