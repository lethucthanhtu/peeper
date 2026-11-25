//! Clip export driver: waits for the playback tile to play the chosen range, records it
//! into a `.part` file through the media recorder (remux only), reports progress, and
//! reports the outcome once.
//!
//! The media seams are traits so the state machine is tested with fake media.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_media::recorder::{RecordError, RecordState, Recorder};
use camdeck_media::runner::TileHandle;
use camdeck_media::session::StateKind;

use crate::clip::{ClipFailure, ClipMsg};
use crate::state::Msg;

/// How long the playback may take to start before the export gives up.
pub(super) const START_TIMEOUT: Duration = Duration::from_secs(30);
/// Slack past the clip length before a slow stream is cut and the file finished.
pub(super) const OVERRUN: Duration = Duration::from_secs(60);

/// The playback tile as the export sees it.
pub(super) trait ClipMedia: Send + Sync {
    fn live(&self) -> bool;
    /// Starts recording `limit` of media time into `dir/name` (through a `.part` file).
    fn start(
        &self,
        dir: &Path,
        name: &str,
        limit: Duration,
    ) -> Result<Arc<dyn ClipRec>, RecordError>;
}

/// A running clip recording.
pub(super) trait ClipRec: Send + Sync {
    fn written(&self) -> Duration;
    fn state(&self) -> RecordState;
    /// Finishes the file under its final name.
    fn stop(&self);
    /// Stops and deletes the partial file.
    fn cancel(&self);
}

impl ClipMedia for TileHandle {
    fn live(&self) -> bool {
        self.state().borrow().state == StateKind::Live
    }

    fn start(
        &self,
        dir: &Path,
        name: &str,
        limit: Duration,
    ) -> Result<Arc<dyn ClipRec>, RecordError> {
        let r: Arc<dyn ClipRec> = self.start_clip(dir, name, limit)?;
        Ok(r)
    }
}

impl ClipRec for Recorder {
    fn written(&self) -> Duration {
        Recorder::written(self)
    }
    fn state(&self) -> RecordState {
        Recorder::state(self)
    }
    fn stop(&self) {
        Recorder::stop(self);
    }
    fn cancel(&self) {
        Recorder::cancel(self);
    }
}

enum Phase {
    Waiting {
        since: Instant,
    },
    Running {
        rec: Arc<dyn ClipRec>,
        last_secs: u64,
        deadline: Instant,
    },
    Finished,
}

/// One clip export in progress.
pub struct ClipRun {
    pub(super) seq: u64,
    media: Arc<dyn ClipMedia>,
    dir: PathBuf,
    name: String,
    limit: Duration,
    phase: Phase,
}

fn failure(e: &RecordError) -> ClipFailure {
    match e {
        RecordError::DiskFull => ClipFailure::DiskFull,
        RecordError::Io => ClipFailure::Io,
    }
}

impl ClipRun {
    pub(super) fn new(
        seq: u64,
        media: Arc<dyn ClipMedia>,
        dir: PathBuf,
        name: String,
        limit: Duration,
        now: Instant,
    ) -> Self {
        Self {
            seq,
            media,
            dir,
            name,
            limit,
            phase: Phase::Waiting { since: now },
        }
    }

    /// Advances the export and returns the messages for the UI. After a
    /// [`ClipMsg::Done`] the run is finished and reports nothing more.
    pub(super) fn poll(&mut self, now: Instant) -> Vec<Msg> {
        let seq = self.seq;
        let done = |r| vec![Msg::Clip(ClipMsg::Done(seq, r))];
        match &mut self.phase {
            Phase::Finished => Vec::new(),
            Phase::Waiting { since } => {
                if self.media.live() {
                    match self.media.start(&self.dir, &self.name, self.limit) {
                        Ok(rec) => {
                            self.phase = Phase::Running {
                                rec,
                                last_secs: 0,
                                deadline: now + self.limit + OVERRUN,
                            };
                            Vec::new()
                        }
                        Err(e) => {
                            self.phase = Phase::Finished;
                            done(Err(failure(&e)))
                        }
                    }
                } else if now.duration_since(*since) >= START_TIMEOUT {
                    self.phase = Phase::Finished;
                    done(Err(ClipFailure::NoVideo))
                } else {
                    Vec::new()
                }
            }
            Phase::Running {
                rec,
                last_secs,
                deadline,
            } => match rec.state() {
                RecordState::Recording => {
                    if now >= *deadline {
                        // The stream is slower than real time or stalled: keep what was
                        // written.
                        rec.stop();
                    }
                    let written = rec.written().min(self.limit);
                    if written.as_secs() != *last_secs {
                        *last_secs = written.as_secs();
                        vec![Msg::Clip(ClipMsg::Progress(seq, written))]
                    } else {
                        Vec::new()
                    }
                }
                RecordState::Done(path) => {
                    self.phase = Phase::Finished;
                    done(path.ok_or(ClipFailure::NoVideo))
                }
                RecordState::Failed(e) => {
                    self.phase = Phase::Finished;
                    done(Err(failure(&e)))
                }
            },
        }
    }

    /// Stops the export and deletes its partial file.
    pub(super) fn cancel(&mut self) {
        if let Phase::Running { rec, .. } = &self.phase {
            rec.cancel();
        }
        self.phase = Phase::Finished;
    }

    pub(super) fn finished(&self) -> bool {
        matches!(self.phase, Phase::Finished)
    }
}

/// `<camera>_<local time of from_unix>.mp4`.
pub(super) fn clip_file_name(camera: &str, from_unix: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(from_unix)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let t = time::UtcOffset::current_local_offset().map_or(t, |o| t.to_offset(o));
    camdeck_media::recorder::recording_file_name(
        camera,
        (
            u16::try_from(t.year()).unwrap_or(0),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second(),
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// A recorder that writes a `.part` file and finishes it like the real one.
    struct FakeRec {
        part: PathBuf,
        fin: PathBuf,
        written: Mutex<Duration>,
        state: Mutex<RecordState>,
    }

    impl FakeRec {
        fn advance(&self, d: Duration, limit: Duration) {
            let mut w = self.written.lock().unwrap();
            *w += d;
            if *w >= limit {
                drop(w);
                self.stop();
            }
        }
    }

    impl ClipRec for FakeRec {
        fn written(&self) -> Duration {
            *self.written.lock().unwrap()
        }
        fn state(&self) -> RecordState {
            self.state.lock().unwrap().clone()
        }
        fn stop(&self) {
            let mut s = self.state.lock().unwrap();
            if *s == RecordState::Recording {
                std::fs::rename(&self.part, &self.fin).unwrap();
                *s = RecordState::Done(Some(self.fin.clone()));
            }
        }
        fn cancel(&self) {
            let mut s = self.state.lock().unwrap();
            if *s == RecordState::Recording {
                let _ = std::fs::remove_file(&self.part);
                *s = RecordState::Done(None);
            }
        }
    }

    #[derive(Default)]
    struct FakeMedia {
        live: AtomicBool,
        fail: Option<RecordError>,
        rec: Mutex<Option<Arc<FakeRec>>>,
        limit: Mutex<Option<Duration>>,
    }

    impl ClipMedia for FakeMedia {
        fn live(&self) -> bool {
            self.live.load(Ordering::SeqCst)
        }
        fn start(
            &self,
            dir: &Path,
            name: &str,
            limit: Duration,
        ) -> Result<Arc<dyn ClipRec>, RecordError> {
            if let Some(e) = &self.fail {
                return Err(e.clone());
            }
            let fin = dir.join(name);
            let part = dir.join(format!("{name}.part"));
            std::fs::write(&part, b"x").map_err(|_| RecordError::Io)?;
            let r = Arc::new(FakeRec {
                part,
                fin,
                written: Mutex::new(Duration::ZERO),
                state: Mutex::new(RecordState::Recording),
            });
            *self.rec.lock().unwrap() = Some(r.clone());
            *self.limit.lock().unwrap() = Some(limit);
            Ok(r)
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn run(media: &Arc<FakeMedia>, dir: &Path, limit: Duration, t0: Instant) -> ClipRun {
        ClipRun::new(
            7,
            media.clone(),
            dir.to_path_buf(),
            "cam_2026-11-25_10-00-00.mp4".into(),
            limit,
            t0,
        )
    }

    #[test]
    fn waits_for_live_then_reports_progress_and_the_final_file() {
        let tmp = tempfile::tempdir().unwrap();
        let media = Arc::new(FakeMedia::default());
        let t0 = Instant::now();
        let limit = Duration::from_secs(30);
        let mut r = run(&media, tmp.path(), limit, t0);
        assert!(r.poll(t0).is_empty());
        assert!(
            media.rec.lock().unwrap().is_none(),
            "no recording before live"
        );

        media.live.store(true, Ordering::SeqCst);
        assert!(r.poll(t0).is_empty());
        assert_eq!(*media.limit.lock().unwrap(), Some(limit));
        assert_eq!(files(tmp.path()), ["cam_2026-11-25_10-00-00.mp4.part"]);

        let rec = media.rec.lock().unwrap().clone().unwrap();
        rec.advance(Duration::from_millis(2500), limit);
        let msgs = r.poll(t0);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::Clip(ClipMsg::Progress(7, d))] if d.as_secs() == 2
        ));
        assert!(r.poll(t0).is_empty(), "progress only when a second passes");

        rec.advance(Duration::from_secs(40), limit);
        let msgs = r.poll(t0);
        let fin = tmp.path().join("cam_2026-11-25_10-00-00.mp4");
        assert!(matches!(
            msgs.as_slice(),
            [Msg::Clip(ClipMsg::Done(7, Ok(p)))] if *p == fin
        ));
        assert_eq!(files(tmp.path()), ["cam_2026-11-25_10-00-00.mp4"]);
        assert!(r.finished());
        assert!(r.poll(t0).is_empty(), "the outcome is reported once");
    }

    #[test]
    fn cancel_deletes_the_partial_file() {
        let tmp = tempfile::tempdir().unwrap();
        let media = Arc::new(FakeMedia::default());
        media.live.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let mut r = run(&media, tmp.path(), Duration::from_secs(30), t0);
        r.poll(t0);
        assert_eq!(files(tmp.path()).len(), 1);
        r.cancel();
        assert!(files(tmp.path()).is_empty());
        assert!(r.finished());
        assert!(r.poll(t0).is_empty());
    }

    #[test]
    fn playback_that_never_starts_reports_no_video() {
        let tmp = tempfile::tempdir().unwrap();
        let media = Arc::new(FakeMedia::default());
        let t0 = Instant::now();
        let mut r = run(&media, tmp.path(), Duration::from_secs(30), t0);
        assert!(
            r.poll(t0 + START_TIMEOUT - Duration::from_secs(1))
                .is_empty()
        );
        let msgs = r.poll(t0 + START_TIMEOUT);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::Clip(ClipMsg::Done(7, Err(ClipFailure::NoVideo)))]
        ));
        assert!(files(tmp.path()).is_empty());
    }

    #[test]
    fn a_start_failure_maps_to_the_clip_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let media = Arc::new(FakeMedia {
            fail: Some(RecordError::DiskFull),
            ..FakeMedia::default()
        });
        media.live.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let mut r = run(&media, tmp.path(), Duration::from_secs(30), t0);
        assert!(matches!(
            r.poll(t0).as_slice(),
            [Msg::Clip(ClipMsg::Done(7, Err(ClipFailure::DiskFull)))]
        ));
    }

    #[test]
    fn a_stalled_stream_is_cut_after_the_overrun() {
        let tmp = tempfile::tempdir().unwrap();
        let media = Arc::new(FakeMedia::default());
        media.live.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let limit = Duration::from_secs(10);
        let mut r = run(&media, tmp.path(), limit, t0);
        r.poll(t0);
        media
            .rec
            .lock()
            .unwrap()
            .clone()
            .unwrap()
            .advance(Duration::from_secs(3), limit);
        r.poll(t0 + limit + OVERRUN);
        let msgs = r.poll(t0 + limit + OVERRUN);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::Clip(ClipMsg::Done(7, Ok(_)))]
        ));
    }

    #[test]
    fn clip_names_carry_the_camera() {
        let name = clip_file_name("Gate", 1_764_000_000);
        assert!(name.starts_with("Gate_"), "{name}");
        assert!(name.ends_with(".mp4"), "{name}");
    }
}
