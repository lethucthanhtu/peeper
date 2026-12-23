//! A check that is dropped or panics, with the next check waiting for its turn.

use super::*;

/// A turn that says whether the live picture was still there when it was let go.
struct Turn {
    file: PathBuf,
    ended: Option<oneshot::Sender<bool>>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.ended.take().expect("once").send(self.file.exists());
    }
}

fn turn(dir: &Path) -> (Turn, oneshot::Receiver<bool>) {
    let (ended, on_end) = oneshot::channel();
    let turn = Turn {
        file: dir.join(LIVE_FRAME),
        ended: Some(ended),
    };
    (turn, on_end)
}

#[tokio::test]
async fn a_dropped_check_keeps_its_turn_until_its_late_clean_up_is_done() {
    let tmp = good_scan();
    // Stands in for what the late clean-up deletes.
    std::fs::write(tmp.path().join(LIVE_FRAME), b"a picture").expect("write");
    let (started, on_start) = oneshot::channel();
    let (go_tx, go) = std::sync::mpsc::channel();
    let gate = Gate {
        started: Some(started),
        go,
    };
    let det: SharedDetector = Arc::new(Mutex::new(Some(Box::new(gate) as Box<dyn MaskDetector>)));
    let (turn, mut on_end) = turn(tmp.path());
    let check = locate_with(tmp.path(), &det, Some(live(64, 48)), turn, |_| async {
        never()
    });
    tokio::select! {
        _ = check => panic!("the search is held"),
        _ = on_start => {}
    }
    // The check is dropped by now, its search is not over.
    assert!(on_end.try_recv().is_err(), "the turn was let go too early");
    go_tx.send(()).expect("go");
    assert_eq!(on_end.await, Ok(false), "deleted before the turn is let go");
}

#[tokio::test]
async fn a_check_keeps_its_turn_until_the_helper_has_answered() {
    let tmp = good_scan();
    let det = detector(Ok(Vec::new()));
    let (turn, on_end) = turn(tmp.path());
    let mut on_end = on_end;
    let held = &mut on_end;
    let dir = tmp.path();
    let out = locate_with(dir, &det, Some(live(64, 48)), turn, |name| async move {
        assert!(dir.join(name).exists());
        assert!(held.try_recv().is_err(), "the turn was let go too early");
        at(40)
    })
    .await;
    assert!(matches!(out, Outcome::Located(_)), "{out:?}");
    assert_eq!(on_end.await, Ok(false));
}

/// A detector that breaks.
struct Broken;

impl MaskDetector for Broken {
    fn detect_now(
        &mut self,
        _frame: &crate::detect::Bgra<'_>,
        _deadline: Instant,
    ) -> Result<Vec<Detection>, PrivacyError> {
        panic!("on purpose")
    }
}

#[tokio::test]
async fn a_panic_in_the_search_says_nothing_about_the_scan() {
    let tmp = good_scan();
    let det: SharedDetector = Arc::new(Mutex::new(Some(Box::new(Broken) as Box<dyn MaskDetector>)));
    let (turn, on_end) = turn(tmp.path());
    let out = locate_with(tmp.path(), &det, Some(live(64, 48)), turn, |_| async {
        never()
    })
    .await;
    assert_eq!(out, Outcome::NotLocated(Reason::Crashed));
    assert_eq!(on_end.await, Ok(false));
    assert_eq!(names(tmp.path()), clean());
}
