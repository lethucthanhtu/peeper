//! The relative timed sweep (ADR-0046 section 3c).
//!
//! The camera starts at its home preset and pans in open-loop pulses. Each frame is compared
//! with the one before on thumbnails, so the pulse length adapts until one pulse moves about
//! 65% of a frame. A row ends when the view closes the circle (360° cameras) or two pulses in a
//! row barely move the picture (an end stop). A row that hits an end stop going right goes home
//! and sweeps left as well. A second row tilts down and sweeps back as far as the first row went.

use camdeck_core::traits::PtzVelocity;
use camdeck_pano::geom::{Thumb, thumb_shift};
use camdeck_pano::manifest::{Anchor, Pulse, ShiftPx};

use super::plan::{NumberedPreset, RelativePlan};
use super::route::{Stop, Verdict};
use super::types::ScanStep;

/// Share of a frame one pulse should move.
const TARGET_STEP: f64 = 0.65;
/// Length of the first pulse, which measures the camera's speed.
const PROBE_MS: u32 = 400;
/// Shortest and longest pulse.
const PULSE_MS: (u32, u32) = (200, 4000);
/// A pulse that moves less than this share of a frame did not move the camera.
const SMALL_STEP: f64 = 0.03;
/// Small pulses in a row that mean an end stop.
const END_STOP_PULSES: u8 = 2;
/// Least correlation for a measured shift to count.
const MIN_NCC: f64 = 0.5;
/// Correlation with the row's first frame that closes the circle.
const CLOSE_NCC: f64 = 0.8;
/// Least estimated travel before a closure is looked for.
const CLOSE_MIN_DEG: f64 = 270.0;
/// Most shift searched between neighbouring frames, as a share of the thumbnail.
const MAX_DX: f64 = 0.6;
const MAX_DY: f64 = 0.2;
/// Length of the tilt pulse between rows.
const TILT_MS: u32 = 400;

/// What the sweep does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Go to the home preset.
    Start,
    /// Pan pulses along the row.
    Pulsing,
    /// The row hit an end stop going right: go home, then sweep left.
    ReturnHome,
    /// Tilt down to the next row.
    Tilt,
    /// Nothing left.
    Done,
}

/// What the last stop was, to read its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    Home,
    Pan,
    Tilt,
    None,
}

/// A relative sweep in progress.
#[derive(Clone, Debug)]
pub(crate) struct Sweep {
    home: NumberedPreset,
    rows: u8,
    skip_steps: Vec<u32>,
    speed: f32,
    hfov_deg: f64,
    state: State,
    last: Last,
    row: u8,
    /// `1.0` pans right, `-1.0` left.
    dir: f32,
    /// The first row already went back home to sweep left.
    reversed: bool,
    pulse_ms: u32,
    probe: bool,
    step_no: u32,
    /// Pulses sent since the camera was last at home.
    since_home: Vec<Pulse>,
    prev: Option<Thumb>,
    home_thumb: Option<Thumb>,
    row_start: Option<Thumb>,
    /// Frames travelled on this leg.
    travel: f64,
    /// Frames the first row covered, both legs together.
    row1_span: f64,
    small: u8,
}

impl Sweep {
    pub fn new(home: NumberedPreset, plan: &RelativePlan, hfov_deg: f64) -> Self {
        Self {
            home,
            rows: plan.rows,
            skip_steps: plan.skip_steps.clone(),
            speed: plan.speed,
            hfov_deg,
            state: State::Start,
            last: Last::None,
            row: 1,
            dir: 1.0,
            reversed: false,
            pulse_ms: PROBE_MS,
            probe: true,
            step_no: 0,
            since_home: Vec::new(),
            prev: None,
            home_thumb: None,
            row_start: None,
            travel: 0.0,
            row1_span: 0.0,
            small: 0,
        }
    }

    fn home_stop(&self, capture: bool) -> Stop {
        Stop {
            step: ScanStep::Preset(self.home.id.clone()),
            anchor: Anchor::Preset(self.home.number),
            pulse: None,
            capture,
            save: capture,
            step_no: 0,
            retry_on_error: true,
        }
    }

    fn pulse_stop(&mut self, pulse: Pulse, save: bool) -> Stop {
        self.since_home.push(pulse);
        Stop {
            step: ScanStep::Pulse {
                velocity: PtzVelocity {
                    pan: pulse.pan,
                    tilt: pulse.tilt,
                    zoom: 0.0,
                },
                millis: pulse.millis,
            },
            anchor: Anchor::Pulses {
                from: Box::new(Anchor::Preset(self.home.number)),
                list: self.since_home.clone(),
            },
            pulse: Some(pulse),
            capture: true,
            save,
            step_no: self.step_no,
            retry_on_error: true,
        }
    }

    /// The next stop, or `None` when the sweep is done.
    pub fn next(&mut self) -> Option<Stop> {
        match self.state {
            State::Done => None,
            State::Start => {
                self.last = Last::Home;
                Some(self.home_stop(true))
            }
            State::ReturnHome => {
                self.last = Last::None;
                self.since_home.clear();
                self.prev = self.home_thumb.clone();
                self.state = State::Pulsing;
                Some(self.home_stop(false))
            }
            State::Pulsing => {
                self.last = Last::Pan;
                self.step_no += 1;
                let save = !self.skip_steps.contains(&self.step_no);
                let pulse = Pulse {
                    pan: self.dir * self.speed,
                    tilt: 0.0,
                    millis: self.pulse_ms,
                };
                Some(self.pulse_stop(pulse, save))
            }
            State::Tilt => {
                self.last = Last::Tilt;
                let pulse = Pulse {
                    pan: 0.0,
                    tilt: -self.speed,
                    millis: TILT_MS,
                };
                Some(self.pulse_stop(pulse, true))
            }
        }
    }

    /// Reads the frame taken after the last stop.
    pub fn on_frame(&mut self, thumb: &Thumb) -> Verdict {
        match std::mem::replace(&mut self.last, Last::None) {
            Last::Home => {
                self.home_thumb = Some(thumb.clone());
                self.start_leg(thumb);
                keep(None)
            }
            Last::Tilt => {
                self.start_leg(thumb);
                keep(None)
            }
            Last::Pan => self.on_pan_frame(thumb),
            Last::None => keep(None),
        }
    }

    fn start_leg(&mut self, thumb: &Thumb) {
        self.prev = Some(thumb.clone());
        self.row_start = Some(thumb.clone());
        self.travel = 0.0;
        self.small = 0;
        self.state = State::Pulsing;
    }

    fn on_pan_frame(&mut self, thumb: &Thumb) -> Verdict {
        let shift = self
            .prev
            .as_ref()
            .and_then(|prev| thumb_shift(prev, thumb, MAX_DX, MAX_DY))
            .filter(|s| s.ncc >= MIN_NCC);
        let measured_shift = shift.map(|s| ShiftPx {
            dx: f64::from(s.dx),
            dy: f64::from(s.dy),
        });
        // Share of a frame moved in the pan direction; with no match the pulse most likely
        // moved about as far as asked.
        let step = shift.map_or(TARGET_STEP, |s| {
            f64::from(s.dx) / thumb.width as f64 * f64::from(self.dir)
        });
        if step < SMALL_STEP {
            self.small += 1;
            if self.probe {
                self.pulse_ms = (self.pulse_ms * 2).min(PULSE_MS.1);
            }
            if self.small >= END_STOP_PULSES {
                self.end_leg(true);
            }
            return Verdict {
                keep: false,
                measured_shift,
            };
        }
        self.small = 0;
        if shift.is_some() {
            let per_ms = step / f64::from(self.pulse_ms);
            let wanted = (TARGET_STEP / per_ms).round();
            self.pulse_ms = (wanted as u32).clamp(PULSE_MS.0, PULSE_MS.1);
            self.probe = false;
        }
        self.travel += step;
        self.prev = Some(thumb.clone());
        if self.leg_closed(thumb) {
            self.end_leg(false);
        }
        Verdict {
            keep: true,
            measured_shift,
        }
    }

    /// The leg came round to its first view, or the second row went as far as the first.
    fn leg_closed(&self, thumb: &Thumb) -> bool {
        if self.row > 1 && self.travel >= self.row1_span {
            return true;
        }
        let degrees = self.travel * self.hfov_deg;
        if degrees >= 360.0 + self.hfov_deg {
            return true;
        }
        degrees >= CLOSE_MIN_DEG
            && self
                .row_start
                .as_ref()
                .and_then(|start| thumb_shift(start, thumb, MAX_DX, MAX_DY))
                .is_some_and(|s| s.ncc >= CLOSE_NCC)
    }

    fn end_leg(&mut self, end_stop: bool) {
        if self.row == 1 {
            self.row1_span += self.travel;
            if end_stop && !self.reversed {
                self.reversed = true;
                self.dir = -self.dir;
                self.travel = 0.0;
                self.small = 0;
                self.state = State::ReturnHome;
                return;
            }
        }
        if self.row < self.rows {
            self.row += 1;
            self.dir = -self.dir;
            self.state = State::Tilt;
        } else {
            self.state = State::Done;
        }
    }
}

fn keep(measured_shift: Option<ShiftPx>) -> Verdict {
    Verdict {
        keep: true,
        measured_shift,
    }
}
