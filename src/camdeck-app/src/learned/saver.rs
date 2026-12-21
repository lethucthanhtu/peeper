//! The saver: decides when the engine's aggregates are read from and written to the store.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use camdeck_sitemap::model::LearnedFile;
use camdeck_sitemap::{CameraKey, StoryEngine};

use super::store::{FsLearnedStore, LearnedStore};
use crate::state::AppState;

/// The file is written at most this often, apart from a wipe, a camera removal and the exit.
const WRITE_EVERY: Duration = Duration::from_secs(60);

/// What the saver needs to know about the app at one moment.
#[derive(Clone, Debug, Default)]
pub struct SyncInput {
    /// The developer-preview gate. Without it the saver never touches the disk.
    pub preview: bool,
    /// Whether `story_tracking` is on.
    pub tracking: bool,
    /// Changes when the owner asks to forget the learned paths.
    pub forget_epoch: u64,
    /// The canonical key of every configured camera.
    pub cameras: BTreeSet<CameraKey>,
}

impl SyncInput {
    /// The input as `state` stands now. The camera set is only built when it will be used.
    pub fn of(state: &AppState) -> Self {
        let tracking = state.settings.detection.story_tracking;
        let cameras = if state.preview && tracking {
            let keys = state.canonical_cameras().into_iter();
            keys.map(|id| CameraKey(id.as_str().to_owned())).collect()
        } else {
            BTreeSet::new()
        };
        Self {
            preview: state.preview,
            tracking,
            forget_epoch: state.sitemap.forget_learned,
            cameras,
        }
    }
}

/// The file while tracking is on.
struct Live {
    /// What was read at the start, or empty: carries the heights, the unknown fields and the
    /// version, which the engine knows nothing about.
    base: LearnedFile,
    /// What is on disk as far as this saver knows (an empty file when there is none).
    on_disk: LearnedFile,
    /// The file is from a newer app or unreadable: use it, never change it.
    read_only: bool,
    /// A wipe could not delete the file: the next write tries again.
    undeleted: bool,
    /// When the engine was last compared with `on_disk`.
    checked: Instant,
    /// The cameras the engine may hold data for: at first those the file names.
    cameras: BTreeSet<CameraKey>,
}

/// Delete the file; false (and a log line) when the disk refused.
fn delete(store: &dyn LearnedStore) -> bool {
    store
        .delete()
        .inspect_err(|e| tracing::warn!("learned paths not deleted: {e}"))
        .is_ok()
}

impl Live {
    /// Read the file and give its contents to the engine.
    fn open(store: &dyn LearnedStore, engine: &mut StoryEngine, now: Instant) -> Self {
        let (base, read_only) = match store.load() {
            Ok(Some(opened)) => (opened.file, opened.read_only),
            Ok(None) => (LearnedFile::new(), false),
            Err(e) => {
                tracing::warn!("learned paths not used and not overwritten: {e}");
                (LearnedFile::new(), true)
            }
        };
        engine.restore(&base, now);
        let views = base.zones.keys().chain(base.heights.keys());
        Self {
            cameras: views.map(|v| v.camera.clone()).collect(),
            on_disk: base.clone(),
            base,
            read_only,
            undeleted: false,
            checked: now,
        }
    }

    /// Forget everything: the engine's aggregates and the file.
    fn forget_all(&mut self, store: &dyn LearnedStore, engine: &mut StoryEngine, now: Instant) {
        engine.reset_learned();
        self.checked = now;
        self.wipe(store);
    }

    /// Delete the file, even a read-only one, and go on with an empty file of this app.
    fn wipe(&mut self, store: &dyn LearnedStore) {
        self.base = LearnedFile::new();
        self.on_disk = LearnedFile::new();
        self.read_only = false;
        self.undeleted = !delete(store);
    }

    /// Write the engine's aggregates when they differ from what is on disk.
    fn write_if_changed(&mut self, store: &dyn LearnedStore, engine: &StoryEngine, now: Instant) {
        self.checked = now;
        if self.read_only || (self.undeleted && !delete(store)) {
            return;
        }
        self.undeleted = false;
        let mut file = self.base.clone();
        engine.export_into(&mut file);
        if file == self.on_disk {
            return;
        }
        match store.save(&file) {
            Ok(()) => self.on_disk = file,
            Err(e) => tracing::warn!("learned paths not saved: {e}"),
        }
    }
}

/// Copies the engine's learned aggregates to the learned file and back. The default is inert:
/// nothing is read or written until [`Saver::sync`] sees the preview gate and tracking on.
#[derive(Default)]
pub struct Saver {
    live: Option<Live>,
    /// The forget counter at the last sync.
    epoch: Option<u64>,
    /// The file was already deleted for this stretch of tracking being off.
    wiped: bool,
    /// When tracking off last failed to delete the file: it is tried again a minute later.
    refused: Option<Instant>,
    store: Option<FsLearnedStore>,
}

/// Counts only: what the saver holds is not for logs.
impl std::fmt::Debug for Saver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saver")
            .field("active", &self.live.is_some())
            .finish()
    }
}

impl Saver {
    /// Follow the app: call it every UI poll, before anything that returns early on the
    /// settings. The file is `state.settings.learned_file`.
    pub fn sync(&mut self, engine: &mut StoryEngine, state: &AppState, now: Instant) {
        let path = &state.settings.learned_file;
        let store = self
            .store
            .take()
            .filter(|s| s.path() == path.as_path())
            .unwrap_or_else(|| FsLearnedStore::new(path.clone()));
        self.sync_engine(&store, engine, &SyncInput::of(state), now);
        self.store = Some(store);
    }

    /// Write what changed since the last write, on exit. Does nothing unless tracking was on.
    pub fn flush(&mut self, engine: &StoryEngine) {
        if let Some(store) = self.store.take() {
            self.flush_engine(&store, engine, Instant::now());
            self.store = Some(store);
        }
    }

    /// The decisions of [`Saver::sync`], with the store and the input given.
    ///
    /// - Without `preview`: nothing at all, not even a read.
    /// - Tracking off: the file is deleted once and the engine forgets what it learned.
    /// - First sync with tracking on: the file is read into the engine.
    /// - A changed `forget_epoch`: the engine forgets and the file is deleted.
    /// - A camera that left `cameras`, or that the file names but is no longer configured: the
    ///   engine forgets it and the file is written at once (a read-only file is deleted first).
    /// - A wipe the disk refused is tried again at most once a minute.
    /// - Otherwise at most one write a minute, and only when something changed.
    pub fn sync_engine(
        &mut self,
        store: &dyn LearnedStore,
        engine: &mut StoryEngine,
        input: &SyncInput,
        now: Instant,
    ) {
        if !input.preview {
            return;
        }
        let forgot = self
            .epoch
            .replace(input.forget_epoch)
            .is_some_and(|before| before != input.forget_epoch);
        if !input.tracking {
            self.switch_off(store, engine, now);
            return;
        }
        (self.wiped, self.refused) = (false, None);
        let live = self
            .live
            .get_or_insert_with(|| Live::open(store, engine, now));
        if forgot {
            live.forget_all(store, engine, now);
        }
        let removed = live.cameras.difference(&input.cameras).cloned();
        let mut urgent = false;
        for camera in removed {
            engine.forget_camera(&camera);
            live.base.heights.retain(|view, _| view.camera != camera);
            urgent = true;
        }
        if urgent && live.read_only {
            live.wipe(store);
        }
        if live.cameras != input.cameras {
            live.cameras.clone_from(&input.cameras);
        }
        if urgent || now.saturating_duration_since(live.checked) >= WRITE_EVERY {
            live.write_if_changed(store, engine, now);
        }
    }

    /// The exit write of [`Saver::flush`], with the store given.
    pub fn flush_engine(&mut self, store: &dyn LearnedStore, engine: &StoryEngine, now: Instant) {
        if let Some(live) = self.live.as_mut() {
            live.write_if_changed(store, engine, now);
        }
    }

    /// Tracking is off: drop the loaded state and, once it succeeds, the file.
    fn switch_off(&mut self, store: &dyn LearnedStore, engine: &mut StoryEngine, now: Instant) {
        self.live = None;
        let waiting = self
            .refused
            .is_some_and(|at| now.saturating_duration_since(at) < WRITE_EVERY);
        if self.wiped || waiting {
            return;
        }
        engine.reset_learned();
        self.wiped = delete(store);
        self.refused = (!self.wiped).then_some(now);
    }
}
