//! The walks behind the prediction frames: invented people fed to the app's own story hub, as the
//! detector feeds it. The hub learns the routes, the times and the counts from them; nothing on the
//! predicted map is set by hand.

use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::pose::PoseState;

use crate::state::AppState;
use crate::story::Hub;
use crate::story::tests::{feed_of, person_at, serial};

/// The detector's pace, 4 pictures a second.
const TICK: Duration = Duration::from_millis(250);
/// A person crosses a picture in this many ticks.
const CROSSING: u8 = 8;
/// How far a person moves in a tick, as a share of the picture's width.
const PACE: f32 = 0.1;
/// The same for one who takes their time and is still in the picture at the end.
const STROLL: f32 = 0.025;
/// From one camera to the next: 8 seconds.
const BETWEEN: u8 = 32;
/// The quiet that closes a walk: 40 seconds.
const CLOSING: u8 = 160;
/// The quiet after the last person left: they are on their way, not yet late.
const ON_THE_WAY: u8 = 20;

/// One way people take from the first camera, and how often they took it.
pub(super) struct Route {
    pub to: DeviceId,
    pub walks: u32,
}

/// How sure the live pose is of its lens and its tilt, degrees. The map takes a fair share of
/// error on each; the prediction only trusts an angle known to a few degrees.
const ANGLE_SIGMA_DEG: f32 = 5.0;

/// Tells the app where each camera of the map looks, as a solve sure of its angles does.
pub(super) fn know_poses(state: &mut AppState) {
    let site = state.sitemap.site.as_ref().expect("a built map");
    let poses: Vec<(ViewKey, PoseState)> = site
        .cameras
        .iter()
        .map(|(key, pose)| {
            let (view, mut pose) = (key.view, pose.clone());
            pose.hfov_deg.cov = ANGLE_SIGMA_DEG.powi(2);
            pose.tilt_deg.cov = ANGLE_SIGMA_DEG.powi(2);
            (key.clone(), PoseState::Known { view, pose })
        })
        .collect();
    state.sitemap.poses.extend(poses);
}

/// People walk every route from `from` as often as it says; then one person leaves `from` and is
/// on the way while another, there from the start, still crosses `walking`. The last feed is later
/// than the wall clock, so the view takes every camera as live however long the drawing takes.
pub(super) fn walk(
    hub: &mut Hub,
    state: &AppState,
    from: &DeviceId,
    routes: &[Route],
    walking: &DeviceId,
) {
    let _turn = serial();
    let mut cameras = vec![from];
    cameras.extend(routes.iter().map(|r| &r.to));
    if !cameras.contains(&walking) {
        cameras.push(walking);
    }
    let mut feet = Feet {
        hub,
        state,
        cameras,
        now: Instant::now(),
    };
    for route in routes {
        for _ in 0..route.walks {
            feet.ticks(Some(from), CROSSING);
            feet.ticks(None, BETWEEN);
            feet.ticks(Some(&route.to), CROSSING);
            feet.ticks(None, CLOSING);
        }
    }
    feet.leaves_while_another_walks(from, walking);
    let now = feet.now;
    hub.tick(state, now);
}

struct Feet<'a> {
    hub: &'a mut Hub,
    state: &'a AppState,
    cameras: Vec<&'a DeviceId>,
    now: Instant,
}

impl Feet<'_> {
    /// `n` pictures from every camera, with one person crossing `at` or nobody anywhere.
    fn ticks(&mut self, at: Option<&DeviceId>, n: u8) {
        for i in 0..n {
            for camera in self.cameras.clone() {
                let x = (at == Some(camera)).then_some(PACE * f32::from(i));
                self.sees(camera, x);
            }
            self.now += TICK;
        }
    }

    /// One person crosses `from` and is gone; another is in the picture of `walking` all along,
    /// so the two are never taken for one.
    fn leaves_while_another_walks(&mut self, from: &DeviceId, walking: &DeviceId) {
        for i in 0..CROSSING + ON_THE_WAY {
            for camera in self.cameras.clone() {
                let x = if camera == walking {
                    Some(STROLL * f32::from(i))
                } else {
                    (camera == from && i < CROSSING).then_some(PACE * f32::from(i))
                };
                self.sees(camera, x);
            }
            self.now += TICK;
        }
    }

    /// `camera`'s picture now, with a person whose left edge is at `x` or with nobody.
    fn sees(&mut self, camera: &DeviceId, x: Option<f32>) {
        let people: Vec<_> = x.map(person_at).into_iter().collect();
        self.hub
            .feed(self.state, camera, feed_of(&people), self.now);
    }
}
