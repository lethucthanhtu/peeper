//! Runs [`SitemapEffect::LocateLive`](crate::sitemap::SitemapEffect::LocateLive): takes one new
//! picture of a camera and has the helper place it on that camera's newest finished scan.
//!
//! The camera's stream is held open for the picture only, never while the helper computes. The
//! job reads pictures and files; it sends the camera no command.

use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use camdeck_media::runner::TileHandle;
use camdeck_pano::manifest::{Anchor, Outcome as ScanOutcome, ScanManifest};
use image::RgbImage;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::blocking;
use crate::composition::runtime::{Notifier, Runtime};
use crate::composition::scan::{
    Helper, HomePose, LiveOutcome, fresh, grab, home_pose, judge, load_detector, locate_in_turn,
    manifest_of, turned_deg,
};
use crate::sitemap::{Found, SitemapMsg, StopSignal};
use crate::state::Msg;
use crate::state::scan::HomeCheck;

/// The longest the stream is held open for one picture.
const GRAB_LIMIT: Duration = Duration::from_secs(5);
/// The pause before another try while the reopened stream has no new picture yet.
const RETRY: Duration = Duration::from_millis(250);
/// The longest a whole job may take, so that a hung lock, disk or model cannot keep the map from
/// looking again. The helper was measured at 1.6 to 2.5 s. With every part at its own limit (5 s
/// picture, 3 s mask search, 20 s helper) a job takes about 30 s, and this is twice that.
const JOB_LIMIT: Duration = Duration::from_secs(60);

/// One job at a time: the picture has a fixed name in the scan folder. A stopped job keeps the
/// turn until its work on that file has ended.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Starts the job. It answers with [`SitemapMsg::LiveLocated`], or not at all once `stop` is set.
pub(super) fn start(rt: &Runtime, device: &DeviceId, ticket: u64, stop: StopSignal, n: Notifier) {
    let tile = rt.tiles.handles.get(device).cloned();
    let (scans, data_dir) = (rt.data_dir().scans(), rt.data_dir().root().to_owned());
    let camera = device.clone();
    let job = async move {
        let turn = TURN.lock().await;
        let scan = match usable(blocking(move || newest_scan(&scans, &camera)).await) {
            Ok(scan) => scan,
            Err(found) => return found,
        };
        let Some(helper) = Helper::installed(data_dir) else {
            return Found::Never;
        };
        let Some(tile) = tile else {
            return Found::NotNow;
        };
        let Some(frame) = held_picture(&tile, |from| {
            let tile = Arc::clone(&tile);
            async move { grab(&tile, from).await.map(|(frame, _)| frame) }
        })
        .await
        else {
            return Found::NotNow;
        };
        let Some(detector) = blocking(|| load_detector().ok()).await else {
            return Found::NotNow;
        };
        let detector = Arc::new(Mutex::new(detector));
        let outcome = locate_in_turn(&helper, &scan.dir, &detector, Some(frame), turn).await;
        found(&scan.home, outcome)
    };
    rt.handle.spawn(async move {
        if let Some(found) = unless_stopped(&stop, always_ends(job)).await {
            n.send(Msg::Sitemap(SitemapMsg::LiveLocated { ticket, found }));
        }
    });
}

/// The answer of `job`, or "not now" when it panics or takes longer than [`JOB_LIMIT`]. The job
/// is dropped by then, which lets go of the stream and ends the helper.
async fn always_ends(job: impl Future<Output = Found>) -> Found {
    let mut job = pin!(job);
    let caught = poll_fn(|cx| {
        // A job that panicked is never polled again, so no broken state is seen.
        match catch_unwind(AssertUnwindSafe(|| job.as_mut().poll(cx))) {
            Ok(answer) => answer.map(Some),
            Err(_) => Poll::Ready(None),
        }
    });
    let answer = tokio::time::timeout(JOB_LIMIT, caught).await;
    let why = match answer {
        Ok(Some(found)) => return found,
        Ok(None) => "panicked",
        Err(_) => "took too long",
    };
    tracing::warn!(why, "live look given up");
    Found::NotNow
}

/// The scan that `search` came back with, or the answer without one: `None` is a search that
/// panicked, which says nothing about the scans.
fn usable(search: Option<Option<Scan>>) -> Result<Scan, Found> {
    search.ok_or(Found::NotNow)?.ok_or(Found::Never)
}

/// The answer of `job`, or `None` once `stop` is set. The job is dropped then, which lets go of
/// the stream and ends the helper.
async fn unless_stopped<T>(stop: &StopSignal, job: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        () = stop.stopped() => None,
        answer = job => Some(answer),
    }
}

/// A new picture of `tile`, which stays awake for as long as this takes and no longer.
async fn held_picture<G>(
    tile: &Arc<TileHandle>,
    mut grab: impl FnMut(Instant) -> G,
) -> Option<RgbImage>
where
    G: Future<Output = Option<RgbImage>>,
{
    let _live = tile.hold_live();
    let new = async {
        loop {
            if let Some(frame) = fresh(Instant::now(), &mut grab).await {
                return frame;
            }
            tokio::time::sleep(RETRY).await;
        }
    };
    tokio::time::timeout(GRAB_LIMIT, new).await.ok()
}

/// What the helper's answer means for the heading.
fn found(home: &HomePose, outcome: LiveOutcome) -> Found {
    let at = match outcome {
        LiveOutcome::Located(at) => at,
        LiveOutcome::NotLocated(why) if why.is_permanent() => return Found::Never,
        LiveOutcome::NotLocated(_) => return Found::NotNow,
    };
    let at_home = match judge(home, outcome) {
        HomeCheck::Home => true,
        HomeCheck::Elsewhere => false,
        // The pitch is too far off to trust the match.
        HomeCheck::Unknown => return Found::NotNow,
    };
    Found::Fix {
        turned_deg: turned_deg(home, at.yaw) as f32,
        home: at_home,
    }
}

/// A scan that live pictures can be placed on.
struct Scan {
    dir: PathBuf,
    home: HomePose,
}

/// The newest finished scan of `camera` under `root`, if its stitch placed the home frame. An
/// older scan is no stand-in for it.
fn newest_scan(root: &Path, camera: &DeviceId) -> Option<Scan> {
    let (_, dir, manifest) = std::fs::read_dir(root)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            // Links are not followed out of the scan folder.
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let dir = entry.path();
            let manifest = manifest_of(&dir, camera)?;
            let created = OffsetDateTime::parse(&manifest.created, &Rfc3339).ok()?;
            (manifest.outcome == ScanOutcome::Done).then_some((created, dir, manifest))
        })
        .max_by_key(|(created, ..)| *created)?;
    if has_positions(&manifest) {
        return None;
    }
    let home = home_pose(&manifest)?;
    Some(Scan { dir, home })
}

/// The camera told the scan where it points, so its heading comes from that.
fn has_positions(manifest: &ScanManifest) -> bool {
    let mut frames = manifest.frames.iter();
    frames.any(|f| matches!(f.anchor, Anchor::Absolute { .. }))
}

#[cfg(test)]
#[path = "locate_tests.rs"]
mod tests;
