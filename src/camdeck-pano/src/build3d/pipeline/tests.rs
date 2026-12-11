use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::protocol::build3d::{CHECKPOINT_DIR, Resolution};

const LONG: Duration = Duration::from_secs(60);

fn job(dir: &Path, threads: u32) -> Job {
    let site = dir.join("site.json");
    std::fs::write(&site, r#"{"cameras":[{"name":"gate"}]}"#).expect("site");
    Job {
        site: site.to_string_lossy().into_owned(),
        work: dir.join("build3d").to_string_lossy().into_owned(),
        threads,
        resolution: Resolution::Full,
    }
}

fn checkpoint_names(job: &Job) -> Vec<String> {
    let dir = Path::new(&job.work).join(CHECKPOINT_DIR);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn result_of(job: &Job) -> Option<Value> {
    let bytes = std::fs::read(Path::new(&job.work).join(RESULT_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Records the most work items that ran at the same time.
struct Crowd {
    now: AtomicUsize,
    peak: Arc<AtomicUsize>,
}

impl Stage for Crowd {
    fn name(&self) -> &'static str {
        "crowd"
    }

    fn run(&self, ctx: &mut StageCtx<'_>, input: Value) -> Result<Value, BuildError> {
        let items: Vec<u32> = (0..64).collect();
        ctx.map(&items, |_, _| {
            let running = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(running, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(2));
            self.now.fetch_sub(1, Ordering::SeqCst);
        });
        Ok(input)
    }
}

/// Sleeps, then checks the time limit like a long stage would.
struct Slow(&'static str, Duration);

impl Stage for Slow {
    fn name(&self) -> &'static str {
        self.0
    }

    fn run(&self, ctx: &mut StageCtx<'_>, input: Value) -> Result<Value, BuildError> {
        std::thread::sleep(self.1);
        ctx.check()?;
        Ok(input)
    }
}

/// Counts its runs and marks its output, so a resumed result is recognisable.
struct Counted(&'static str, Arc<AtomicUsize>);

impl Stage for Counted {
    fn name(&self) -> &'static str {
        self.0
    }

    fn run(&self, ctx: &mut StageCtx<'_>, mut input: Value) -> Result<Value, BuildError> {
        self.1.fetch_add(1, Ordering::SeqCst);
        input[self.0] = json!(true);
        ctx.progress(1.0);
        Ok(input)
    }
}

#[test]
fn thread_count_never_exceeds_budget() {
    let dir = tempfile::tempdir().expect("temp dir");
    for (requested, budget) in [(0, 1), (2, 2), (100, MAX_THREADS)] {
        let peak = Arc::new(AtomicUsize::new(0));
        let crowd = Crowd {
            now: AtomicUsize::new(0),
            peak: Arc::clone(&peak),
        };
        let job = job(dir.path(), requested);
        std::fs::remove_dir_all(&job.work).ok();
        Pipeline::new(vec![Box::new(crowd)])
            .run(&job, &Budget::new(LONG), &mut |_, _| {})
            .expect("build");
        let peak = peak.load(Ordering::SeqCst);
        assert!(peak >= 1);
        assert!(
            peak <= budget,
            "{requested} requested: {peak} > {budget} threads"
        );
    }
    assert_eq!(thread_budget(u32::MAX), MAX_THREADS);
    const { assert!(MAX_THREADS <= 4, "ADR-0073: at most four threads") };
}

#[test]
fn timeout_keeps_only_completed_checkpoints() {
    let dir = tempfile::tempdir().expect("temp dir");
    let job = job(dir.path(), 2);
    let pipeline = Pipeline::new(vec![
        Box::new(Slow("first", Duration::ZERO)),
        Box::new(Slow("second", Duration::from_millis(300))),
    ]);

    let outcome = pipeline.run(
        &job,
        &Budget::new(Duration::from_millis(150)),
        &mut |_, _| {},
    );

    assert!(matches!(outcome, Err(BuildError::Timeout)), "{outcome:?}");
    assert_eq!(checkpoint_names(&job), ["01-first.json"]);
    assert_eq!(result_of(&job), None, "no result after a timeout");
}

#[test]
fn resumed_build_skips_finished_stages() {
    let dir = tempfile::tempdir().expect("temp dir");
    let job = job(dir.path(), 2);
    let runs = Arc::new(AtomicUsize::new(0));
    let first = Pipeline::new(vec![
        Box::new(Counted("a", Arc::clone(&runs))),
        Box::new(Slow("stuck", Duration::from_millis(300))),
    ]);
    let stopped = first.run(
        &job,
        &Budget::new(Duration::from_millis(150)),
        &mut |_, _| {},
    );
    assert!(matches!(stopped, Err(BuildError::Timeout)));

    let second = Pipeline::new(vec![
        Box::new(Counted("a", Arc::clone(&runs))),
        Box::new(Counted("b", Arc::clone(&runs))),
    ]);
    second
        .run(&job, &Budget::new(LONG), &mut |_, _| {})
        .expect("build");

    assert_eq!(
        runs.load(Ordering::SeqCst),
        2,
        "stage a ran once, stage b once"
    );
    let result = result_of(&job).expect("result");
    assert_eq!(result["a"], json!(true));
    assert_eq!(result["b"], json!(true));
    assert_eq!(result["cameras"][0]["name"], json!("gate"));
}

#[test]
fn progress_covers_the_whole_build_in_order() {
    let dir = tempfile::tempdir().expect("temp dir");
    let job = job(dir.path(), 1);
    let runs = Arc::new(AtomicUsize::new(0));
    let pipeline = Pipeline::new(vec![
        Box::new(Counted("a", Arc::clone(&runs))),
        Box::new(Counted("b", Arc::clone(&runs))),
    ]);
    let mut seen = Vec::new();

    pipeline
        .run(&job, &Budget::new(LONG), &mut |stage, f| {
            seen.push((stage.to_owned(), f))
        })
        .expect("build");

    let fractions: Vec<f32> = seen.iter().map(|(_, f)| *f).collect();
    assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.first().map(|(s, _)| s.as_str()), Some("a"));
    assert_eq!(seen.last(), Some(&("b".to_owned(), 1.0)));
}

#[test]
fn first_build_passes_the_site_through() {
    let dir = tempfile::tempdir().expect("temp dir");
    let job = job(dir.path(), 4);

    Pipeline::first_build()
        .run(&job, &Budget::new(LONG), &mut |_, _| {})
        .expect("build");

    assert_eq!(
        result_of(&job),
        Some(json!({"cameras": [{"name": "gate"}]}))
    );
    assert_eq!(checkpoint_names(&job), ["01-site.json"]);
}

#[test]
fn unreadable_site_fails_without_result() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut job = job(dir.path(), 1);
    std::fs::create_dir_all(&job.work).expect("work");
    std::fs::write(Path::new(&job.work).join(RESULT_FILE), "{}").expect("old result");
    std::fs::write(&job.site, "[1, 2]").expect("site");

    let outcome = Pipeline::first_build().run(&job, &Budget::new(LONG), &mut |_, _| {});
    assert!(
        matches!(outcome, Err(BuildError::BadSite(_))),
        "{outcome:?}"
    );
    assert_eq!(result_of(&job), None, "the old result is gone");

    job.site = dir
        .path()
        .join("missing.json")
        .to_string_lossy()
        .into_owned();
    let outcome = Pipeline::first_build().run(&job, &Budget::new(LONG), &mut |_, _| {});
    assert!(
        matches!(outcome, Err(BuildError::BadSite(_))),
        "{outcome:?}"
    );
}
