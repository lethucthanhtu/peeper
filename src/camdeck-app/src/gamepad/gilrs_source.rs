//! The real [`PadSource`]: a thread owns `gilrs` and blocks on it with a timeout, so there is
//! no busy loop. Each event wakes the UI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use gilrs::{Axis, Button, EventType, Gilrs};

use super::{PadAxis, PadButton, PadEvent, PadKind, PadSource};

/// How long the thread blocks before it checks the stop flag.
const WAIT: Duration = Duration::from_millis(100);

pub struct GilrsSource {
    rx: Receiver<PadEvent>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GilrsSource {
    /// Starts the input thread. `wake` is called after each event (the UI repaint).
    /// When gilrs cannot start, the source just stays empty.
    pub fn spawn(wake: impl Fn() + Send + 'static) -> GilrsSource {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("gamepad".into())
            .spawn(move || run(tx, flag, wake))
            .map_err(|e| tracing::warn!(error = %e, "gamepad thread did not start"))
            .ok();
        GilrsSource { rx, stop, thread }
    }
}

impl PadSource for GilrsSource {
    fn poll(&mut self) -> Vec<PadEvent> {
        self.rx.try_iter().collect()
    }
}

impl Drop for GilrsSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(tx: Sender<PadEvent>, stop: Arc<AtomicBool>, wake: impl Fn()) {
    let mut gilrs = match Gilrs::new() {
        Ok(g) => g,
        Err(e) => {
            tracing::warn!(error = %e, "gamepad input unavailable");
            return;
        }
    };
    let send = |ev: PadEvent| {
        let ok = tx.send(ev).is_ok();
        wake();
        ok
    };
    for (id, pad) in gilrs.gamepads() {
        if !send(connected(id.into(), pad.name())) {
            return;
        }
    }
    while !stop.load(Ordering::Relaxed) {
        let Some(ev) = gilrs.next_event_blocking(Some(WAIT)) else {
            continue;
        };
        let id: usize = ev.id.into();
        let out = match ev.event {
            EventType::Connected => Some(connected(id, gilrs.gamepad(ev.id).name())),
            EventType::Disconnected => Some(PadEvent::Disconnected { id }),
            EventType::ButtonPressed(b, _) => button(b).map(|button| PadEvent::Button {
                id,
                button,
                pressed: true,
            }),
            EventType::ButtonReleased(b, _) => button(b).map(|button| PadEvent::Button {
                id,
                button,
                pressed: false,
            }),
            EventType::ButtonChanged(b, value, _) => {
                trigger(b).map(|axis| PadEvent::Axis { id, axis, value })
            }
            EventType::AxisChanged(a, value, _) => {
                axis(a).map(|axis| PadEvent::Axis { id, axis, value })
            }
            _ => None,
        };
        if let Some(out) = out
            && !send(out)
        {
            return;
        }
    }
}

fn connected(id: usize, name: &str) -> PadEvent {
    PadEvent::Connected {
        id,
        name: name.to_owned(),
        kind: PadKind::from_name(name),
    }
}

/// gilrs calls the bumpers `LeftTrigger`/`RightTrigger` and the analog triggers `…2`.
fn button(b: Button) -> Option<PadButton> {
    Some(match b {
        Button::South => PadButton::South,
        Button::East => PadButton::East,
        Button::West => PadButton::West,
        Button::North => PadButton::North,
        Button::LeftTrigger => PadButton::LeftBumper,
        Button::RightTrigger => PadButton::RightBumper,
        Button::Select => PadButton::Select,
        Button::Start => PadButton::Start,
        Button::LeftThumb => PadButton::LeftStick,
        Button::RightThumb => PadButton::RightStick,
        Button::DPadUp => PadButton::DPadUp,
        Button::DPadDown => PadButton::DPadDown,
        Button::DPadLeft => PadButton::DPadLeft,
        Button::DPadRight => PadButton::DPadRight,
        _ => return None,
    })
}

fn trigger(b: Button) -> Option<PadAxis> {
    match b {
        Button::LeftTrigger2 => Some(PadAxis::LeftTrigger),
        Button::RightTrigger2 => Some(PadAxis::RightTrigger),
        _ => None,
    }
}

fn axis(a: Axis) -> Option<PadAxis> {
    match a {
        Axis::LeftStickX => Some(PadAxis::LeftX),
        Axis::LeftStickY => Some(PadAxis::LeftY),
        Axis::RightStickX => Some(PadAxis::RightX),
        Axis::RightStickY => Some(PadAxis::RightY),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gilrs_names_map_to_pad_positions() {
        assert_eq!(button(Button::LeftTrigger), Some(PadButton::LeftBumper));
        assert_eq!(button(Button::Mode), None);
        assert_eq!(trigger(Button::RightTrigger2), Some(PadAxis::RightTrigger));
        assert_eq!(trigger(Button::South), None);
        assert_eq!(axis(Axis::RightStickY), Some(PadAxis::RightY));
        assert_eq!(axis(Axis::DPadX), None);
    }
}
