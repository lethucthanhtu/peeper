//! Runs the [`SitemapEffect`]s of the site map (ADR-0064, spec 8).
//!
//! The runner reads pictures the cameras already stream, computes, and reads or writes files under
//! `<DataDir>/sitemap`. It sends no command to a camera, with one exception: [`SitemapEffect::SendHome`]
//! recalls the home preset of a camera that a crash left turned away (ADR-0078 section 4), through
//! the scan feature's own park. The still source only asks a tile or, for a camera nobody opened,
//! the device for its snapshot, and never switches a stream; only [`SitemapEffect::LocateLive`]
//! keeps a camera's stream open, for the one picture it needs.
//! Everything that touches the outside world sits behind a trait, so the tests use fakes.
//!
//! The stills of a build live in a temporary folder and are deleted when the build ends or is
//! cancelled ([`SitemapEffect::DeleteStills`]); a still that arrives after the delete is dropped,
//! and leftovers of a crash are removed at startup (`Load`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camdeck_core::traits::BoxFuture;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::build::Frames;

use super::runtime::{Notifier, Runtime};
use crate::sitemap::{SitemapEffect, SitemapMsg, build_all, unix_now};
use crate::state::{AppState, Msg};

mod analyse;
mod build3d;
mod daylight;
mod lines;
mod locate;
mod looks;
mod night;
mod people;
mod scan_records;
mod stills;
mod store;

#[cfg(test)]
mod tests;

pub use analyse::{Evidence, ImageEvidence, analyse, sky_share};
pub use scan_records::{FsScanRecordStore, ScanRecordStore};
pub use stills::CameraStills;
pub use store::{FsSiteStore, FsStillStore, SiteStore, StillStore};

/// Takes one still of a camera.
pub trait StillSource: Send + Sync {
    /// A JPEG of the camera's current picture, or `None` when it has none.
    fn grab(&self, cam: &CameraKey) -> BoxFuture<'_, Option<Vec<u8>>>;
}

/// Counts the cancellations of the stills, so a grab that is still running when its build is
/// cancelled can tell and drops what it took. The lock also orders a late `put` against `clear`.
type Generation = Arc<Mutex<u64>>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The one counter of the process, shared by every effect the app runs.
fn shared_generation() -> Generation {
    static GENERATION: OnceLock<Generation> = OnceLock::new();
    GENERATION.get_or_init(Generation::default).clone()
}

/// Keeps saves in the order the reducer asked for them. Every effect runs on its own task, so two
/// quick edits could reach the disk swapped and the older map would win. Each runner takes a
/// ticket when it is made (on the reducer's thread, in order); a save whose ticket is older than
/// one already written is dropped, and the lock makes the check and the write one step.
#[derive(Default)]
struct Saves {
    next: AtomicU64,
    /// The newest ticket that reached the disk.
    written: Mutex<u64>,
}

impl Saves {
    fn ticket(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Runs `write` for the save with `ticket` unless a newer save is on the disk already.
    fn in_order(
        &self,
        ticket: u64,
        write: impl FnOnce() -> Result<(), store::StoreError>,
    ) -> Result<Saved, store::StoreError> {
        let mut written = lock(&self.written);
        if ticket < *written {
            return Ok(Saved::Superseded);
        }
        write()?;
        *written = ticket;
        Ok(Saved::Written)
    }
}

/// What [`Saves::in_order`] did with a save.
#[derive(Debug, PartialEq, Eq)]
enum Saved {
    Written,
    /// A newer save was on the disk already, so this one was dropped.
    Superseded,
}

/// The one save order of the process, shared by every effect the app runs.
fn shared_saves() -> Arc<Saves> {
    static SAVES: OnceLock<Arc<Saves>> = OnceLock::new();
    SAVES.get_or_init(Arc::default).clone()
}

/// Executes site map effects against its collaborators.
pub struct Runner {
    source: Arc<dyn StillSource>,
    site: Arc<dyn SiteStore>,
    stills: Arc<dyn StillStore>,
    evidence: Arc<dyn Evidence>,
    generation: Generation,
    saves: Arc<Saves>,
    /// Where this runner's save stands in the order of the saves.
    ticket: u64,
    /// The records of the panorama scans, with their own save order beside the map's.
    scans: Arc<dyn ScanRecordStore>,
    scan_saves: Arc<Saves>,
    /// Where this runner's record save stands in the order of the record saves.
    scan_ticket: u64,
    /// One second of waiting between two stills; zero in tests.
    second: Duration,
    /// The local time, for the wait until daylight.
    clock: Arc<dyn crate::preset_schedule::Clock>,
    now: fn() -> u64,
    /// Whether looks are taken in Analyse and used in Solve: `story_tracking` and
    /// `story_appearance` were both on when the effect started.
    appearance: bool,
}

impl Runner {
    /// The production runner: files under `data_root`, stills from `source`.
    pub fn new(data_root: &Path, source: Arc<dyn StillSource>) -> Self {
        let saves = shared_saves();
        let scan_saves = scan_records::shared_saves();
        Self {
            source,
            ticket: saves.ticket(),
            saves,
            site: Arc::new(FsSiteStore::new(data_root)),
            scans: Arc::new(FsScanRecordStore::new(data_root)),
            scan_ticket: scan_saves.ticket(),
            scan_saves,
            stills: Arc::new(FsStillStore::new(data_root)),
            evidence: Arc::new(ImageEvidence::default()),
            generation: shared_generation(),
            second: Duration::from_secs(1),
            clock: Arc::new(crate::preset_schedule::SystemClock),
            now: unix_now,
            appearance: false,
        }
    }

    /// Reads the story settings that decide whether this runner takes looks.
    fn follow_settings(&mut self, state: &AppState) {
        let detection = &state.settings.detection;
        self.appearance = detection.story_tracking && detection.story_appearance;
    }

    /// Runs one effect and returns the message to send back, if any.
    pub async fn execute(&self, effect: SitemapEffect) -> Option<SitemapMsg> {
        match effect {
            SitemapEffect::Load => Some(self.load()),
            SitemapEffect::GrabStills { cam, n, spacing_s } => self.grab(cam, n, spacing_s).await,
            SitemapEffect::Analyse(cam) => self.analyse(cam).await,
            SitemapEffect::Solve {
                cams,
                analyses,
                previous,
            } => {
                let (now, appearance) = (self.now, self.appearance);
                let built = blocking(move || {
                    build_all(&cams, &analyses, previous.as_deref(), now(), appearance)
                })
                .await
                .flatten();
                Some(match built {
                    Some(site) => SitemapMsg::Solved(Box::new(site)),
                    None => SitemapMsg::Failed("no camera could be placed".to_owned()),
                })
            }
            SitemapEffect::Save(site) => self.save(&site),
            SitemapEffect::LoadScans => Some(self.load_scans()),
            SitemapEffect::SaveScans { records, ticket } => Some(self.save_scans(&records, ticket)),
            // `run` handles these beside the runner, never in it.
            SitemapEffect::SendHome { .. }
            | SitemapEffect::Build3d(_)
            | SitemapEffect::LocateLive { .. } => None,
            SitemapEffect::WakeLive { ticket, after } => {
                tokio::time::sleep(after).await;
                Some(SitemapMsg::LiveWake(ticket))
            }
            SitemapEffect::DeleteStills => {
                self.delete_stills();
                None
            }
            SitemapEffect::WakeInDaylight { ticket } => {
                Some(daylight::wake(self.clock.as_ref(), self.second, ticket).await)
            }
        }
    }

    /// Writes the map unless a newer save already reached the disk.
    fn save(&self, site: &camdeck_sitemap::model::SiteFile) -> Option<SitemapMsg> {
        let failed = self.ordered_save(site).err()?;
        Some(SitemapMsg::Failed(failed.to_string()))
    }

    /// The save queue itself: takes the lock, drops the save if a newer one is on the disk, else
    /// writes it. The 3D install goes through here too, so it cannot interleave with a 2D save.
    fn ordered_save(
        &self,
        site: &camdeck_sitemap::model::SiteFile,
    ) -> Result<Saved, store::StoreError> {
        self.saves.in_order(self.ticket, || self.site.save(site))
    }

    /// Startup: sweeps stills a crash left behind, then reads the saved map. A file that cannot
    /// be opened is logged and reported as [`SitemapMsg::Unreadable`]: the map is locked and the
    /// file stays untouched, so no later build or edit can overwrite it.
    fn load(&self) -> SitemapMsg {
        self.delete_stills();
        match self.site.load() {
            Ok(opened) => SitemapMsg::Loaded(opened.map(Box::new)),
            Err(e) => {
                tracing::warn!(error = %e, "site map: the saved map was not loaded");
                SitemapMsg::Unreadable
            }
        }
    }

    fn delete_stills(&self) {
        let mut generation = lock(&self.generation);
        *generation += 1;
        if let Err(e) = self.stills.clear() {
            tracing::warn!(error = %e, "site map: stills were not deleted");
        }
    }

    async fn grab(&self, cam: CameraKey, n: u8, spacing_s: u16) -> Option<SitemapMsg> {
        let started = *lock(&self.generation);
        for index in 0..n {
            if index > 0 {
                tokio::time::sleep(self.second * u32::from(spacing_s)).await;
            }
            let Some(jpeg) = self.source.grab(&cam).await else {
                continue;
            };
            let generation = lock(&self.generation);
            if *generation != started {
                return None;
            }
            if let Err(e) = self.stills.put(&cam, index, &jpeg) {
                tracing::warn!(error = %e, "site map: a still was not kept");
            }
        }
        if *lock(&self.generation) != started {
            return None;
        }
        let stills = Arc::clone(&self.stills);
        let key = cam.clone();
        let frames = blocking(move || night::classify(&stills.get(&key)))
            .await
            .unwrap_or(Frames::Unavailable);
        Some(SitemapMsg::Grabbed { cam, frames })
    }

    async fn analyse(&self, cam: CameraKey) -> Option<SitemapMsg> {
        let (stills, evidence, key, appearance) = (
            Arc::clone(&self.stills),
            Arc::clone(&self.evidence),
            cam.clone(),
            self.appearance,
        );
        let analysis = blocking(move || {
            analyse(
                &key,
                &stills.get_numbered(&key),
                evidence.as_ref(),
                appearance,
            )
            .map(Box::new)
        })
        .await
        .flatten();
        Some(SitemapMsg::Analysed { cam, analysis })
    }
}

/// Runs CPU work (decoding, solving) off the async workers; `None` when the work panicked.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

/// Entry from the composition root: runs `effect` in the background and posts the answer.
pub(super) fn run(rt: &Runtime, state: &AppState, effect: SitemapEffect, n: Notifier) {
    if let SitemapEffect::SendHome {
        device,
        preset,
        ticket,
        cancelled,
    } = effect
    {
        super::scan::send_home(rt, &device, preset, cancelled, move |_| {
            n.send(Msg::Sitemap(SitemapMsg::SentHome { ticket }));
        });
        return;
    }
    if let SitemapEffect::LocateLive {
        device,
        ticket,
        stop,
    } = effect
    {
        locate::start(rt, &device, ticket, stop, n);
        return;
    }
    // Only a capture reads pictures; other effects skip looking up every camera's device.
    let stills = match effect {
        SitemapEffect::GrabStills { .. } => CameraStills::of(rt, state),
        _ => CameraStills::default(),
    };
    let mut runner = Runner::new(rt.data_dir().root(), Arc::new(stills));
    runner.follow_settings(state);
    runner.clock = Arc::clone(&rt.clock);
    if let SitemapEffect::Build3d(effect) = effect {
        build3d::run(rt, runner, effect, n);
        return;
    }
    rt.handle.spawn(async move {
        if let Some(msg) = runner.execute(effect).await {
            n.send(Msg::Sitemap(msg));
        }
    });
}
