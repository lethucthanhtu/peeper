//! The live check against a scan folder on disk and a fake helper.

use std::time::Duration;

use tokio::sync::oneshot;

use super::*;
use crate::detect::privacy::PrivacyError;
use crate::detect::{Class, Detection, NormRect};

#[path = "check_fixture.rs"]
mod fixture;
use fixture::*;

#[path = "check_guard_tests.rs"]
mod guards;

#[path = "check_turn_tests.rs"]
mod turns;

#[tokio::test]
async fn a_placed_picture_is_located_and_the_file_is_gone_afterwards() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (out, calls, size) = run(tmp.path(), &det, live(64, 48), at(40)).await;
    assert_eq!(out, Outcome::Located(at(40).expect("located")));
    assert_eq!((calls, size), (1, Some(STORED)));
    assert_eq!(names(tmp.path()), clean());
}

#[tokio::test]
async fn a_file_left_by_a_crash_is_replaced_and_then_deleted() {
    let tmp = good_scan();
    std::fs::write(tmp.path().join(LIVE_FRAME), b"half a picture").expect("write");
    let det = detector(Ok(Vec::new()));
    let (out, _, size) = run(tmp.path(), &det, live(64, 48), at(40)).await;
    assert!(matches!(out, Outcome::Located(_)), "{out:?}");
    assert_eq!(size, Some(STORED));
    assert_eq!(names(tmp.path()), clean());
}

#[tokio::test]
async fn a_file_left_by_a_crash_is_deleted_also_when_the_check_stops_early() {
    let good = || detector(Ok(Vec::new()));
    let cases = [
        (
            good_scan(),
            good(),
            Some(live(64, 64)),
            Reason::SizeMismatch,
        ),
        (good_scan(), good(), None, Reason::NoFrame),
        (scan(None), good(), Some(live(64, 48)), Reason::NoStitch),
        (
            good_scan(),
            detector(Err(PrivacyError::Deadline)),
            Some(live(64, 48)),
            Reason::Masking,
        ),
    ];
    for (tmp, det, frame, reason) in cases {
        std::fs::write(tmp.path().join(LIVE_FRAME), b"half a picture").expect("write");
        let (out, _, _) = run(tmp.path(), &det, frame, at(40)).await;
        assert_eq!(out, Outcome::NotLocated(reason));
        assert_eq!(names(tmp.path()), clean(), "{reason:?}");
    }
}

#[tokio::test]
async fn the_helpers_answers_map_to_reasons_and_leave_no_file() {
    type Answer = fn() -> Result<Located, StitchError>;
    let cases: [(Answer, Reason); 6] = [
        (|| at(MIN_INLIERS - 1), Reason::NoMatch),
        (
            || Err(StitchError::Failed(FailReason::NoMatch)),
            Reason::NoMatch,
        ),
        (|| Err(StitchError::Timeout), Reason::TimeLimit),
        (
            || Err(StitchError::Failed(FailReason::Timeout)),
            Reason::TimeLimit,
        ),
        (|| Err(StitchError::Ended), Reason::Helper),
        (|| Err(StitchError::Missing), Reason::Helper),
    ];
    for (n, (answer, reason)) in cases.into_iter().enumerate() {
        let tmp = good_scan();
        let det = detector(Ok(Vec::new()));
        let (out, calls, _) = run(tmp.path(), &det, live(64, 48), answer()).await;
        assert_eq!(out, Outcome::NotLocated(reason), "case {n}");
        assert_eq!(calls, 1);
        assert_eq!(names(tmp.path()), clean(), "case {n}");
    }
}

#[tokio::test]
async fn exactly_the_least_number_of_matches_is_enough() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (out, _, _) = run(tmp.path(), &det, live(64, 48), at(MIN_INLIERS)).await;
    assert!(matches!(out, Outcome::Located(_)), "{out:?}");
}

#[test]
fn only_a_later_picture_can_fix_the_reasons_that_may_pass() {
    use Reason::*;
    for r in [NoMatch, NoFrame, TimeLimit, Crashed] {
        assert!(!r.is_permanent(), "{r:?}");
    }
    for r in [NoStitch, FolderMissing, SizeMismatch, Masking, Helper] {
        assert!(r.is_permanent(), "{r:?}");
    }
}

#[tokio::test]
async fn a_scan_without_a_usable_stitch_makes_no_helper_call() {
    let bad = [
        scan(None),
        scan(Some(stitched(StitchStatus::Failed, 800.0))),
        scan(Some(stitched(StitchStatus::Ok, 0.0))),
        scan(Some(stitched(StitchStatus::Ok, f64::NAN))),
    ];
    for tmp in bad {
        let det = detector(Ok(Vec::new()));
        let (out, calls, _) = run(tmp.path(), &det, live(64, 48), at(40)).await;
        assert_eq!(out, Outcome::NotLocated(Reason::NoStitch));
        assert_eq!(calls, 0);
        assert_eq!(names(tmp.path()), clean());
    }
}

#[tokio::test]
async fn a_missing_folder_makes_no_helper_call() {
    let tmp = tempfile::tempdir().expect("tmp");
    let gone = tmp.path().join("gone");
    let det = detector(Ok(Vec::new()));
    let (out, calls, _) = run(&gone, &det, live(64, 48), at(40)).await;
    assert_eq!(out, Outcome::NotLocated(Reason::FolderMissing));
    assert_eq!(calls, 0);
    assert!(!gone.exists());
}

#[tokio::test]
async fn the_same_shape_at_another_size_is_resized_to_the_stored_size() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (out, calls, size) = run(tmp.path(), &det, live(128, 96), at(40)).await;
    assert!(matches!(out, Outcome::Located(_)), "{out:?}");
    assert_eq!((calls, size), (1, Some(STORED)));
}

#[tokio::test]
async fn another_shape_makes_no_helper_call_and_writes_nothing() {
    for (w, h) in [(64, 64), (65, 48), (0, 48)] {
        let tmp = good_scan();
        let det = detector(Ok(Vec::new()));
        let (out, calls, _) = run(tmp.path(), &det, live(w, h), at(40)).await;
        assert_eq!(out, Outcome::NotLocated(Reason::SizeMismatch), "{w}x{h}");
        assert_eq!(calls, 0);
        assert_eq!(names(tmp.path()), clean());
    }
}

#[tokio::test]
async fn no_picture_makes_no_helper_call() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (out, calls, _) = run(tmp.path(), &det, None, at(40)).await;
    assert_eq!(out, Outcome::NotLocated(Reason::NoFrame));
    assert_eq!((calls, names(tmp.path())), (0, clean()));
}

#[tokio::test]
async fn a_failed_or_missing_mask_search_writes_nothing_and_makes_no_helper_call() {
    let broken = detector(Err(PrivacyError::Deadline));
    let none: SharedDetector = Arc::new(Mutex::new(None));
    for det in [broken, none] {
        let tmp = good_scan();
        let (out, calls, _) = run(tmp.path(), &det, live(64, 48), at(40)).await;
        assert_eq!(out, Outcome::NotLocated(Reason::Masking));
        assert_eq!(calls, 0);
        assert_eq!(names(tmp.path()), clean());
    }
}

#[tokio::test]
async fn masked_pixels_are_filled_in_the_written_file() {
    let tmp = good_scan();
    let person = Detection {
        rect: NormRect::new(0.25, 0.25, 0.75, 0.75),
        class: Class::Person,
        score: 0.3,
    };
    let det = detector(Ok(vec![person]));
    let seen = Mutex::new(None);
    let dir = tmp.path();
    let out = locate_with(dir, &det, Some(live(64, 48)), (), |name| {
        let seen = &seen;
        async move {
            *lock(seen) = image::open(dir.join(name)).ok().map(|i| i.to_rgb8());
            at(40)
        }
    })
    .await;
    assert!(matches!(out, Outcome::Located(_)), "{out:?}");
    let written = lock(&seen).take().expect("the helper found the file");
    let centre = written.get_pixel(32, 24).0;
    assert!(centre.iter().all(|c| c.abs_diff(0x80) <= 6), "{centre:?}");
    assert!(written.get_pixel(2, 2).0[0] > 180);
}

#[tokio::test]
async fn a_dropped_future_deletes_the_file() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (asked, on_ask) = oneshot::channel();
    let dir = tmp.path();
    let hung = locate_with(dir, &det, Some(live(64, 48)), (), |name| async move {
        let _ = asked.send(dir.join(name).exists());
        std::future::pending::<Result<Located, StitchError>>().await
    });
    tokio::select! {
        _ = hung => panic!("the helper never answers"),
        written = on_ask => assert_eq!(written, Ok(true)),
    }
    assert_eq!(names(tmp.path()), clean());
}

fn never() -> Result<Located, StitchError> {
    panic!("dropped before the helper is asked")
}

/// A detector that waits for a go-ahead, so a test can drop the check mid-search.
struct Gate {
    started: Option<oneshot::Sender<()>>,
    go: std::sync::mpsc::Receiver<()>,
}

impl MaskDetector for Gate {
    fn detect_now(
        &mut self,
        _frame: &crate::detect::Bgra<'_>,
        _deadline: Instant,
    ) -> Result<Vec<Detection>, PrivacyError> {
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        let _ = self.go.recv();
        Ok(Vec::new())
    }
}

#[tokio::test]
async fn a_future_dropped_during_the_search_still_leaves_no_file() {
    let tmp = good_scan();
    let (started, on_start) = oneshot::channel();
    let (go_tx, go) = std::sync::mpsc::channel();
    let gate = Gate {
        started: Some(started),
        go,
    };
    let det: SharedDetector = Arc::new(Mutex::new(Some(Box::new(gate) as Box<dyn MaskDetector>)));
    let check = locate_with(tmp.path(), &det, Some(live(64, 48)), (), |_| async {
        never()
    });
    tokio::select! {
        _ = check => panic!("the search is held"),
        _ = on_start => {}
    }
    go_tx.send(()).expect("go");
    // The blocking task holds one handle to the detector until it has written and returned.
    for _ in 0..200 {
        if Arc::strong_count(&det) == 1 && !tmp.path().join(LIVE_FRAME).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(Arc::strong_count(&det), 1);
    assert_eq!(names(tmp.path()), clean());
}
