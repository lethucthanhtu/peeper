//! The 3D build's effects against fakes: the helper, the probe and the save queue. The data
//! folder is a real temporary one, so the work folder's fate can be seen on disk.

use camdeck_pano::protocol::build3d::{FailReason, RESULT_FILE};

use super::*;
use crate::build3d::runner::fake::{FakeLauncher, OK, PROGRESS, Script, site, site_bytes};
use crate::build3d::{
    Build3dEffect, Build3dError, Build3dMsg, Flights, FsSiteInstall, Machine, MachineProbe,
    ProbeError, Profile, Readiness, Refusal, SiteInstall, assess, work_dir,
};
use crate::composition::sitemap::build3d::{Build3dEnv, Send3d};

const FAILED: &str = r#"{"v":1,"event":"result","status":"failed","reason":"io"}"#;

struct FixedProbe(Machine);

impl MachineProbe for FixedProbe {
    fn machine(&self, _: &Path) -> Result<Machine, ProbeError> {
        Ok(self.0)
    }
}

fn strong() -> Machine {
    Machine {
        logical_cpus: 16,
        total_ram_bytes: 16_000_000_000,
        free_disk_bytes: 50_000_000_000,
        on_battery: false,
    }
}

fn profile() -> Profile {
    match assess(&strong()) {
        Readiness::Ready(p) => p,
        other => panic!("a strong PC is ready, got {other:?}"),
    }
}

/// A data folder with a 2D site file, and a work folder holding a checkpoint and a result.
struct Folder {
    dir: tempfile::TempDir,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        FsSiteInstall::new(dir.path())
            .install(&site_bytes(1.0))
            .expect("seed the 2D map");
        let work = work_dir(dir.path());
        std::fs::create_dir_all(&work).expect("work folder");
        std::fs::write(work.join(RESULT_FILE), site_bytes(2.0)).expect("result");
        std::fs::write(work.join("stage1.bin"), b"checkpoint").expect("checkpoint");
        Self { dir }
    }

    fn work_exists(&self) -> bool {
        work_dir(self.dir.path()).exists()
    }

    fn env(&self, launcher: &Arc<FakeLauncher>, flights: &Arc<Flights>) -> Build3dEnv {
        Build3dEnv {
            root: self.dir.path().to_path_buf(),
            probe: Arc::new(FixedProbe(strong())),
            launcher: Some(launcher.clone()),
            flights: Arc::clone(flights),
            limit: Duration::from_secs(30),
        }
    }
}

type Log = Arc<Mutex<Vec<Build3dMsg>>>;

fn collector() -> (Log, Send3d) {
    let log = Log::default();
    let sink = Arc::clone(&log);
    (log, Arc::new(move |m| lock(&sink).push(m)))
}

fn start() -> Build3dEffect {
    Build3dEffect::Start(profile())
}

fn installs(site: camdeck_sitemap::model::SiteFile) -> Build3dEffect {
    Build3dEffect::Install {
        site: Box::new(site),
        peak_memory_bytes: None,
    }
}

/// The last message of the log.
fn last(log: &Log) -> Build3dMsg {
    lock(log).last().cloned().expect("a message")
}

fn ended_with(msg: &Build3dMsg) -> Option<&Build3dError> {
    match msg {
        Build3dMsg::Ended(outcome) => outcome.result.as_ref().err(),
        _ => None,
    }
}

/// Runs Start, and when it ends in a map, Install; the log holds every message.
async fn build(env: &Build3dEnv, fakes: &Fakes, saves: &Arc<Saves>) -> Log {
    let (log, send) = collector();
    let run = |effect| env.begin(runner_on(fakes, saves.clone()), effect, send.clone());
    run(start()).await;
    if let Build3dMsg::Built { site, .. } = last(&log) {
        run(installs(*site)).await;
    }
    log
}

fn fakes(site: FakeSite) -> Fakes {
    runner(FakeSource::default(), site).1
}

#[tokio::test]
async fn a_good_build_is_installed_through_the_save_queue_and_its_work_folder_deleted() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[PROGRESS, OK]));
    let f = fakes(FakeSite::default());
    let log = build(&folder.env(&launcher, &Arc::default()), &f, &Arc::default()).await;
    assert!(matches!(last(&log), Build3dMsg::Installed { .. }));
    assert!(
        lock(&log)
            .iter()
            .any(|m| matches!(m, Build3dMsg::Progress(_)))
    );
    // The map went through `SiteStore::save`, once, and it is the 3D one.
    let saved = lock(&f.site.saved);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0], site(2.0));
    assert!(!folder.work_exists(), "a finished install leaves no work");
}

#[tokio::test]
async fn an_install_that_cannot_be_saved_keeps_the_work_folder() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let f = fakes(FakeSite {
        fail: true,
        ..FakeSite::default()
    });
    let log = build(&folder.env(&launcher, &Arc::default()), &f, &Arc::default()).await;
    assert_eq!(ended_with(&last(&log)), Some(&Build3dError::Install));
    assert!(folder.work_exists(), "the next run resumes from it");
}

#[tokio::test]
async fn a_failed_build_keeps_the_work_folder() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[FAILED]));
    let log = build(
        &folder.env(&launcher, &Arc::default()),
        &fakes(FakeSite::default()),
        &Arc::default(),
    )
    .await;
    assert_eq!(
        ended_with(&last(&log)),
        Some(&Build3dError::Failed(Some(FailReason::Io)))
    );
    assert!(folder.work_exists());
}

#[tokio::test]
async fn a_build_that_runs_out_of_time_is_killed_and_keeps_the_work_folder() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::new(Script::Hang(vec![PROGRESS.into()])));
    let mut env = folder.env(&launcher, &Arc::default());
    env.limit = Duration::from_millis(100);
    let log = build(&env, &fakes(FakeSite::default()), &Arc::default()).await;
    assert_eq!(ended_with(&last(&log)), Some(&Build3dError::Timeout));
    assert!(launcher.killed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(folder.work_exists());
}

#[tokio::test]
async fn a_cancel_kills_the_helper_and_keeps_the_work_folder() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::new(Script::Hang(vec![PROGRESS.into()])));
    let flights = Arc::<Flights>::default();
    let env = folder.env(&launcher, &flights);
    let f = fakes(FakeSite::default());
    let (log, send) = collector();
    let running = env.begin(runner_on(&f, Arc::default()), start(), send.clone());
    // The Cancel arrives before the run is polled: the claim made at Start keeps it.
    env.begin(runner_on(&f, Arc::default()), Build3dEffect::Cancel, send)
        .await;
    running.await;
    assert_eq!(ended_with(&last(&log)), Some(&Build3dError::Cancelled));
    assert!(launcher.killed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(folder.work_exists());
    assert!(flights.idle(folder.dir.path()), "the folder is free again");
}

#[tokio::test]
async fn a_second_start_while_one_runs_is_refused_and_launches_nothing() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::new(Script::Hang(vec![])));
    let flights = Arc::<Flights>::default();
    let env = folder.env(&launcher, &flights);
    let f = fakes(FakeSite::default());
    let (first_log, first_send) = collector();
    let (second_log, second_send) = collector();
    let first = env.begin(runner_on(&f, Arc::default()), start(), first_send.clone());
    env.begin(runner_on(&f, Arc::default()), start(), second_send)
        .await;
    assert_eq!(ended_with(&last(&second_log)), Some(&Build3dError::Busy));
    assert!(launcher.calls().is_empty(), "the refused start did not run");
    // The first one is untouched: it still stops on a cancel and reports it.
    env.begin(
        runner_on(&f, Arc::default()),
        Build3dEffect::Cancel,
        first_send,
    )
    .await;
    first.await;
    assert_eq!(
        ended_with(&last(&first_log)),
        Some(&Build3dError::Cancelled)
    );
    assert_eq!(launcher.calls().len(), 1);
}

#[tokio::test]
async fn a_start_after_the_first_ended_is_allowed() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[FAILED]));
    let env = folder.env(&launcher, &Arc::default());
    let f = fakes(FakeSite::default());
    for _ in 0..2 {
        build(&env, &f, &Arc::default()).await;
    }
    assert_eq!(launcher.calls().len(), 2);
}

#[tokio::test]
async fn a_2d_save_that_was_asked_before_the_install_cannot_land_over_it() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let f = fakes(FakeSite::default());
    let saves = Arc::new(Saves::default());
    // The reducer asked for a 2D save first (ticket 1), then the build's install (ticket 3).
    let old_2d = runner_on(&f, saves.clone());
    let log = build(&folder.env(&launcher, &Arc::default()), &f, &saves).await;
    assert!(matches!(last(&log), Build3dMsg::Installed { .. }));
    // The old save runs late; it is dropped and the 3D map stays the last one written.
    assert!(
        old_2d
            .execute(SitemapEffect::Save(Box::new(site(1.0))))
            .await
            .is_none()
    );
    let saved = lock(&f.site.saved);
    assert_eq!(saved.len(), 1, "the late 2D save must not be written");
    assert_eq!(saved[0], site(2.0));
}

#[tokio::test]
async fn a_2d_edit_after_the_install_lands_on_top_of_it() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let f = fakes(FakeSite::default());
    let saves = Arc::new(Saves::default());
    build(&folder.env(&launcher, &Arc::default()), &f, &saves).await;
    let edit = runner_on(&f, saves);
    let _ = edit.execute(SitemapEffect::Save(Box::new(site(3.0)))).await;
    let saved = lock(&f.site.saved);
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1], site(3.0));
}

#[tokio::test]
async fn an_install_that_a_newer_save_superseded_counts_as_installed() {
    let folder = Folder::new();
    let f = fakes(FakeSite::default());
    let saves = Arc::new(Saves::default());
    let install = runner_on(&f, saves.clone());
    // An edit made after the install was asked reaches the disk first; it holds the 3D map.
    let edit = runner_on(&f, saves);
    let _ = edit.execute(SitemapEffect::Save(Box::new(site(2.0)))).await;
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let env = folder.env(&launcher, &Arc::default());
    let (log, send) = collector();
    env.begin(install, installs(site(2.0)), send).await;
    assert!(matches!(last(&log), Build3dMsg::Installed { .. }));
    assert_eq!(
        lock(&f.site.saved).len(),
        1,
        "only the newer save was written"
    );
}

#[tokio::test]
async fn the_work_folder_survives_an_install_while_a_helper_is_running() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let flights = Arc::<Flights>::default();
    let env = folder.env(&launcher, &flights);
    let _busy = flights.enter(folder.dir.path()).expect("claim the folder");
    let (log, send) = collector();
    env.begin(
        runner_on(&fakes(FakeSite::default()), Arc::default()),
        installs(site(2.0)),
        send,
    )
    .await;
    assert!(matches!(last(&log), Build3dMsg::Installed { .. }));
    assert!(folder.work_exists(), "a running helper owns the folder");
}

#[tokio::test]
async fn a_missing_helper_ends_the_build_without_a_launch() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let mut env = folder.env(&launcher, &Arc::default());
    env.launcher = None;
    let log = build(&env, &fakes(FakeSite::default()), &Arc::default()).await;
    assert_eq!(ended_with(&last(&log)), Some(&Build3dError::Missing));
    assert!(folder.work_exists());
}

#[tokio::test]
async fn the_check_answers_with_the_gate_verdict() {
    let folder = Folder::new();
    let launcher = Arc::new(FakeLauncher::lines(&[OK]));
    let f = fakes(FakeSite::default());
    let mut env = folder.env(&launcher, &Arc::default());
    let (log, send) = collector();
    env.begin(
        runner_on(&f, Arc::default()),
        Build3dEffect::Check,
        send.clone(),
    )
    .await;
    assert!(matches!(
        last(&log),
        Build3dMsg::Checked(Ok(Readiness::Ready(_)))
    ));
    env.probe = Arc::new(FixedProbe(Machine {
        logical_cpus: 2,
        ..strong()
    }));
    env.begin(runner_on(&f, Arc::default()), Build3dEffect::Check, send)
        .await;
    assert!(matches!(
        last(&log),
        Build3dMsg::Checked(Ok(Readiness::Refused(Refusal::TooFewCpus { have: 2, .. })))
    ));
}

#[test]
fn a_built_map_survives_the_trip_through_bytes() {
    let built = site(2.0);
    let opened = camdeck_sitemap::model::SiteFile::from_bytes(&built.to_bytes().expect("bytes"))
        .expect("read back");
    assert!(!opened.read_only);
    assert_eq!(opened.file, built);
}
