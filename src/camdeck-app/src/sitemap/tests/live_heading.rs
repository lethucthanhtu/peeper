//! Which camera the map looks at to keep its heading current, when, and for how long an answer
//! counts (ADR-0078, T6). The times are written out, so a changed limit fails here. Answers are
//! made up; the runner has its own tests (`composition/sitemap/locate_tests.rs`).

use camdeck_core::ids::PresetId;
use camdeck_sitemap::facing::Facing;

use super::auto_scan::{T0, ptz as ptz_cameras, record, records, turning};
use super::*;
use crate::sitemap::facing::facings_at;
use crate::sitemap::live_heading::jumped;

mod answer;
mod due;
mod eligible;
mod gate;

/// One job the map asked for.
#[derive(Clone, Debug)]
struct Look {
    cam: DeviceId,
    ticket: u64,
    stop: StopSignal,
}

/// An open Map whose clock the test sets; every time is in seconds since it opened.
struct Open {
    st: AppState,
    t0: Instant,
    /// The wake-up under way.
    wake: Option<u64>,
}

fn look_of(fx: &[Effect]) -> Option<Look> {
    let looks: Vec<Look> = fx
        .iter()
        .filter_map(|e| match e {
            Effect::Sitemap(SitemapEffect::LocateLive {
                device,
                ticket,
                stop,
            }) => Some(Look {
                cam: device.clone(),
                ticket: *ticket,
                stop: stop.clone(),
            }),
            _ => None,
        })
        .collect();
    assert!(looks.len() < 2, "one camera at a time: {fx:?}");
    looks.into_iter().next()
}

/// A finished scan whose way home nobody confirmed.
fn not_confirmed() -> ScanRecord {
    ScanRecord {
        parked: None,
        home_settled: true,
        ..record(ScanState::Done, T0, 1)
    }
}

fn confirmed() -> ScanRecord {
    record(ScanState::Done, T0, 1)
}

/// A map of `of.len()` cameras with these scan records, not shown yet.
fn closed(of: &[ScanRecord]) -> Open {
    let n = u8::try_from(of.len()).expect("few cameras");
    let mut st = ptz_cameras(n);
    let site = solved_site(&mut st, n);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(!st.sitemap.build.is_busy());
    let numbered: Vec<(u8, ScanRecord)> = (0..n).zip(of.iter().cloned()).collect();
    update(&mut st, SitemapMsg::ScansLoaded(records(&numbered)));
    let t0 = Instant::now();
    Open { st, t0, wake: None }
}

/// The same map, shown at second 0, and the first look.
fn open(of: &[ScanRecord]) -> (Open, Option<Look>) {
    let mut map = closed(of);
    let look = map.show(0);
    (map, look)
}

/// A map of one camera whose scan is fine, and the first look at it.
fn one() -> (Open, Look) {
    let (map, look) = open(&[confirmed()]);
    (map, look.expect("a look"))
}

fn fix(turned_deg: f32) -> Found {
    Found::Fix {
        turned_deg,
        home: false,
    }
}

fn velocity(pan: f32) -> PtzCmd {
    PtzCmd::Move(PtzVelocity {
        pan,
        tilt: 0.0,
        zoom: 0.0,
    })
}

impl Open {
    fn tick(&self, secs: u64) -> Instant {
        self.t0 + Duration::from_secs(secs)
    }

    fn send(&mut self, secs: u64, m: SitemapMsg) -> Vec<Effect> {
        let now = Now {
            tick: self.tick(secs),
            unix: T0,
        };
        let fx = super::super::update::update_at(&mut self.st, m, now);
        for e in &fx {
            if let Effect::Sitemap(SitemapEffect::WakeLive { ticket, .. }) = e {
                self.wake = Some(*ticket);
            }
        }
        fx
    }

    fn show(&mut self, secs: u64) -> Option<Look> {
        let caps = self.st.cameras.iter().map(|c| (c.id.clone(), turning()));
        let caps = caps.collect();
        look_of(&self.send(secs, SitemapMsg::MapShown(caps)))
    }

    /// The wake-up comes at `secs`.
    fn wake(&mut self, secs: u64) -> Option<Look> {
        let ticket = self.wake.take().expect("a wake-up is under way");
        look_of(&self.send(secs, SitemapMsg::LiveWake(ticket)))
    }

    fn answer(&mut self, secs: u64, look: &Look, found: Found) -> Vec<Effect> {
        let ticket = look.ticket;
        self.send(secs, SitemapMsg::LiveLocated { ticket, found })
    }

    /// A new scan of camera 0 ends and turns it back.
    fn scanned(&mut self, secs: u64) {
        let park = Effect::Scan(crate::state::scan::ScanEffect::Park {
            seq: 1,
            device: dev(0),
            home: PresetId::new("1"),
            fire_and_forget: false,
        });
        let now = self.tick(secs);
        observe_at(&mut self.st, &park, now);
    }

    fn command(&mut self, secs: u64, n: u8, cmd: PtzCmd) {
        let now = self.tick(secs);
        observe_at(&mut self.st, &ptz(n, cmd), now);
    }

    fn facing(&self, secs: u64, n: u8) -> Facing {
        facings_at(&self.st.sitemap, self.tick(secs))[&known_view(&self.st, n)]
    }

    /// How far the drawn heading is turned from the stored one, in -180..=180.
    fn drawn_turn(&self, secs: u64) -> Option<f32> {
        let site = self.st.sitemap.site.as_ref().expect("a map");
        let stored = site.cameras[&known_view(&self.st, 0)].yaw_deg.value;
        let yaw = self.facing(secs, 0).heading()?.yaw_deg;
        Some(camdeck_sitemap::build::wrap_deg(yaw - stored + 180.0) - 180.0)
    }

    fn parked(&self, n: u8) -> Option<bool> {
        self.st.sitemap.scans.get(&key(n)).expect("a record").parked
    }
}

/// Asserts that the camera is looked at from second `due` on, not a second earlier.
fn assert_due(map: &mut Open, due: u64) -> Look {
    assert!(map.wake(due - 1).is_none(), "looked at before {due} s");
    map.wake(due)
        .unwrap_or_else(|| panic!("not due at {due} s"))
}
