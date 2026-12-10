//! What the scan dialog has collected so far: the mode, the ticked positions and the home
//! position. It lives in egui's temporary memory while the dialog is open, so the app state
//! only sees the finished plan.

use eframe::egui;

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;

use crate::state::scan::{
    ConfigMode, DEFAULT_HFOV_DEG, MAX_ROWS, MAX_STOPS, PlanError, ScanConfig, ScanPlan, plan,
};

/// How the camera is to be scanned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Visit the ticked saved positions.
    Presets,
    /// Turn step by step from the home position.
    Sweep,
}

/// The dialog's choices for one camera.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    /// The camera the choices are for; a draft of another camera is dropped.
    device: DeviceId,
    /// How to scan.
    pub(super) mode: Mode,
    /// The ticked positions of the Presets mode.
    pub(super) ticked: Vec<PresetId>,
    /// Where the scan starts and the camera parks; `None` until chosen.
    pub(super) home: Option<PresetId>,
    /// Rows of the sweep, `1..=MAX_ROWS`.
    pub(super) rows: u8,
    /// Steps to leave out of the sweep, as typed: numbers split by commas.
    pub(super) skip: String,
}

/// Where the draft is kept in egui's memory.
fn slot() -> egui::Id {
    egui::Id::unique("camdeck.ptz.scan.draft")
}

impl Draft {
    /// The first choices for a camera: every position ticked up to the cap, the first as home.
    pub(super) fn new(device: &DeviceId, list: &[Preset], caps: &PtzCaps) -> Self {
        Self {
            device: device.clone(),
            mode: if list.len() >= 2 {
                Mode::Presets
            } else if caps.continuous {
                Mode::Sweep
            } else {
                Mode::Presets
            },
            ticked: list.iter().take(MAX_STOPS).map(|p| p.id.clone()).collect(),
            home: list.first().map(|p| p.id.clone()),
            rows: 1,
            skip: String::new(),
        }
    }

    /// The draft kept for `device`, or a new one.
    pub(super) fn load(
        ctx: &egui::Context,
        device: &DeviceId,
        list: &[Preset],
        caps: &PtzCaps,
    ) -> Self {
        ctx.data_mut(|d| d.get_temp::<Self>(slot()))
            .filter(|d| &d.device == device)
            .unwrap_or_else(|| Self::new(device, list, caps))
    }

    /// Keeps the draft for the next frame.
    pub(super) fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(slot(), self));
    }

    /// Forgets the draft; the next dialog starts fresh.
    pub(super) fn clear(ctx: &egui::Context) {
        ctx.data_mut(|d| d.remove::<Self>(slot()));
    }

    /// Ticks or unticks a position. A tick over the cap is ignored.
    pub(super) fn set_ticked(&mut self, id: &PresetId, on: bool) {
        let at = self.ticked.iter().position(|t| t == id);
        match (on, at) {
            (true, None) if self.ticked.len() < MAX_STOPS => self.ticked.push(id.clone()),
            (false, Some(i)) => {
                self.ticked.remove(i);
            }
            _ => {}
        }
    }

    /// The step numbers typed into the skip field; anything that is not a number is ignored.
    fn skip_steps(&self) -> Vec<u32> {
        self.skip
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect()
    }

    /// The plan these choices make, or why there is none.
    pub(super) fn plan(&self, caps: &PtzCaps, list: &[Preset]) -> Result<ScanPlan, PlanError> {
        let home = self.home.clone().ok_or(PlanError::HomeMissing)?;
        let mode = match self.mode {
            Mode::Presets => ConfigMode::Presets {
                // In the camera's own order, not the order of the ticks.
                stops: list
                    .iter()
                    .filter(|p| self.ticked.contains(&p.id))
                    .map(|p| p.id.clone())
                    .collect(),
            },
            Mode::Sweep => ConfigMode::Relative {
                rows: self.rows.clamp(1, MAX_ROWS),
                skip_steps: self.skip_steps(),
            },
        };
        plan(
            caps,
            &ScanConfig {
                presets: list.iter().map(|p| p.id.clone()).collect(),
                home,
                mode,
                hfov_prior_deg: DEFAULT_HFOV_DEG,
            },
        )
    }
}

/// The plan the scan dialog starts with for `device`: its first saved position as home, every
/// position up to the cap, or a sweep from home when the camera has fewer than two. `None` when
/// the camera has no usable plan. Used by "Sweep PTZ cameras first" on the Map screen.
pub(in crate::ui) fn default_plan(
    device: &DeviceId,
    list: &[Preset],
    caps: &PtzCaps,
) -> Option<ScanPlan> {
    Draft::new(device, list, caps).plan(caps, list).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: usize) -> Vec<Preset> {
        (1..=n)
            .map(|i| Preset {
                id: PresetId::new(i.to_string()),
                name: format!("Spot {i}"),
                position: None,
            })
            .collect()
    }

    fn caps(continuous: bool) -> PtzCaps {
        PtzCaps {
            continuous,
            presets: true,
            ..PtzCaps::default()
        }
    }

    fn cam() -> DeviceId {
        DeviceId::lan("cam-1")
    }

    #[test]
    fn the_first_choices_tick_every_position_up_to_the_cap() {
        let many = list(MAX_STOPS + 3);
        let d = Draft::new(&cam(), &many, &caps(false));
        assert_eq!(d.ticked.len(), MAX_STOPS);
        assert_eq!(d.home, Some(PresetId::new("1")));
        assert_eq!(d.mode, Mode::Presets);
    }

    #[test]
    fn one_position_and_continuous_moves_start_in_sweep_mode() {
        let d = Draft::new(&cam(), &list(1), &caps(true));
        assert_eq!(d.mode, Mode::Sweep);
    }

    #[test]
    fn a_tick_over_the_cap_is_ignored_and_an_untick_frees_a_place() {
        let many = list(MAX_STOPS + 1);
        let mut d = Draft::new(&cam(), &many, &caps(false));
        let extra = many[MAX_STOPS].id.clone();
        d.set_ticked(&extra, true);
        assert!(!d.ticked.contains(&extra));
        let first = many[0].id.clone();
        d.set_ticked(&first, false);
        d.set_ticked(&extra, true);
        assert!(d.ticked.contains(&extra) && !d.ticked.contains(&first));
    }

    #[test]
    fn unticking_everything_leaves_no_plan() {
        let l = list(3);
        let mut d = Draft::new(&cam(), &l, &caps(false));
        for p in &l {
            d.set_ticked(&p.id, false);
        }
        assert_eq!(d.plan(&caps(false), &l), Err(PlanError::NoStops));
    }

    #[test]
    fn the_sweep_reads_the_skip_field_and_clamps_the_rows() {
        let l = list(1);
        let mut d = Draft::new(&cam(), &l, &caps(true));
        d.mode = Mode::Sweep;
        d.rows = 9;
        d.skip = "3, x, 4,".into();
        let plan = d.plan(&caps(true), &l).expect("plan");
        let crate::state::scan::PlanKind::Relative(r) = plan.kind else {
            panic!("a sweep");
        };
        assert_eq!((r.rows, r.skip_steps), (MAX_ROWS, vec![3, 4]));
    }

    #[test]
    fn a_sweep_needs_continuous_moves() {
        let l = list(2);
        let mut d = Draft::new(&cam(), &l, &caps(false));
        d.mode = Mode::Sweep;
        assert_eq!(d.plan(&caps(false), &l), Err(PlanError::NoContinuous));
    }
}
