//! Position planning (ADR-0046 section 3): which stops a scan visits.
//!
//! Preset mode (3a) visits ticked presets; the relative timed sweep (3c) pulses from the home
//! preset and adapts as it goes, so its plan only holds the settings. The absolute grid (3b)
//! needs `Ptz::absolute_move`, which no adapter has yet.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;
use camdeck_pano::manifest::ScanMode;

use super::budget::ScanBudget;

/// Positioning moves a plan may hold: the scan budget minus the park.
pub const MAX_STOPS: usize = ScanBudget::MOVES_PER_SCAN as usize - 1;
/// Default horizontal field of view assumed for travel estimates.
pub const DEFAULT_HFOV_DEG: f64 = 90.0;
/// Allowed range of the field of view prior.
pub const HFOV_RANGE_DEG: (f64, f64) = (40.0, 120.0);
/// Most rows a relative sweep may have.
pub const MAX_ROWS: u8 = 2;
/// Rough time per stop (move, settle, capture, cooldown), for the summary.
const SECS_PER_STOP: u32 = 7;

/// What the user chose in the scan dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanConfig {
    /// The camera's presets, in the order the device lists them.
    pub presets: Vec<PresetId>,
    /// The preset the camera starts from and parks at.
    pub home: PresetId,
    /// Mode-specific choices.
    pub mode: ConfigMode,
    /// Horizontal field of view prior in degrees, clamped to [`HFOV_RANGE_DEG`].
    pub hfov_prior_deg: f64,
}

/// Mode-specific choices of [`ScanConfig`].
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigMode {
    /// Visit these presets.
    Presets {
        /// The ticked presets.
        stops: Vec<PresetId>,
    },
    /// Pulse-sweep from home.
    Relative {
        /// One or two rows.
        rows: u8,
        /// Step numbers (1 = first pulse) whose frames are not saved.
        skip_steps: Vec<u32>,
    },
}

/// A preset with its number for the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberedPreset {
    /// The device's preset id.
    pub id: PresetId,
    /// The preset number written to the manifest.
    pub number: u32,
}

/// The settings of a relative sweep.
#[derive(Clone, Debug, PartialEq)]
pub struct RelativePlan {
    /// One or two rows.
    pub rows: u8,
    /// Step numbers whose frames are not saved.
    pub skip_steps: Vec<u32>,
    /// Pan and tilt speed of each pulse, `0..=1`.
    pub speed: f32,
}

/// What to visit.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanKind {
    /// Visit these presets in order.
    Presets(Vec<NumberedPreset>),
    /// Sweep with pulses.
    Relative(RelativePlan),
}

/// A checked plan, ready for [`super::ScanInput::Start`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScanPlan {
    /// Start and park preset.
    pub home: NumberedPreset,
    /// What to visit.
    pub kind: PlanKind,
    /// Horizontal field of view prior in degrees.
    pub hfov_prior_deg: f64,
    /// More presets were ticked than the budget allows; the rest were dropped.
    pub truncated: bool,
    /// What the camera could do when the plan was made; the start checks it again.
    pub caps: PtzCaps,
}

/// Why no plan could be made.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// The camera has no presets, so there is no home to park at.
    #[error("this camera has no presets to start from and park at")]
    NoPresets,
    /// The home preset is not on the camera.
    #[error("the home preset is not on this camera")]
    HomeMissing,
    /// A ticked preset is not on the camera.
    #[error("a ticked preset is not on this camera")]
    StopMissing,
    /// Nothing ticked.
    #[error("tick at least one preset")]
    NoStops,
    /// Relative mode needs continuous moves.
    #[error("this camera cannot do continuous moves")]
    NoContinuous,
    /// Row count outside `1..=MAX_ROWS`.
    #[error("one or two rows")]
    BadRows,
}

/// Rough cost of a plan, for the dialog's summary line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanSummary {
    /// Moves the scan will send at most, the park included.
    pub moves: u32,
    /// Rough duration in seconds.
    pub secs: u32,
}

/// The capability check (ADR-0046 section 2): the camera has presets, so it can park, and
/// either continuous moves (relative mode) or at least two presets (preset mode).
pub fn can_scan(caps: &PtzCaps, preset_count: usize) -> bool {
    caps.presets && preset_count >= 1 && (caps.continuous || preset_count >= 2)
}

/// Number used in the manifest for the preset at `index` of the device list: its id when the
/// id is a number, its 1-based place otherwise.
fn number_of(presets: &[PresetId], id: &PresetId) -> Option<u32> {
    let index = presets.iter().position(|p| p == id)?;
    Some(
        id.as_str()
            .parse::<u32>()
            .unwrap_or_else(|_| u32::try_from(index + 1).unwrap_or(u32::MAX)),
    )
}

/// Builds a plan from the dialog's choices.
pub fn plan(caps: &PtzCaps, cfg: &ScanConfig) -> Result<ScanPlan, PlanError> {
    if !caps.presets || cfg.presets.is_empty() {
        return Err(PlanError::NoPresets);
    }
    let home = NumberedPreset {
        number: number_of(&cfg.presets, &cfg.home).ok_or(PlanError::HomeMissing)?,
        id: cfg.home.clone(),
    };
    let hfov_prior_deg = cfg.hfov_prior_deg.clamp(HFOV_RANGE_DEG.0, HFOV_RANGE_DEG.1);
    match &cfg.mode {
        ConfigMode::Presets { stops } => {
            let mut numbered = Vec::with_capacity(stops.len());
            for id in stops {
                let number = number_of(&cfg.presets, id).ok_or(PlanError::StopMissing)?;
                if !numbered.iter().any(|p: &NumberedPreset| p.id == *id) {
                    numbered.push(NumberedPreset {
                        id: id.clone(),
                        number,
                    });
                }
            }
            if numbered.is_empty() {
                return Err(PlanError::NoStops);
            }
            let mut ordered = nearest_first(numbered, home.number);
            let truncated = ordered.len() > MAX_STOPS;
            ordered.truncate(MAX_STOPS);
            Ok(ScanPlan {
                home,
                kind: PlanKind::Presets(ordered),
                hfov_prior_deg,
                truncated,
                caps: *caps,
            })
        }
        ConfigMode::Relative { rows, skip_steps } => {
            if !caps.continuous {
                return Err(PlanError::NoContinuous);
            }
            if !(1..=MAX_ROWS).contains(rows) {
                return Err(PlanError::BadRows);
            }
            Ok(ScanPlan {
                home,
                kind: PlanKind::Relative(RelativePlan {
                    rows: *rows,
                    skip_steps: skip_steps.clone(),
                    speed: 0.5,
                }),
                hfov_prior_deg,
                truncated: false,
                caps: *caps,
            })
        }
    }
}

/// Nearest-neighbour order by preset number, starting from `home`.
fn nearest_first(mut left: Vec<NumberedPreset>, home: u32) -> Vec<NumberedPreset> {
    let mut out = Vec::with_capacity(left.len());
    let mut at = home;
    while !left.is_empty() {
        let mut best = 0;
        for (i, p) in left.iter().enumerate() {
            let key = (p.number.abs_diff(at), p.number);
            let best_p = &left[best];
            if key < (best_p.number.abs_diff(at), best_p.number) {
                best = i;
            }
        }
        let next = left.swap_remove(best);
        at = next.number;
        out.push(next);
    }
    out
}

impl ScanPlan {
    /// The manifest's mode.
    pub fn mode(&self) -> ScanMode {
        match self.kind {
            PlanKind::Presets(_) => ScanMode::Preset,
            PlanKind::Relative(_) => ScanMode::Relative,
        }
    }

    /// Rough cost for the dialog: positioning moves plus the park, about 7 s each.
    pub fn summary(&self) -> PlanSummary {
        let stops = match &self.kind {
            PlanKind::Presets(list) => list.len(),
            PlanKind::Relative(r) => {
                // Home, the probe, then 65% of a frame per pulse round the circle, per row.
                let per_row = (360.0 / (0.65 * self.hfov_prior_deg)).ceil() as usize + 1;
                1 + per_row * usize::from(r.rows) + usize::from(r.rows) - 1
            }
        }
        .min(MAX_STOPS);
        let moves = u32::try_from(stops + 1).unwrap_or(u32::MAX);
        PlanSummary {
            moves,
            secs: moves * SECS_PER_STOP,
        }
    }
}
