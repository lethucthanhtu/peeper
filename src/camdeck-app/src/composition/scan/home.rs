//! Runs the check of whether the camera came home after a scan: finds what the check needs,
//! and answers the scan with what it said. The scan keeps its stream open for it, so this opens
//! no camera session, and it never sends the camera a command.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use camdeck_core::ids::DeviceId;
use camdeck_media::runner::TileHandle;

use super::check::{Helper, SharedDetector, locate_live};
use super::judge::{HomePose, check_home, home_pose};
use super::session::{self, SharedWork};
use super::store::read_manifest;
use super::{Notifier, Runtime, grab, load_detector, reply, stitch};
use crate::state::scan::{HomeCheck, ScanInput};

/// Compares what camera `device` shows from `not_before` on with the stitched scan `seq`, and
/// answers with [`ScanInput::HomeChecked`]. Whatever is missing makes that answer
/// [`HomeCheck::Unknown`].
pub(super) fn start_check(
    rt: &Runtime,
    seq: u64,
    device: &DeviceId,
    not_before: Instant,
    n: Notifier,
) {
    let found = session::work(seq)
        .zip(rt.tiles.handles.get(device).cloned())
        .zip(stitch::helper_path().ok());
    let Some(((work, tile), exe)) = found else {
        return reply(&n, seq, ScanInput::HomeChecked(HomeCheck::Unknown));
    };
    let helper = Helper {
        exe,
        data_dir: rt.data_dir().root().to_owned(),
    };
    let task = rt.handle.spawn(async move {
        let said = check(&helper, work, &tile, not_before).await;
        reply(&n, seq, ScanInput::HomeChecked(said));
    });
    if !session::set_helper_task(seq, task.abort_handle()) {
        task.abort();
    }
}

/// `Unknown` when the scan gives nothing to compare with.
async fn check(
    helper: &Helper,
    work: SharedWork,
    tile: &TileHandle,
    not_before: Instant,
) -> HomeCheck {
    let ready = tokio::task::spawn_blocking(move || prepare(&work)).await;
    let Some((dir, home, detector)) = ready.ok().flatten() else {
        return HomeCheck::Unknown;
    };
    let (dir, detector) = (dir.as_path(), &detector);
    check_home(
        &home,
        not_before,
        |from| async move { grab(tile, from).await.map(|(frame, _)| frame) },
        |frame| locate_live(helper, dir, detector, frame),
    )
    .await
}

/// The scan's folder, where its home frame looks, and its mask model. The scan saves no more
/// frames by now, so the model can leave it.
fn prepare(work: &SharedWork) -> Option<(PathBuf, HomePose, SharedDetector)> {
    let mut work = session::lock(work);
    let dir = work.folder.as_ref()?.dir().to_owned();
    // From the disk: the helper wrote the stitch there, not into the scan's own copy.
    let home = home_pose(&read_manifest(&dir).ok()?)?;
    // Without a model the check writes nothing and says so.
    let detector = work.detector.take().or_else(|| load_detector().ok());
    Some((dir, home, Arc::new(Mutex::new(detector))))
}
