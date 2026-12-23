//! A runner for the scan controller on a fake camera and a fake clock.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Ptz;
use camdeck_pano::geom::Pose;
use camdeck_pano::manifest::{FrameRecord, StitchResult, StitchStatus};
use camdeck_pano::synth::{FakeCommand, FakePtzCamera, FakePtzConfig, Panorama};
use futures::executor::block_on;

use super::super::{
    ConfigMode, HomeCheck, PixelLayout, SaveFailure, ScanAction, ScanConfig, ScanController,
    ScanInput, ScanPlan, ScanReport, ScanStep, plan, thumbnail,
};

/// The fake camera logs presets by name; preset 1 is "P1".
pub const HOME_NAME: &str = "P1";

/// Time a preset move takes on the fake camera.
pub const GOTO_TIME: Duration = Duration::from_secs(1);

/// The camera under test: four presets 50 degrees apart, home at preset 1.
pub fn camera(yaw_limits: Option<(f64, f64)>) -> FakePtzCamera {
    let mut config = FakePtzConfig::basic();
    config.caps.presets = true;
    config.yaw_limits = yaw_limits;
    config.presets = (0..4)
        .map(|i| (format!("P{}", i + 1), Pose::new(f64::from(i) * 50.0, 0.0)))
        .collect();
    FakePtzCamera::new(Arc::new(Panorama::generate(2, 1200, 600)), config)
}

/// Preset ids `1..=n`.
pub fn ids(n: u32) -> Vec<PresetId> {
    (1..=n).map(|i| PresetId::new(i.to_string())).collect()
}

/// A preset plan over the camera's four presets.
pub fn preset_plan(stops: &[u32]) -> ScanPlan {
    let cfg = ScanConfig {
        presets: ids(4),
        home: PresetId::new("1"),
        mode: ConfigMode::Presets {
            stops: stops.iter().map(|i| PresetId::new(i.to_string())).collect(),
        },
        hfov_prior_deg: 60.0,
    };
    plan(&caps(), &cfg).unwrap()
}

/// A relative plan from preset 1.
pub fn relative_plan(rows: u8, skip_steps: Vec<u32>) -> ScanPlan {
    let cfg = ScanConfig {
        presets: ids(4),
        home: PresetId::new("1"),
        mode: ConfigMode::Relative { rows, skip_steps },
        hfov_prior_deg: 60.0,
    };
    plan(&caps(), &cfg).unwrap()
}

/// What the test camera can do.
pub fn caps() -> PtzCaps {
    PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    }
}

/// The scanned device id used by every test.
pub fn device() -> DeviceId {
    DeviceId::new("cam-a")
}

/// Drives a [`ScanController`] against a [`FakePtzCamera`].
pub struct Sim {
    pub cam: FakePtzCamera,
    pub ctl: ScanController,
    base: Instant,
    queue: VecDeque<ScanAction>,
    wakes: Vec<Instant>,
    /// Every action the controller asked for, in order.
    pub seen: Vec<ScanAction>,
    /// Results for coming moves; `false` fails the move. Empty means success.
    pub move_results: VecDeque<bool>,
    /// Captures that fail before frames come again.
    pub capture_failures: u32,
    /// Answer `Stitch` with a failure.
    pub stitch_fails: bool,
    /// What the check of the camera's view answers.
    pub home_check: HomeCheck,
    /// Answer `Save` with this failure.
    pub save_failure: Option<SaveFailure>,
    /// Time a preset move takes.
    pub goto_time: Duration,
    /// When each move and park was sent and when it replied, failed ones included.
    pub spans: Vec<(Duration, Duration)>,
}

impl Sim {
    pub fn new(cam: FakePtzCamera) -> Self {
        Self {
            cam,
            ctl: ScanController::default(),
            base: Instant::now(),
            queue: VecDeque::new(),
            wakes: Vec::new(),
            seen: Vec::new(),
            move_results: VecDeque::new(),
            capture_failures: 0,
            stitch_fails: false,
            home_check: HomeCheck::Home,
            save_failure: None,
            goto_time: GOTO_TIME,
            spans: Vec::new(),
        }
    }

    /// The fake clock.
    pub fn now(&self) -> Instant {
        self.base + self.cam.now()
    }

    /// Lets fake time pass.
    pub fn advance(&mut self, dt: Duration) {
        self.cam.advance(dt);
    }

    /// Feeds one event now and queues the answer.
    pub fn feed(&mut self, input: ScanInput) -> Vec<ScanAction> {
        let actions = self.ctl.step(self.now(), input);
        self.seen.extend(actions.iter().cloned());
        self.queue.extend(actions.iter().cloned());
        actions
    }

    /// Starts a scan of [`device`].
    pub fn start(&mut self, plan: ScanPlan) -> Vec<ScanAction> {
        self.feed(ScanInput::Start {
            device: device(),
            plan,
        })
    }

    /// The next action to run, firing due timers when nothing is queued. `None` when idle
    /// with no timer left.
    pub fn next_action(&mut self) -> Option<ScanAction> {
        loop {
            if let Some(a) = self.queue.pop_front() {
                return Some(a);
            }
            self.wakes.sort();
            if self.wakes.is_empty() {
                return None;
            }
            let at = self.wakes.remove(0);
            let now = self.now();
            if at > now {
                self.advance(at - now);
            }
            self.feed(ScanInput::Tick);
        }
    }

    /// Runs one action the way the composition layer will. Returns the report when it ends
    /// the scan.
    pub fn exec(&mut self, action: ScanAction) -> Option<ScanReport> {
        match action {
            ScanAction::Move(step) => {
                let sent = self.cam.now();
                let ok = self.move_results.pop_front().unwrap_or(true);
                if ok {
                    self.run_step(&step);
                } else {
                    self.advance(Duration::from_millis(200));
                }
                self.spans.push((sent, self.cam.now()));
                self.feed(if ok {
                    ScanInput::MoveDone
                } else {
                    ScanInput::MoveFailed
                });
            }
            ScanAction::Capture { not_before } => {
                let now = self.now();
                if not_before > now {
                    self.advance(not_before - now);
                }
                if self.capture_failures > 0 {
                    self.capture_failures -= 1;
                    self.advance(Duration::from_secs(3));
                    self.feed(ScanInput::CaptureFailed);
                } else {
                    let img = self.cam.frame();
                    let thumb = thumbnail(
                        img.width() as usize,
                        img.height() as usize,
                        img.as_raw(),
                        PixelLayout::RGB,
                    )
                    .unwrap();
                    self.feed(ScanInput::FrameReady { thumb });
                }
            }
            ScanAction::Save(meta) => match self.save_failure {
                Some(why) => {
                    self.feed(ScanInput::SaveFailed(why));
                }
                None => {
                    let record = FrameRecord {
                        index: meta.index,
                        file: format!("frames/{:02}.jpg", meta.index),
                        anchor: meta.anchor,
                        captured: String::new(),
                        settle_ms: meta.settle_ms,
                        unstable: meta.unstable,
                        masks: Vec::new(),
                        pulse: meta.pulse,
                        measured_shift: meta.measured_shift,
                    };
                    self.feed(ScanInput::Saved { record });
                }
            },
            ScanAction::Park {
                home,
                fire_and_forget,
            } => {
                let sent = self.cam.now();
                let ok = block_on(self.cam.goto_preset(&home)).is_ok();
                if !fire_and_forget {
                    self.advance(self.goto_time);
                    self.spans.push((sent, self.cam.now()));
                    self.feed(if ok {
                        ScanInput::ParkDone
                    } else {
                        ScanInput::ParkFailed
                    });
                }
            }
            ScanAction::Stitch => {
                self.advance(Duration::from_secs(5));
                if self.stitch_fails {
                    self.feed(ScanInput::StitchFailed("no overlap".into()));
                } else {
                    self.feed(ScanInput::StitchDone(stitch_result()));
                }
            }
            ScanAction::CheckHome { not_before } => {
                let now = self.now();
                if not_before > now {
                    self.advance(not_before - now);
                }
                self.feed(ScanInput::HomeChecked(self.home_check));
            }
            ScanAction::WakeAt(at) => self.wakes.push(at),
            ScanAction::Finished(report) => return Some(report),
            ScanAction::Started | ScanAction::Rejected(_) | ScanAction::CancelHelper => {}
        }
        None
    }

    fn run_step(&mut self, step: &ScanStep) {
        match step {
            ScanStep::Preset(id) => {
                block_on(self.cam.goto_preset(id)).unwrap();
                self.advance(self.goto_time);
            }
            ScanStep::Pulse { velocity, millis } => {
                self.cam
                    .pulse(*velocity, Duration::from_millis(u64::from(*millis)));
            }
            ScanStep::Absolute(_) => panic!("no absolute moves in this lane"),
        }
    }

    /// Runs until the scan ends; panics when it stalls.
    pub fn run(&mut self) -> ScanReport {
        self.run_until(|_| false)
            .unwrap_or_else(|a| panic!("stopped at {a:?}"))
    }

    /// Runs until the scan ends (`Ok`) or `stop` picks an action (`Err`, not run yet).
    pub fn run_until(
        &mut self,
        mut stop: impl FnMut(&ScanAction) -> bool,
    ) -> Result<ScanReport, Box<ScanAction>> {
        for _ in 0..10_000 {
            let Some(action) = self.next_action() else {
                panic!("scan stalled with no action and no timer");
            };
            if stop(&action) {
                return Err(Box::new(action));
            }
            if let Some(report) = self.exec(action) {
                return Ok(report);
            }
        }
        panic!("scan did not end");
    }

    /// Moves the camera was sent, the park included, from its own log.
    pub fn camera_moves(&self) -> usize {
        self.cam
            .log()
            .iter()
            .filter(|c| {
                matches!(
                    c.command,
                    FakeCommand::Move(..) | FakeCommand::GotoPreset(_)
                )
            })
            .count()
    }

    /// Times at which moves reached the camera.
    pub fn move_times(&self) -> Vec<Duration> {
        self.cam
            .log()
            .iter()
            .filter(|c| {
                matches!(
                    c.command,
                    FakeCommand::Move(..) | FakeCommand::GotoPreset(_)
                )
            })
            .map(|c| c.at)
            .collect()
    }
}

/// What a stitch that worked answers.
pub fn stitch_result() -> StitchResult {
    StitchResult {
        status: StitchStatus::Ok,
        focal_px: 554.0,
        hfov_deg: None,
        width: 2000,
        height: 400,
        yaw_range_deg: [-30.0, 180.0],
        pitch_range_deg: [-17.0, 17.0],
        poses: Vec::new(),
        unregistered: Vec::new(),
    }
}
