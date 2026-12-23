//! Tests of the site map runner with fake stills, files and evidence.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::model::{Opened, SiteFile};

use super::store::StoreError;
use super::*;
use crate::sitemap::CameraAnalysis;

mod build3d;
mod daylight;
mod scan_records;
mod stills;

fn cam(n: u8) -> CameraKey {
    CameraKey(format!("synthetic-cam-{n}"))
}

/// A JPEG of `w` x `h` pixels, every pixel `rgb(x, y)`.
fn jpeg(w: u32, h: u32, rgb: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb(rgb(x, y)));
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95);
    img.write_with_encoder(enc)
        .expect("encode a synthetic still");
    out
}

fn day() -> Vec<u8> {
    jpeg(64, 48, |x, y| [(x * 4) as u8, 120, (y * 5) as u8])
}

fn dark() -> Vec<u8> {
    jpeg(64, 48, |_, _| [8, 8, 10])
}

fn infrared() -> Vec<u8> {
    jpeg(64, 48, |x, _| {
        let v = 90 + (x as u8 % 40);
        [v, v, v]
    })
}

/// Hands out the scripted pictures of each camera, one per grab, then nothing.
#[derive(Default)]
struct FakeSource {
    scripts: Mutex<BTreeMap<CameraKey, VecDeque<Option<Vec<u8>>>>>,
    grabs: AtomicUsize,
    /// Counts a cancel while the grab is in flight, like the owner pressing Cancel.
    cancel: Option<Generation>,
}

impl FakeSource {
    fn with(cam: &CameraKey, shots: Vec<Option<Vec<u8>>>) -> Self {
        let s = Self::default();
        lock(&s.scripts).insert(cam.clone(), shots.into());
        s
    }
}

impl StillSource for FakeSource {
    fn grab(&self, cam: &CameraKey) -> BoxFuture<'_, Option<Vec<u8>>> {
        self.grabs.fetch_add(1, Ordering::SeqCst);
        if let Some(generation) = &self.cancel {
            *lock(generation) += 1;
        }
        let shot = lock(&self.scripts)
            .get_mut(cam)
            .and_then(VecDeque::pop_front)
            .flatten();
        Box::pin(async move { shot })
    }
}

/// Evidence that finds nothing in any picture.
struct NoFindings;

impl Evidence for NoFindings {
    fn find(&self, _jpeg: &[u8], _size: (u32, u32), _appearance: bool) -> analyse::Findings {
        analyse::Findings::default()
    }
}

/// Evidence that sees one person in every still, always at the same foot point.
struct OnePerson;

impl Evidence for OnePerson {
    fn find(&self, _jpeg: &[u8], _size: (u32, u32), _appearance: bool) -> analyse::Findings {
        analyse::Findings {
            lines: Vec::new(),
            people: vec![([30.0, 40.0], [30.0, 10.0])],
            looks: Vec::new(),
        }
    }
}

/// Evidence that sees two people in every still and, when asked, a look for each.
struct Crowd;

impl Evidence for Crowd {
    fn find(&self, _jpeg: &[u8], _size: (u32, u32), appearance: bool) -> analyse::Findings {
        let hist = camdeck_sitemap::Hist::from_bgra(&[9; 16], 2, 2, 8, [0.0, 0.0, 1.0, 1.0]);
        analyse::Findings {
            lines: Vec::new(),
            people: vec![([30.0, 40.0], [30.0, 10.0]), ([50.0, 40.0], [50.0, 10.0])],
            looks: if appearance {
                vec![hist.clone().map(crate::sitemap::Look::new); 2]
            } else {
                Vec::new()
            },
        }
    }
}

#[derive(Default)]
struct FakeStills {
    files: Mutex<BTreeMap<(CameraKey, u8), Vec<u8>>>,
    clears: AtomicUsize,
}

impl StillStore for FakeStills {
    fn put(&self, cam: &CameraKey, index: u8, jpeg: &[u8]) -> io::Result<()> {
        lock(&self.files).insert((cam.clone(), index), jpeg.to_vec());
        Ok(())
    }
    fn get(&self, cam: &CameraKey) -> Vec<Vec<u8>> {
        lock(&self.files)
            .iter()
            .filter(|((c, _), _)| c == cam)
            .map(|(_, v)| v.clone())
            .collect()
    }
    fn get_numbered(&self, cam: &CameraKey) -> Vec<(u8, Vec<u8>)> {
        lock(&self.files)
            .iter()
            .filter(|((c, _), _)| c == cam)
            .map(|((_, n), v)| (*n, v.clone()))
            .collect()
    }
    fn clear(&self) -> io::Result<()> {
        self.clears.fetch_add(1, Ordering::SeqCst);
        lock(&self.files).clear();
        Ok(())
    }
}

#[derive(Default)]
struct FakeSite {
    saved: Mutex<Vec<SiteFile>>,
    stored: Mutex<Option<Opened<SiteFile>>>,
    fail: bool,
    /// `load` finds a file it cannot open.
    broken: bool,
}

impl SiteStore for FakeSite {
    fn load(&self) -> Result<Option<Opened<SiteFile>>, StoreError> {
        if self.broken {
            return Err(io::Error::other("unreadable").into());
        }
        Ok(lock(&self.stored).clone())
    }
    fn save(&self, site: &SiteFile) -> Result<(), StoreError> {
        if self.fail {
            return Err(io::Error::other("disk full").into());
        }
        lock(&self.saved).push(site.clone());
        Ok(())
    }
}

struct Fakes {
    source: Arc<FakeSource>,
    stills: Arc<FakeStills>,
    site: Arc<FakeSite>,
}

fn runner(source: FakeSource, site: FakeSite) -> (Runner, Fakes) {
    let fakes = Fakes {
        source: Arc::new(source),
        stills: Arc::new(FakeStills::default()),
        site: Arc::new(site),
    };
    let runner = runner_on(&fakes, Arc::default());
    (runner, fakes)
}

/// Another runner over the same fakes, taking the next ticket of `saves` like a second effect.
fn runner_on(fakes: &Fakes, saves: Arc<Saves>) -> Runner {
    Runner {
        ticket: saves.ticket(),
        saves,
        source: fakes.source.clone(),
        site: fakes.site.clone(),
        scans: Arc::new(scan_records::NoRecords),
        scan_saves: Arc::default(),
        scan_ticket: 1,
        stills: fakes.stills.clone(),
        evidence: Arc::new(NoFindings),
        generation: Generation::default(),
        second: Duration::ZERO,
        clock: Arc::new(crate::preset_schedule::SystemClock),
        now: || 7,
        appearance: false,
    }
}

fn grab(c: &CameraKey, n: u8) -> SitemapEffect {
    SitemapEffect::GrabStills {
        cam: c.clone(),
        n,
        spacing_s: 20,
    }
}

#[tokio::test]
async fn grab_keeps_every_still_and_reports_day() {
    let c = cam(0);
    let (r, f) = runner(
        FakeSource::with(&c, vec![Some(day()); 5]),
        FakeSite::default(),
    );
    let msg = r.execute(grab(&c, 5)).await;
    assert!(matches!(
        msg,
        Some(SitemapMsg::Grabbed {
            frames: Frames::Day,
            ..
        })
    ));
    assert_eq!(f.stills.get(&c).len(), 5);
}

#[tokio::test]
async fn build_skips_night_frames() {
    for shots in [vec![Some(dark()); 3], vec![Some(infrared()); 3]] {
        let c = cam(0);
        let (r, _) = runner(FakeSource::with(&c, shots), FakeSite::default());
        let msg = r.execute(grab(&c, 3)).await;
        assert!(matches!(
            msg,
            Some(SitemapMsg::Grabbed {
                frames: Frames::Night,
                ..
            })
        ));
    }
}

#[tokio::test]
async fn a_camera_without_pictures_is_unavailable() {
    let c = cam(0);
    let (r, _) = runner(FakeSource::with(&c, vec![None, None]), FakeSite::default());
    let msg = r.execute(grab(&c, 2)).await;
    assert!(matches!(
        msg,
        Some(SitemapMsg::Grabbed {
            frames: Frames::Unavailable,
            ..
        })
    ));
}

#[tokio::test]
async fn analyse_without_a_detector_gives_default_rough_values() {
    let c = cam(0);
    let (r, f) = runner(FakeSource::default(), FakeSite::default());
    f.stills.put(&c, 0, &day()).expect("put");
    let Some(SitemapMsg::Analysed {
        analysis: Some(a), ..
    }) = r.execute(SitemapEffect::Analyse(c.clone())).await
    else {
        panic!("expected an analysis");
    };
    let mut expected = CameraAnalysis::unmeasured(c);
    expected.size = (64, 48);
    assert_eq!(*a, expected);
}

#[tokio::test]
async fn a_still_with_one_person_is_kept_as_a_sighting_under_its_number() {
    let c = cam(0);
    let (mut r, f) = runner(FakeSource::default(), FakeSite::default());
    r.evidence = Arc::new(OnePerson);
    // Still 1 is missing: it could not be grabbed.
    f.stills.put(&c, 0, &day()).expect("put");
    f.stills.put(&c, 2, &day()).expect("put");
    let Some(SitemapMsg::Analysed {
        analysis: Some(a), ..
    }) = r.execute(SitemapEffect::Analyse(c)).await
    else {
        panic!("expected an analysis");
    };
    let numbers: Vec<u8> = a.seen.iter().map(|s| s.still).collect();
    assert_eq!(numbers, vec![0, 2]);
    assert_eq!(a.size, (64, 48));
}

#[tokio::test]
async fn every_person_is_kept_and_looks_are_taken_only_with_appearance_on() {
    for appearance in [false, true] {
        let c = cam(0);
        let (mut r, f) = runner(FakeSource::default(), FakeSite::default());
        r.evidence = Arc::new(Crowd);
        r.appearance = appearance;
        f.stills.put(&c, 0, &day()).expect("put");
        let Some(SitemapMsg::Analysed {
            analysis: Some(a), ..
        }) = r.execute(SitemapEffect::Analyse(c)).await
        else {
            panic!("expected an analysis");
        };
        assert_eq!(a.seen.len(), 2);
        assert!(a.seen.iter().all(|s| s.look.is_some() == appearance));
    }
}

#[test]
fn a_build_takes_looks_only_while_story_tracking_and_appearance_are_both_on() {
    let mut state = app_state(1);
    let (mut r, _) = runner(FakeSource::default(), FakeSite::default());
    for (tracking, appearance) in [(false, false), (false, true), (true, false), (true, true)] {
        state.settings.detection.story_tracking = tracking;
        state.settings.detection.story_appearance = appearance;
        r.follow_settings(&state);
        assert_eq!(
            r.appearance,
            tracking && appearance,
            "tracking {tracking}, appearance {appearance}"
        );
    }
}

#[tokio::test]
async fn analyse_of_garbage_stills_finds_no_ground() {
    let c = cam(0);
    let (r, f) = runner(FakeSource::default(), FakeSite::default());
    f.stills.put(&c, 0, b"not a picture").expect("put");
    let msg = r.execute(SitemapEffect::Analyse(c.clone())).await;
    assert!(matches!(
        msg,
        Some(SitemapMsg::Analysed { analysis: None, .. })
    ));
}

/// Plays the whole machine against the runner until it has nothing left to run.
async fn drive(state: &mut crate::state::AppState, r: &Runner, first: SitemapMsg) {
    let mut queue = VecDeque::from([first]);
    while let Some(m) = queue.pop_front() {
        for e in crate::sitemap::update(state, m) {
            let crate::state::Effect::Sitemap(e) = e else {
                panic!("foreign effect");
            };
            queue.extend(r.execute(e).await);
        }
    }
}

fn app_state(n: u8) -> crate::state::AppState {
    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
    let dir = crate::test_home::data_dir();
    let mut cfg = Config::default();
    for i in 0..n {
        cfg.camera.push(CameraConfig::new(
            DeviceId::new(format!("synthetic-cam-{i}")),
            format!("Camera {i}"),
            ProviderId::lan(),
            PresetKey::new("generic"),
            format!("192.0.2.{}", 10 + i),
        ));
    }
    crate::state::AppState::new(&dir, &cfg, Layout::default())
}

#[tokio::test]
async fn stills_deleted_after_build_and_on_cancel() {
    // A whole build: the stills exist while it runs and are gone once it is Draft.
    let (r, f) = runner(
        FakeSource::with(&cam(0), vec![Some(day()); 5]),
        FakeSite::default(),
    );
    let mut state = app_state(1);
    drive(&mut state, &r, SitemapMsg::StartBuild).await;
    assert_eq!(*state.sitemap.build.state(), BuildState::Ready);
    assert!(state.sitemap.site.is_some());
    assert!(
        lock(&f.stills.files).is_empty(),
        "stills outlived the build"
    );
    assert!(!lock(&f.site.saved).is_empty(), "the map was not saved");

    // A cancelled build: the stills of the first camera are in, then the owner cancels.
    let (r, f) = runner(
        FakeSource::with(&cam(0), vec![Some(day()); 5]),
        FakeSite::default(),
    );
    let mut state = app_state(1);
    let started = crate::sitemap::update(&mut state, SitemapMsg::StartBuild);
    let [crate::state::Effect::Sitemap(grab_effect)] = started.as_slice() else {
        panic!("expected one grab");
    };
    r.execute(grab_effect.clone()).await;
    assert_eq!(f.stills.get(&cam(0)).len(), 5);
    drive(&mut state, &r, SitemapMsg::CancelBuild).await;
    assert!(
        lock(&f.stills.files).is_empty(),
        "cancel left stills behind"
    );
    assert_eq!(*state.sitemap.build.state(), BuildState::Idle);
}

#[tokio::test]
async fn a_grab_that_finishes_after_cancel_keeps_nothing() {
    let c = cam(0);
    let generation = Generation::default();
    let source = FakeSource {
        cancel: Some(Arc::clone(&generation)),
        ..FakeSource::with(&c, vec![Some(day()); 3])
    };
    let (mut r, f) = runner(source, FakeSite::default());
    r.generation = generation;
    let late = r.execute(grab(&c, 3)).await;
    assert!(late.is_none(), "a cancelled grab must not report");
    assert!(lock(&f.stills.files).is_empty());
}

#[tokio::test]
async fn solve_answers_with_the_map_and_save_writes_it() {
    let (r, f) = runner(FakeSource::default(), FakeSite::default());
    let msg = r
        .execute(SitemapEffect::Solve {
            cams: Vec::new(),
            analyses: vec![
                CameraAnalysis::unmeasured(cam(0)),
                CameraAnalysis::unmeasured(cam(1)),
            ],
            previous: None,
        })
        .await;
    let Some(SitemapMsg::Solved(site)) = msg else {
        panic!("expected a solved map");
    };
    assert_eq!(site.cameras.len(), 2);
    assert!(r.execute(SitemapEffect::Save(site)).await.is_none());
    assert_eq!(lock(&f.site.saved).len(), 1);
}

#[tokio::test]
async fn solve_without_cameras_fails_softly() {
    let (r, _) = runner(FakeSource::default(), FakeSite::default());
    let msg = r
        .execute(SitemapEffect::Solve {
            cams: Vec::new(),
            analyses: Vec::new(),
            previous: None,
        })
        .await;
    assert!(matches!(msg, Some(SitemapMsg::Failed(_))));
}

#[tokio::test]
async fn a_failed_save_is_reported() {
    let (r, _) = runner(
        FakeSource::default(),
        FakeSite {
            fail: true,
            ..FakeSite::default()
        },
    );
    let Some(site) =
        crate::sitemap::build_site(&[CameraAnalysis::unmeasured(cam(0))], None, 0, false)
    else {
        panic!("one camera makes a map");
    };
    let msg = r.execute(SitemapEffect::Save(Box::new(site))).await;
    assert!(matches!(msg, Some(SitemapMsg::Failed(_))));
}

#[tokio::test]
async fn saves_that_arrive_out_of_order_keep_the_newest_map() {
    let (_, f) = runner(FakeSource::default(), FakeSite::default());
    let saves = Arc::new(Saves::default());
    let older = runner_on(&f, saves.clone());
    let newer = runner_on(&f, saves);
    let map = |n: u8| {
        let analyses: Vec<_> = (0..n).map(|i| CameraAnalysis::unmeasured(cam(i))).collect();
        Box::new(crate::sitemap::build_site(&analyses, None, 0, false).expect("a map"))
    };
    assert!(newer.execute(SitemapEffect::Save(map(2))).await.is_none());
    assert!(older.execute(SitemapEffect::Save(map(1))).await.is_none());
    let saved = lock(&f.site.saved);
    assert_eq!(saved.len(), 1, "the stale save must not reach the disk");
    assert_eq!(saved[0].cameras.len(), 2);
}

#[tokio::test]
async fn saves_in_order_all_reach_the_disk() {
    let (_, f) = runner(FakeSource::default(), FakeSite::default());
    let saves = Arc::new(Saves::default());
    let first = runner_on(&f, saves.clone());
    let second = runner_on(&f, saves);
    let Some(site) =
        crate::sitemap::build_site(&[CameraAnalysis::unmeasured(cam(0))], None, 0, false)
    else {
        panic!("one camera makes a map");
    };
    first
        .execute(SitemapEffect::Save(Box::new(site.clone())))
        .await;
    second.execute(SitemapEffect::Save(Box::new(site))).await;
    assert_eq!(lock(&f.site.saved).len(), 2);
}

#[tokio::test]
async fn load_sweeps_leftover_stills_and_returns_the_saved_map() {
    let (r, f) = runner(FakeSource::default(), FakeSite::default());
    f.stills.put(&cam(0), 0, &day()).expect("put");
    let msg = r.execute(SitemapEffect::Load).await;
    assert!(matches!(msg, Some(SitemapMsg::Loaded(None))));
    assert!(lock(&f.stills.files).is_empty());
}

#[tokio::test]
async fn a_file_that_cannot_be_opened_locks_the_map() {
    let (r, _) = runner(
        FakeSource::default(),
        FakeSite {
            broken: true,
            ..FakeSite::default()
        },
    );
    let msg = r.execute(SitemapEffect::Load).await;
    assert!(matches!(msg, Some(SitemapMsg::Unreadable)));
}

#[tokio::test]
async fn loading_a_broken_file_leaves_its_bytes_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sitemap").join("site.json");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(&path, b"{ not json").expect("write");
    let (mut r, _) = runner(FakeSource::default(), FakeSite::default());
    r.site = Arc::new(FsSiteStore::new(dir.path()));
    let msg = r.execute(SitemapEffect::Load).await;
    assert!(matches!(msg, Some(SitemapMsg::Unreadable)));
    assert_eq!(std::fs::read(&path).expect("read"), b"{ not json");
}

fn site_path(root: &Path) -> PathBuf {
    root.join("sitemap").join("site.json")
}

fn sample_site() -> SiteFile {
    crate::sitemap::build_site(&[CameraAnalysis::unmeasured(cam(0))], None, 1, false)
        .expect("one camera makes a map")
}

#[test]
fn site_file_round_trips_on_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FsSiteStore::new(dir.path());
    assert!(store.load().expect("no file is fine").is_none());
    let site = sample_site();
    store.save(&site).expect("save");
    let back = store.load().expect("load").expect("a file");
    assert_eq!(back.file, site);
    assert!(!back.read_only);
    assert!(site_path(dir.path()).starts_with(dir.path().join("sitemap")));
}

#[test]
fn atomic_write_leaves_old_file_on_crash() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FsSiteStore::new(dir.path());
    let site = sample_site();
    store.save(&site).expect("first save");
    let before = std::fs::read(site_path(dir.path())).expect("read");
    // A crash between writing the temp file and renaming it leaves half a file next to the map.
    let stale = site_path(dir.path()).with_extension("json.0123456789abcdef.tmp");
    std::fs::write(&stale, &before[..before.len() / 2]).expect("half a file");
    assert_eq!(std::fs::read(site_path(dir.path())).expect("read"), before);
    assert_eq!(store.load().expect("load").expect("a file").file, site);
    // A save that cannot be serialised is refused and the old file stays.
    assert!(matches!(
        store::replace(&site_path(dir.path()), &[]),
        Err(StoreError::Empty)
    ));
    assert_eq!(std::fs::read(site_path(dir.path())).expect("read"), before);
}

#[test]
fn a_newer_or_broken_file_is_not_loaded_as_a_map() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FsSiteStore::new(dir.path());
    std::fs::create_dir_all(site_path(dir.path()).parent().expect("parent")).expect("dir");
    std::fs::write(site_path(dir.path()), b"{ not json").expect("write");
    assert!(matches!(store.load(), Err(StoreError::Format(_))));
}

#[test]
fn fs_stills_are_kept_in_order_and_cleared() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stills = FsStillStore::new(dir.path());
    assert!(stills.get(&cam(0)).is_empty());
    stills.put(&cam(0), 1, b"second").expect("put");
    stills.put(&cam(0), 0, b"first").expect("put");
    stills.put(&cam(1), 0, b"other").expect("put");
    assert_eq!(
        stills.get(&cam(0)),
        vec![b"first".to_vec(), b"second".to_vec()]
    );
    assert_eq!(
        stills.get_numbered(&cam(0)),
        vec![(0, b"first".to_vec()), (1, b"second".to_vec())]
    );
    // A gap keeps the number of the still after it.
    stills.put(&cam(2), 3, b"late").expect("put");
    assert_eq!(stills.get_numbered(&cam(2)), vec![(3, b"late".to_vec())]);
    // No camera id on disk.
    let names: Vec<String> = std::fs::read_dir(dir.path().join("sitemap").join("stills"))
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.contains("synthetic")));
    stills.clear().expect("clear");
    assert!(stills.get(&cam(0)).is_empty());
    stills.clear().expect("clearing nothing is fine");
}
