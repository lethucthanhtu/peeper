//! App side of the spatial site map (ADR-0064, spec 2026-12-09-spatial-map-design).
//!
//! The pure logic lives in `camdeck-geo` and `camdeck-sitemap`; this module only wires it into
//! the app's reducer:
//! - [`update`] is the sub-reducer for [`SitemapMsg`]; it forwards the build messages to
//!   `camdeck_sitemap::build::update` and turns its effects into [`SitemapEffect`]s that the
//!   composition root runs (`composition::sitemap`);
//! - [`observe`] watches the effects the app is about to run and tells the pose tracker when a
//!   camera was moved, so its stored pose stops applying.
//!
//! The map moves a camera in two ways only. The first: it runs panorama scans, one after another
//! ([`sweep`]). The owner asks for them with "Sweep PTZ cameras first", or the open Map screen
//! scans the PTZ cameras that are due by itself ([`due_plans`], ADR-0078 section 4). Those moves
//! belong to the scan feature's own `Start`. The second: a camera that a crash left turned away
//! during a scan is sent home, once ([`recovery`]). To all other moves the map only reacts.
//! [`SitemapEffect::SendHome`] is the only [`SitemapEffect`] that can move a camera (the test
//! `no_sitemap_effect_moves_a_camera` matches every variant), and the site file holds no tracks,
//! appearance data or per-crossing timestamps.

use std::collections::BTreeMap;

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_geo::{Estimate, Method};
use camdeck_sitemap::build::{Build, Frames};
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::{CameraKey, ViewKey};

mod analysis;
mod auto_scan;
mod daylight;
mod edit;
mod facing;
mod grid;
mod heading;
mod heading_undo;
mod layout;
mod live_heading;
mod offline;
mod pairs;
pub(crate) mod recovery;
mod scan_record;
pub mod sweep;
mod update;
pub mod zones;

#[cfg(test)]
pub(crate) mod tests;

pub use analysis::{CameraAnalysis, Look, Sighting};
pub(crate) use auto_scan::Visit;
pub(crate) use auto_scan::unix_now;
pub use auto_scan::{Now, due_plans};
pub use daylight::{DAYLIGHT_HOUR, Retry, next_daylight};
pub use edit::{DistanceRefused, MAX_POSITION_M, clean_edit, distance_between, distance_edit};
pub use facing::facings;
pub(crate) use facing::{forget, observed};
pub use grid::{reach_m, regrid};
pub use heading_undo::HeadingUndo;
pub use layout::{build_all, build_site};
pub(crate) use live_heading::jumped as scene_jumped;
pub use live_heading::{Found, StopSignal};
pub(crate) use offline::all_offline;
pub use pairs::{MIN_INLIER_SHARE, inlier_share};
pub use recovery::CancelFlag;
pub use scan_record::{ScanBook, ScanRecord, ScanRecords, ScanState};
pub(crate) use update::{device_of, key_of};
pub use update::{observe, observe_at, update};

/// Everything the site map keeps in the app state.
#[derive(Clone, Debug, Default)]
pub struct SitemapState {
    /// The Build-map state machine.
    pub build: Build,
    /// The map, once built or loaded.
    pub site: Option<SiteFile>,
    /// The file on disk is from a newer version or could not be opened: show what there is,
    /// never write the file.
    pub read_only: bool,
    /// Whether each camera view's pose still applies (a PTZ move makes it stale).
    pub poses: BTreeMap<ViewKey, PoseState>,
    /// Per-camera results of the running build, waiting for the solver.
    pub(crate) analyses: BTreeMap<CameraKey, CameraAnalysis>,
    /// "Try again in daylight": a build waiting for the next morning.
    pub retry: Retry,
    /// The panorama scans the map runs one after another, and what they found.
    pub sweep: sweep::Sweep,
    /// How the last scan of each PTZ camera went, which decides whether it is due again.
    pub scans: ScanBook,
    /// The cameras that go home after a crash.
    pub(crate) recovery: recovery::Recovery,
    /// The cameras whose heading is read from their live picture.
    live: live_heading::LiveHeadings,
    /// Whether the Map screen is open and had its automatic pass.
    pub(crate) visit: Visit,
    /// What each camera can do, as the Map screen last told ([`SitemapMsg::MapShown`]).
    pub(crate) ptz_caps: BTreeMap<DeviceId, PtzCaps>,
    /// The pans the PTZ observer read, per camera, for the facing marks. In memory only.
    pub pans: BTreeMap<CameraKey, camdeck_sitemap::facing::PanTrack>,
    /// The 3D first build started from the Map screen (ADR-0073).
    pub build3d: crate::build3d::Build3d,
    /// Bumped by "Forget learned paths": the learned-paths saver wipes the file and its RAM
    /// counts when this changes.
    pub forget_learned: u64,
}

/// Input to [`update`].
#[derive(Clone, Debug)]
pub enum SitemapMsg {
    /// Startup: read `site.json`.
    Load,
    /// The result of reading `site.json` (`None` when there is no usable file).
    Loaded(Option<Box<camdeck_sitemap::model::Opened<SiteFile>>>),
    /// `site.json` exists but could not be opened (broken, or unreadable right now). The file is
    /// kept as it is: the map is locked read-only so a build or an edit cannot overwrite it.
    Unreadable,
    /// The owner pressed "Build map from cameras" (or "Build again").
    StartBuild,
    /// The owner pressed Cancel. During a sweep this stops the running scan and drops the other
    /// cameras; the build from stills follows once the camera is home.
    CancelBuild,
    /// The owner pressed "Forget learned paths" on the Map toolbar.
    ForgetLearned,
    /// The owner pressed Build map with "Sweep PTZ cameras first" ticked. Each pair is a PTZ
    /// camera and the scan plan the UI made for it; no session approval is needed (ADR-0078
    /// section 4). The cameras are scanned one after another, then the normal build runs.
    SweepThenBuild(Vec<(camdeck_core::ids::DeviceId, crate::state::scan::ScanPlan)>),
    /// The Map screen is open. Carries what each PTZ camera can do, which only the running
    /// streams know; a camera not listed is never scanned. Scans the cameras that are due, one
    /// after another, then builds. Safe to send again: it does nothing when the map is
    /// read-only, a build or a pass is running, or no camera is due.
    MapShown(Vec<(DeviceId, PtzCaps)>),
    /// The Map screen was left: the running scan finishes and the camera goes home, no further
    /// camera starts, and the build follows.
    MapHidden,
    /// The owner flipped "Auto-turn to scan" or switched Eco off; the settings already hold the new
    /// value (ADR-0088).
    AutoScanSwitched,
    /// The scan records were read (empty when there is no file yet).
    ScansLoaded(ScanRecords),
    /// The scan records exist but could not be read. The file is kept as it is and no camera
    /// moves by itself in this session.
    ScansUnreadable,
    /// Writing the scan records ended.
    ScansSaved {
        /// The ticket of the [`SitemapEffect::SaveScans`] this answers.
        ticket: u64,
        /// The records are on the disk.
        ok: bool,
    },
    /// Sending a camera home ended, well or not. No proof that the camera arrived.
    SentHome {
        /// The ticket of the [`SitemapEffect::SendHome`] this answers.
        ticket: u64,
    },
    /// The wait of [`SitemapEffect::WakeLive`] with this ticket is over.
    LiveWake(u64),
    /// The live picture of one camera was compared with its scan.
    LiveLocated {
        /// The ticket of the [`SitemapEffect::LocateLive`] this answers.
        ticket: u64,
        /// What it says.
        found: Found,
    },
    /// The owner asked to build again at the next [`DAYLIGHT_HOUR`]:00.
    RetryInDaylight,
    /// The owner cancelled that wait.
    CancelRetry,
    /// The wait with this ticket is over.
    DaylightDue(u64),
    /// The wait with this ticket could not run (the local time is unknown).
    RetryLost(u64),
    /// The stills of one camera are in (or could not be taken).
    Grabbed {
        /// The canonical camera.
        cam: CameraKey,
        /// What the stills are.
        frames: Frames,
    },
    /// One camera's analysis finished; `None` when no ground could be found.
    Analysed {
        /// The canonical camera.
        cam: CameraKey,
        /// What was found.
        analysis: Option<Box<CameraAnalysis>>,
    },
    /// The solver placed the cameras and filled the grid.
    Solved(Box<SiteFile>),
    /// Something outside the machine failed (disk, helper); the text is shown.
    Failed(String),
    /// The owner changed a camera: dragged it, or set its height or heading.
    Edit(ViewKey, camdeck_sitemap::model::OwnerEdit),
    /// The owner named (or cleared the name of) a blind spot.
    RenameBlindSpot {
        /// The stable blind-spot key.
        key: u32,
        /// The new name; `None` or blank clears it.
        name: Option<String>,
    },
    /// The owner knows the distance between two cameras.
    SetKnownDistance {
        /// One camera.
        a: CameraKey,
        /// The other camera; it is the one that moves.
        b: CameraKey,
        /// The distance, metres.
        metres: f32,
    },
    /// The owner answered how a camera is mounted (inside or outside). The detected estimate
    /// stays; [`camdeck_sitemap::model::Mount::Unknown`] clears the owner's answer.
    SetMountFact {
        /// The camera.
        camera: CameraKey,
        /// The owner's answer.
        mount: camdeck_sitemap::model::Mount,
    },
    /// Takes back the heading the owner just set: the map holds the estimate from before again.
    /// Does nothing when the map or that heading changed since.
    UndoHeading(HeadingUndo),
    /// The PTZ observer read this pan (ONVIF generic, -1..1) from a camera, as it already does
    /// to find the preset; nothing extra is asked of the camera.
    Panned(camdeck_core::ids::DeviceId, f32),
    /// A step of the 3D first build (ADR-0073).
    Build3d(crate::build3d::Build3dMsg),
}

/// Work for the composition root. Only [`SitemapEffect::SendHome`] moves a camera. The others read
/// pictures the cameras already produce, compute, and read or write files under
/// `<DataDir>/sitemap`.
#[derive(Clone, Debug, PartialEq)]
pub enum SitemapEffect {
    /// Read `site.json`; answers with [`SitemapMsg::Loaded`].
    Load,
    /// Grab main-stream stills; answers with [`SitemapMsg::Grabbed`].
    GrabStills {
        /// The canonical camera.
        cam: CameraKey,
        /// How many stills.
        n: u8,
        /// Seconds between stills.
        spacing_s: u16,
    },
    /// Analyse the stills of one camera; answers with [`SitemapMsg::Analysed`].
    Analyse(CameraKey),
    /// Place the cameras and fill the grid; answers with [`SitemapMsg::Solved`].
    Solve {
        /// Every camera of the build; one without an analysis keeps its place or goes on the
        /// unlinked row.
        cams: Vec<CameraKey>,
        /// What each camera's analysis found.
        analyses: Vec<CameraAnalysis>,
        /// The map as it is now, so the owner's edits and blind-spot names carry over.
        previous: Option<Box<SiteFile>>,
    },
    /// Write the site file atomically.
    Save(Box<SiteFile>),
    /// Delete every temporary still of the build.
    DeleteStills,
    /// Wait until the next [`DAYLIGHT_HOUR`]:00 local time; answers with
    /// [`SitemapMsg::DaylightDue`].
    WakeInDaylight {
        /// The ticket to answer with.
        ticket: u64,
    },
    /// Read `scans.json`; answers with [`SitemapMsg::ScansLoaded`] or
    /// [`SitemapMsg::ScansUnreadable`].
    LoadScans,
    /// Write `scans.json` atomically; answers with [`SitemapMsg::ScansSaved`].
    SaveScans {
        /// Every record, not only the changed one.
        records: ScanRecords,
        /// The ticket to answer with.
        ticket: u64,
    },
    /// Place the live picture of a camera on its last scan; answers with
    /// [`SitemapMsg::LiveLocated`], or not at all once stopped. It only reads the picture.
    LocateLive {
        /// The camera.
        device: DeviceId,
        /// The ticket to answer with.
        ticket: u64,
        /// Ends the work early.
        stop: StopSignal,
    },
    /// Wait, then answer with [`SitemapMsg::LiveWake`].
    WakeLive {
        /// The ticket to answer with.
        ticket: u64,
        /// How long.
        after: std::time::Duration,
    },
    /// Recall the home preset of a camera that a crash left turned away; answers with
    /// [`SitemapMsg::SentHome`], also when the camera never does. Only [`recovery`] creates it.
    SendHome {
        /// The camera.
        device: DeviceId,
        /// Its home.
        preset: PresetId,
        /// The ticket to answer with.
        ticket: u64,
        /// Set when a manual command came first: then nothing is sent, but it is answered.
        cancelled: CancelFlag,
    },
    /// Work of the 3D first build; it runs a local helper, never a camera.
    Build3d(crate::build3d::Build3dEffect),
}

/// A default value that is not measured: wide enough to read as Low.
pub(crate) fn default_estimate(value: f32, sigma: f32) -> Estimate<f32> {
    Estimate {
        value,
        cov: sigma * sigma,
        source: camdeck_geo::Source::Default,
    }
}

/// A value measured from evidence in the pictures.
pub(crate) fn measured(value: f32, cov: f32, method: Method) -> Estimate<f32> {
    Estimate {
        value,
        cov,
        source: camdeck_geo::Source::Auto(method),
    }
}
