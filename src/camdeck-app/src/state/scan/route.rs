//! The stops of a running scan: a fixed preset list or an adaptive sweep.

use camdeck_pano::geom::Thumb;
use camdeck_pano::manifest::{Anchor, Pulse, ShiftPx};

use super::plan::{NumberedPreset, PlanKind, ScanPlan};
use super::sweep::Sweep;
use super::types::ScanStep;

/// One move of the route and what to do after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stop {
    pub step: ScanStep,
    pub anchor: Anchor,
    pub pulse: Option<Pulse>,
    /// Take a frame after the move.
    pub capture: bool,
    /// Write that frame (false for steps the user asked to skip).
    pub save: bool,
    /// Plan step number for `skipped_steps`.
    pub step_no: u32,
    /// A failed move is sent again instead of skipped.
    pub retry_on_error: bool,
}

/// What the route made of a captured frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Verdict {
    /// Worth writing (not a duplicate at an end stop).
    pub keep: bool,
    pub measured_shift: Option<ShiftPx>,
}

/// Preset mode: visit the list in order.
#[derive(Clone, Debug)]
pub(crate) struct PresetRoute {
    stops: Vec<NumberedPreset>,
    next: usize,
}

impl PresetRoute {
    fn next(&mut self) -> Option<Stop> {
        let p = self.stops.get(self.next)?;
        self.next += 1;
        Some(Stop {
            step: ScanStep::Preset(p.id.clone()),
            anchor: Anchor::Preset(p.number),
            pulse: None,
            capture: true,
            save: true,
            step_no: u32::try_from(self.next).unwrap_or(u32::MAX),
            retry_on_error: false,
        })
    }
}

/// The stops of a running scan.
#[derive(Clone, Debug)]
pub(crate) enum Route {
    Presets(PresetRoute),
    Sweep(Box<Sweep>),
}

impl Route {
    pub fn new(plan: &ScanPlan) -> Self {
        match &plan.kind {
            PlanKind::Presets(stops) => Self::Presets(PresetRoute {
                stops: stops.clone(),
                next: 0,
            }),
            PlanKind::Relative(r) => Self::Sweep(Box::new(Sweep::new(
                plan.home.clone(),
                r,
                plan.hfov_prior_deg,
            ))),
        }
    }

    /// The next stop, or `None` when the route is done.
    pub fn next(&mut self) -> Option<Stop> {
        match self {
            Self::Presets(r) => r.next(),
            Self::Sweep(s) => s.next(),
        }
    }

    /// Judges a still frame taken after the last stop.
    pub fn on_frame(&mut self, thumb: &Thumb) -> Verdict {
        match self {
            Self::Presets(_) => Verdict {
                keep: true,
                measured_shift: None,
            },
            Self::Sweep(s) => s.on_frame(thumb),
        }
    }
}
