//! The sub-reducer of the site map and the PTZ observer.

use std::collections::BTreeMap;
use std::time::Instant;

use camdeck_sitemap::build::{self, BuildEffect, BuildMsg, BuildState, Summary};
use camdeck_sitemap::model::{OwnerEdit, SiteFile};
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::pose_watch::{MoveCause, on_ptz};
use camdeck_sitemap::{CameraKey, ViewKey};

use super::Now;
use super::auto_scan;
use super::heading::forget_moved_headings;
use super::layout::without_new_offline;
use super::offline;
use super::recovery;
use super::sweep;
use super::{SitemapEffect, SitemapMsg, SitemapState, distance_edit, live_heading, regrid};
use crate::state::{AppState, Effect, PtzCmd};
use crate::story::preset_slot;

impl SitemapState {
    /// Whether a PTZ scan or a build runs: the map can be looked at then, not changed.
    pub(crate) fn is_scanning(&self) -> bool {
        self.build.is_busy() || self.sweep.is_active()
    }

    /// Whether the owner may change the map now: it may be written, and no scan or 2D build is
    /// about to replace it. A 3D build does not count: an edit made during one is kept and the
    /// 3D result is dropped ([`crate::build3d::flow`]).
    pub(crate) fn editable(&self) -> bool {
        !self.read_only && !self.is_scanning()
    }
}

/// The canonical key of the physical camera `id` belongs to (ADR-0060).
pub(crate) fn key_of(state: &AppState, id: &camdeck_core::ids::DeviceId) -> CameraKey {
    CameraKey(state.area_group(id).0.as_str().to_owned())
}

/// The camera whose map key is `key`: the inverse of [`key_of`].
pub(crate) fn device_of(state: &AppState, key: &CameraKey) -> Option<camdeck_core::ids::DeviceId> {
    state
        .canonical_cameras()
        .into_iter()
        .find(|id| key_of(state, id) == *key)
}

/// The effects of the map as effects of the app.
pub(super) fn wrap(effects: impl IntoIterator<Item = SitemapEffect>) -> Vec<Effect> {
    effects.into_iter().map(Effect::Sitemap).collect()
}

/// Applies one [`SitemapMsg`]. Of the [`SitemapEffect`]s it returns only
/// [`SitemapEffect::SendHome`] moves a camera ([`recovery`]). The messages that run panorama scans
/// ([`sweep`]) also return the effects of the scan feature, which do too.
///
/// The first time a map exists, it also asks the 3D gate to look at this PC, so the Map screen can
/// say at once whether the first 3D build is possible (developer-preview builds only).
pub fn update(state: &mut AppState, m: SitemapMsg) -> Vec<Effect> {
    update_at(state, m, Now::at(Instant::now()))
}

/// [`update`] at a given moment.
pub(super) fn update_at(state: &mut AppState, m: SitemapMsg, now: Now) -> Vec<Effect> {
    live_heading::enforce(state);
    let mut effects = step(state, m, now);
    effects.extend(wrap(live_heading::follow(state, now.tick)));
    if state.preview
        && state.sitemap.site.is_some()
        && matches!(
            state.sitemap.build3d.state,
            crate::build3d::Build3dState::Unchecked
        )
    {
        effects.extend(build3d(
            &mut state.sitemap,
            crate::build3d::Build3dMsg::Check,
        ));
    }
    effects
}

fn step(state: &mut AppState, m: SitemapMsg, now: Now) -> Vec<Effect> {
    match m {
        SitemapMsg::Load => wrap([SitemapEffect::Load]),
        SitemapMsg::Loaded(opened) => {
            if let Some(opened) = opened {
                let site = opened.file;
                state.sitemap.read_only = opened.read_only;
                keep_moved(&mut state.sitemap, &site);
                state.sitemap.site = Some(site);
            }
            Vec::new()
        }
        SitemapMsg::Unreadable => {
            state.sitemap.read_only = true;
            Vec::new()
        }
        SitemapMsg::ForgetLearned => {
            state.sitemap.forget_learned = state.sitemap.forget_learned.wrapping_add(1);
            Vec::new()
        }
        SitemapMsg::StartBuild => {
            if state.sitemap.sweep.is_active() {
                return Vec::new();
            }
            state.sitemap.sweep.reset();
            start(state)
        }
        SitemapMsg::SweepThenBuild(plans) => {
            if sweep::may_begin(state) {
                auto_scan::plan_homes(state, &plans);
            }
            sweep::begin(state, plans, now)
        }
        SitemapMsg::MapShown(caps) => auto_scan::shown(state, caps, now),
        SitemapMsg::MapHidden => auto_scan::hidden(state),
        SitemapMsg::AutoScanSwitched => auto_scan::switched(state, now),
        SitemapMsg::ScansLoaded(file) => auto_scan::loaded(state, file, now),
        SitemapMsg::ScansUnreadable => {
            state.sitemap.scans.unreadable();
            Vec::new()
        }
        SitemapMsg::ScansSaved { ticket, ok } => {
            let mut fx = recovery::record_saved(state, ticket, ok, now);
            fx.extend(sweep::record_saved(state, ticket, ok, now));
            fx
        }
        SitemapMsg::SentHome { ticket } => recovery::answered(state, ticket, now),
        SitemapMsg::LiveWake(ticket) => {
            state.sitemap.live.woke(ticket);
            Vec::new()
        }
        SitemapMsg::LiveLocated { ticket, found } => wrap(live_heading::located(
            &mut state.sitemap,
            ticket,
            found,
            now.tick,
        )),
        SitemapMsg::CancelBuild if state.sitemap.sweep.is_active() => sweep::cancel(state, now),
        SitemapMsg::CancelBuild => forward(&mut state.sitemap, BuildMsg::Cancel),
        SitemapMsg::RetryInDaylight => {
            if state.sitemap.read_only || state.sitemap.retry.waiting {
                return Vec::new();
            }
            wait_for_daylight(&mut state.sitemap)
        }
        SitemapMsg::CancelRetry => {
            state.sitemap.retry.waiting = false;
            Vec::new()
        }
        SitemapMsg::RetryLost(ticket) => {
            state.sitemap.retry.take(ticket);
            Vec::new()
        }
        SitemapMsg::DaylightDue(ticket) => {
            if !state.sitemap.retry.take(ticket) {
                Vec::new()
            } else if state.sitemap.is_scanning() && !state.sitemap.read_only {
                // A build or a sweep is still running: try the next morning instead.
                wait_for_daylight(&mut state.sitemap)
            } else {
                start(state)
            }
        }
        SitemapMsg::Grabbed { cam, frames } => {
            forward(&mut state.sitemap, BuildMsg::Grabbed { cam, frames })
        }
        SitemapMsg::Analysed { cam, analysis } => {
            let ok = analysis.is_some();
            if let Some(a) = analysis {
                state.sitemap.analyses.insert(cam.clone(), *a);
            }
            forward(&mut state.sitemap, BuildMsg::Analysed { cam, ok })
        }
        SitemapMsg::Solved(site) => solved(&mut state.sitemap, *site),
        SitemapMsg::Failed(why) => forward(&mut state.sitemap, BuildMsg::Failed(why)),
        // A read-only map, and any map during a scan or a 2D build, stays on screen for viewing
        // only.
        SitemapMsg::Edit(..)
        | SitemapMsg::UndoHeading(_)
        | SitemapMsg::RenameBlindSpot { .. }
        | SitemapMsg::SetMountFact { .. }
        | SitemapMsg::SetKnownDistance { .. }
            if !state.sitemap.editable() =>
        {
            Vec::new()
        }
        SitemapMsg::Edit(view, edit) => edit_camera(&mut state.sitemap, view, edit),
        SitemapMsg::UndoHeading(undo) => super::heading_undo::undo(&mut state.sitemap, undo),
        SitemapMsg::RenameBlindSpot { key, name } => {
            let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
            let renamed =
                writable(&mut state.sitemap).is_some_and(|site| site.rename_blind_spot(key, name));
            if renamed {
                save(&state.sitemap)
            } else {
                Vec::new()
            }
        }
        SitemapMsg::SetMountFact { camera, mount } => {
            // `false` is an answer that changes nothing (a double click): do not rewrite the file.
            if !writable(&mut state.sitemap).is_some_and(|s| s.set_mount_fact(camera, mount)) {
                return Vec::new();
            }
            save(&state.sitemap)
        }
        SitemapMsg::SetKnownDistance { a, b, metres } => {
            let edit = state
                .sitemap
                .site
                .as_ref()
                .and_then(|site| distance_edit(site, &a, &b, metres).ok());
            match edit {
                Some((view, edit)) => edit_camera(&mut state.sitemap, view, edit),
                None => Vec::new(),
            }
        }
        SitemapMsg::Panned(id, pan) => {
            super::facing::on_pan(state, &id, pan);
            Vec::new()
        }
        // The scan or 2D build is about to replace the map a 3D build would start from.
        SitemapMsg::Build3d(crate::build3d::Build3dMsg::Start) if state.sitemap.is_scanning() => {
            Vec::new()
        }
        SitemapMsg::Build3d(m) => build3d(&mut state.sitemap, m),
    }
}

/// Runs one message through the 3D build. A finished map replaces the 2D one in memory at once,
/// as a loaded file would, so a later 2D save writes on top of it, never over it. If its save
/// fails, the 2D map is put back, so the poses are placed from it again.
fn build3d(s: &mut SitemapState, m: crate::build3d::Build3dMsg) -> Vec<Effect> {
    let ended = matches!(m, crate::build3d::Build3dMsg::Ended(_));
    let effects = crate::build3d::flow::update(&mut s.build3d, &mut s.site, s.read_only, m);
    for e in &effects {
        if let crate::build3d::Build3dEffect::Install { site, .. } = e {
            keep_moved(s, site);
        }
    }
    if ended && let Some(site) = s.site.take() {
        keep_moved(s, &site);
        s.site = Some(site);
    }
    wrap(effects.into_iter().map(SitemapEffect::Build3d))
}

fn wait_for_daylight(s: &mut SitemapState) -> Vec<Effect> {
    let ticket = s.retry.arm();
    wrap([SitemapEffect::WakeInDaylight { ticket }])
}

/// The site, unless there is none or it came from a newer version (shown, never written).
pub(super) fn writable(s: &mut SitemapState) -> Option<&mut SiteFile> {
    if s.read_only { None } else { s.site.as_mut() }
}

fn save(s: &SitemapState) -> Vec<Effect> {
    match (&s.site, s.read_only) {
        (Some(site), false) => wrap([SitemapEffect::Save(Box::new(site.clone()))]),
        _ => Vec::new(),
    }
}

pub(super) fn start(state: &mut AppState) -> Vec<Effect> {
    if state.sitemap.read_only || state.sitemap.build.is_busy() {
        return Vec::new();
    }
    state.sitemap.retry.waiting = false;
    let cams: Vec<CameraKey> = state
        .canonical_cameras()
        .iter()
        .map(|id| CameraKey(id.as_str().to_owned()))
        .collect();
    state.sitemap.analyses.clear();
    forget_moved_headings(&mut state.sitemap);
    let offline = offline::cameras(state, &cams);
    forward(&mut state.sitemap, BuildMsg::Start { cams, offline })
}

/// Runs one message through the build machine and turns its effects into app effects.
fn forward(s: &mut SitemapState, m: BuildMsg) -> Vec<Effect> {
    let effects = build::update(&mut s.build, m);
    let out = effects
        .into_iter()
        .flat_map(|e| to_effects(s, e))
        .collect::<Vec<_>>();
    if matches!(
        s.build.state(),
        BuildState::Idle | BuildState::Ready | BuildState::Failed(_)
    ) {
        s.analyses.clear();
    }
    out
}

fn to_effects(s: &SitemapState, e: BuildEffect) -> Vec<Effect> {
    match e {
        BuildEffect::GrabStills { cam, n, spacing_s } => {
            wrap([SitemapEffect::GrabStills { cam, n, spacing_s }])
        }
        BuildEffect::Analyse(cam) => wrap([SitemapEffect::Analyse(cam)]),
        BuildEffect::Solve => {
            log_summary(s.build.summary());
            wrap([SitemapEffect::Solve {
                cams: without_new_offline(s.build.cameras(), &s.build.offline(), s.site.as_ref()),
                analyses: s.sweep.with_fov(s.analyses.values()),
                previous: s.site.clone().map(Box::new),
            }])
        }
        BuildEffect::Save => save(s),
        BuildEffect::DeleteStills => wrap([SitemapEffect::DeleteStills]),
    }
}

/// One line per build with counts only: never a camera id, name or address.
fn log_summary(sum: Summary) {
    tracing::info!(
        cameras = sum.total(),
        placed = sum.placed,
        offline = sum.offline,
        night = sum.night,
        no_picture = sum.no_picture,
        no_ground = sum.no_ground,
        "site map: build finished"
    );
}

fn solved(s: &mut SitemapState, site: SiteFile) -> Vec<Effect> {
    if *s.build.state() != BuildState::Draft {
        return Vec::new();
    }
    let mut site = site;
    for (camera, reach) in s.sweep.take_reaches() {
        site.set_reach(camera, reach);
    }
    mark_known(s, &site);
    // The new map's headings are where the cameras look now: take new pan anchors.
    s.pans.clear();
    for cam in s.analyses.keys() {
        s.live.rebuilt(cam);
    }
    s.site = Some(site);
    forward(s, BuildMsg::Solved)
}

/// A freshly solved map was built from what the cameras show now: every view of a camera looked
/// at in this build is where it says, even one that moved before the build started. A camera
/// with no picture this time kept its old place, so a recorded move still stands.
fn mark_known(s: &mut SitemapState, site: &SiteFile) {
    let looked_at = &s.analyses;
    place(&mut s.poses, site, |cam| looked_at.contains_key(cam));
}

/// A map loaded from disk may be older than a move made since: a view with a recorded move keeps
/// its Settling/Unknown state, the rest are where the map says.
fn keep_moved(s: &mut SitemapState, site: &SiteFile) {
    place(&mut s.poses, site, |_| false);
}

/// Marks the views of `site` known, except moved ones of cameras that are not `fresh`.
fn place(
    poses: &mut BTreeMap<ViewKey, PoseState>,
    site: &SiteFile,
    fresh: impl Fn(&CameraKey) -> bool,
) {
    for (view, pose) in &site.cameras {
        let moved = poses
            .get(view)
            .is_some_and(|p| !matches!(p, PoseState::Known { .. }));
        if fresh(&view.camera) || !moved {
            poses.insert(view.clone(), known(view, pose));
        }
    }
}

fn known(view: &ViewKey, pose: &camdeck_sitemap::pose::CameraPose) -> PoseState {
    PoseState::Known {
        view: view.view,
        pose: pose.clone(),
    }
}

fn edit_camera(s: &mut SitemapState, view: ViewKey, edit: OwnerEdit) -> Vec<Effect> {
    let Some(edit) = super::clean_edit(edit) else {
        return Vec::new();
    };
    let Some(site) = writable(s) else {
        return Vec::new();
    };
    if !site.cameras.contains_key(&view) {
        return Vec::new();
    }
    site.set_edit(view.clone(), edit);
    redraw(s, &view)
}

/// Draws the map again after the pose of `view` changed, tells the pose tracker, and saves.
pub(super) fn redraw(s: &mut SitemapState, view: &ViewKey) -> Vec<Effect> {
    if let Some(site) = s.site.as_mut() {
        regrid(site);
    }
    if let (Some(site), Some(PoseState::Known { pose, .. })) =
        (s.site.as_ref(), s.poses.get_mut(view))
        && let Some(new) = site.cameras.get(view)
    {
        *pose = new.clone();
    }
    save(s)
}

/// Tells the pose tracker about a PTZ move that is about to run. See [`observe_at`].
pub fn observe(state: &mut AppState, effect: &Effect) {
    observe_at(state, effect, Instant::now());
}

/// A move of a PTZ camera (a velocity move, pointing at the picture, a preset recall, a scheduled
/// preset, a scan step or park) makes the stored pose of every view of that camera stale: it is
/// "settling" until the map can match what it sees again. Stop, Save, Delete and Rename move
/// nothing and change nothing. This only reads the effect; it never produces one.
pub fn observe_at(state: &mut AppState, effect: &Effect, now: Instant) {
    live_heading::enforce(state);
    let (id, cause) = match effect {
        Effect::Ptz(id, cmd) => match cause_of(cmd) {
            Some(cause) => (id, cause),
            None => return super::facing::not_moving(state, id, cmd, now),
        },
        Effect::ScheduledGotoPreset {
            device,
            preset_number,
            ..
        } => (
            device,
            MoveCause::ScheduledPreset(preset_slot(&preset_number.to_string())),
        ),
        Effect::Scan(scan) => match super::facing::scan_move(scan) {
            Some(moved) => moved,
            None => return,
        },
        Effect::Sitemap(SitemapEffect::SendHome { device, preset, .. }) => (
            device,
            MoveCause::ScheduledPreset(preset_slot(preset.as_str())),
        ),
        _ => return,
    };
    let cam = key_of(state, id);
    super::facing::moving(state, &cam, effect, now);
    for (view, pose) in &mut state.sitemap.poses {
        if view.camera == cam {
            on_ptz(pose, cause, now);
        }
    }
}

fn cause_of(cmd: &PtzCmd) -> Option<MoveCause> {
    match cmd {
        PtzCmd::Move(v) if *v != camdeck_core::traits::PtzVelocity::default() => {
            Some(MoveCause::Manual)
        }
        PtzCmd::Point { .. } => Some(MoveCause::TapToPoint),
        PtzCmd::Goto(p) => Some(MoveCause::ScheduledPreset(preset_slot(p.as_str()))),
        PtzCmd::Move(_)
        | PtzCmd::Stop
        | PtzCmd::SavePreset(_)
        | PtzCmd::RenamePreset { .. }
        | PtzCmd::DeletePreset(_) => None,
    }
}
