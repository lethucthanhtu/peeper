//! Whether a camera stands at home after a panorama scan (ADR-0078 section 4). A scan turns the
//! camera and sends it home; until that return is confirmed nobody knows where it looks, so the
//! map must not draw the stored heading.
//!
//! Two things are combined: the [`ScanRecord`], which outlives a restart, and the last move of
//! the camera in this session. Nothing here moves a camera.

use std::time::Instant;

use camdeck_core::ids::PresetId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::pose_watch::ready_to_match;

use crate::sitemap::scan_record::{ScanRecord, ScanState};
use crate::sitemap::{SitemapEffect, SitemapState};

/// What the last move of a camera was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aim {
    /// A scan moved it, its way home included.
    Scan,
    /// A recall of its home preset.
    Home,
    /// Any other move.
    Other,
    /// A preset recall that was stopped before the camera arrived.
    Stopped,
}

/// The last scan of this session that moved a camera.
#[derive(Clone, Debug)]
struct LastScan {
    /// The record at its last move. An equal record says nothing about this scan.
    before: Option<ScanRecord>,
    /// The scan ended and the camera confirmed its return.
    returned: bool,
}

/// What this session did to the direction of one camera.
#[derive(Clone, Debug, Default)]
pub(in crate::sitemap) struct Turned {
    aim: Option<Aim>,
    scan: Option<LastScan>,
    /// The record when a recall was last stopped midway, once the records were read. An equal
    /// record says nothing about where the camera stopped.
    at_stop: Option<Option<ScanRecord>>,
    /// The home preset the last scan went back to.
    pub(super) home: Option<PresetId>,
    /// A pan was taken as the anchor before the scan records were read.
    doubtful: bool,
}

/// The scan of `record` may have moved the camera.
fn moved(record: &ScanRecord) -> bool {
    record.state == ScanState::Started || record.moves > 0
}

fn returned(record: &ScanRecord) -> bool {
    record.parked == Some(true)
}

/// The recorded scan may have moved `cam`, and its return is not confirmed.
fn record_is_open(s: &SitemapState, cam: &CameraKey) -> bool {
    s.scans.get(cam).is_some_and(|r| moved(&r) && !returned(&r))
}

/// A scan may have moved `cam`, and neither its record nor this session confirms the return.
pub(in crate::sitemap) fn return_is_open(s: &SitemapState, cam: &CameraKey) -> bool {
    let turned = s.sweep.turned.get(cam);
    match turned.and_then(|t| t.scan.as_ref()) {
        Some(scan) => {
            !scan.returned
                && !s
                    .scans
                    .get(cam)
                    .is_some_and(|r| returned(&r) && scan.before.as_ref() != Some(&r))
        }
        None => record_is_open(s, cam),
    }
}

/// A picture taken now shows that `cam` stands at home. Returns the save of its record, if that
/// did not say so yet.
pub(in crate::sitemap) fn confirm_home(
    s: &mut SitemapState,
    cam: &CameraKey,
) -> Option<SitemapEffect> {
    scan_ended(s, cam, true);
    let mut record = s.scans.get(cam).filter(|r| !returned(r))?;
    record.parked = Some(true);
    s.scans.set(cam.clone(), Some(record))
}

/// The state that decides where `cam` looks at `now`, given `pose`, the state of its view on the
/// map: none when it stands at home, `lost` when a scan moved it and nothing says where it looks,
/// and `pose` itself when scans have no say.
pub(super) fn state_after_scan<'a>(
    s: &SitemapState,
    cam: &CameraKey,
    pose: Option<&'a PoseState>,
    lost: &'a PoseState,
    now: Instant,
) -> Option<&'a PoseState> {
    let turned = s.sweep.turned.get(cam);
    let last_scan = turned.and_then(|t| t.scan.as_ref());
    let record = s.scans.get(cam);
    let open = return_is_open(s, cam);
    let settled = pose.is_some_and(|p| ready_to_match(p, false, now));
    let arrived = settled || matches!(pose, Some(PoseState::Known { .. }));
    let scanned = last_scan.is_some() || record.as_ref().is_some_and(moved);
    let confirmed_since_stop = || {
        let at_stop = turned.and_then(|t| t.at_stop.as_ref());
        at_stop.is_some_and(|before| *before != record) && record.as_ref().is_some_and(returned)
    };
    match turned.and_then(|t| t.aim) {
        Some(Aim::Scan) if !open => None,
        Some(Aim::Home) if scanned && arrived => None,
        // A recall of another preset arrived: the map may know that preset's heading.
        Some(Aim::Other) if settled => pose,
        Some(Aim::Stopped) if confirmed_since_stop() => None,
        // Its pose still expects the preset it never reached.
        Some(Aim::Stopped) if scanned && !matches!(pose, Some(PoseState::Known { .. })) => {
            Some(lost)
        }
        _ if open => Some(lost),
        _ => pose,
    }
}

/// Notes a move of `cam` that is about to run. `scan_home` is the preset a scan sends it back to
/// with this move.
pub(super) fn note_move(
    s: &mut SitemapState,
    cam: &CameraKey,
    aim: Aim,
    scan_home: Option<&PresetId>,
) {
    settle_anchor(s, cam);
    let before = s.scans.get(cam);
    let turned = s.sweep.turned.entry(cam.clone()).or_default();
    turned.aim = Some(aim);
    if let Some(home) = scan_home {
        turned.home = Some(home.clone());
    }
    if aim == Aim::Scan {
        turned.scan = Some(LastScan {
            before,
            returned: false,
        });
        // The record of this scan replaces the one that could have settled the doubt.
        if std::mem::take(&mut turned.doubtful) {
            s.pans.remove(cam);
        }
    }
}

/// `pose` waits at `now` for a recalled preset to be reached.
pub(super) fn recall_under_way(pose: Option<&PoseState>, now: Instant) -> bool {
    pose.is_some_and(|p| {
        matches!(p, PoseState::Settling { expect, .. } if expect.is_some())
            && !ready_to_match(p, false, now)
    })
}

/// The preset recall of `cam` that is under way is stopped, so it no longer says where the
/// camera looks. The moves of a running scan are the scan's own matter.
pub(super) fn note_stop(s: &mut SitemapState, cam: &CameraKey) {
    let at_stop = s.scans.records().map(|r| r.0.get(cam).cloned());
    if let Some(turned) = s.sweep.turned.get_mut(cam)
        && matches!(turned.aim, Some(Aim::Home | Aim::Other))
    {
        turned.aim = Some(Aim::Stopped);
        turned.at_stop = at_stop;
    }
}

/// The scan of `cam` ended; `returned` says whether the camera confirmed that it is home. Scans
/// that leave no record are known only from here.
pub(in crate::sitemap) fn scan_ended(s: &mut SitemapState, cam: &CameraKey, returned: bool) {
    let turned = s.sweep.turned.get_mut(cam);
    if let Some(scan) = turned.and_then(|t| t.scan.as_mut()) {
        scan.returned = returned;
    }
}

/// A pan was read where the stored heading seems to apply. Before the scan records are read, an
/// open one may still say otherwise.
pub(super) fn note_anchor(s: &mut SitemapState, cam: &CameraKey) {
    if s.scans.records().is_none() {
        s.sweep.turned.entry(cam.clone()).or_default().doubtful = true;
    }
}

/// Once the scan records are read, drops the pans of `cam` when their anchor was taken after an
/// unconfirmed return.
pub(super) fn settle_anchor(s: &mut SitemapState, cam: &CameraKey) {
    if s.scans.records().is_none() {
        return;
    }
    let wrong = anchor_is_wrong(s, cam);
    if let Some(turned) = s.sweep.turned.get_mut(cam) {
        turned.doubtful = false;
    }
    if wrong {
        s.pans.remove(cam);
    }
}

/// The anchor of `cam` was taken before the records were read, and its record is open.
pub(super) fn anchor_is_wrong(s: &SitemapState, cam: &CameraKey) -> bool {
    s.sweep.turned.get(cam).is_some_and(|t| t.doubtful) && record_is_open(s, cam)
}
