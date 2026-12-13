//! One 3D build at a time per data folder.
//!
//! A build's checkpoints and result live in one work folder, so two helpers on it would corrupt
//! each other. [`Flights::enter`] hands out a [`Flight`] for a data folder or refuses with
//! [`Build3dError::Busy`]; dropping the flight frees the folder. The same registry carries the
//! Cancel button's signal to the running build, and says whether the work folder may be deleted
//! ([`Flights::idle`]). The app itself runs once per user (`single_instance`), so a registry in
//! the process is the whole guard.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::Notify;

use super::error::Build3dError;

/// The builds under way, by data folder.
#[derive(Debug, Default)]
pub struct Flights {
    running: Mutex<HashMap<PathBuf, Arc<Notify>>>,
}

impl Flights {
    /// The registry of this process.
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<Flights>> = OnceLock::new();
        SHARED.get_or_init(Arc::default).clone()
    }

    /// Claims `root` for one build, or [`Build3dError::Busy`] when one already runs there.
    pub fn enter(self: &Arc<Self>, root: &Path) -> Result<Flight, Build3dError> {
        let stop = Arc::new(Notify::new());
        match self.slots().entry(root.to_path_buf()) {
            std::collections::hash_map::Entry::Occupied(_) => Err(Build3dError::Busy),
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Arc::clone(&stop));
                Ok(Flight {
                    flights: Arc::clone(self),
                    root: root.to_path_buf(),
                    stop,
                })
            }
        }
    }

    /// Asks the build under way in `root` to stop; nothing happens when none runs.
    pub fn cancel(&self, root: &Path) {
        if let Some(stop) = self.slots().get(root) {
            stop.notify_one();
        }
    }

    /// Whether no build runs in `root`, so its work folder may be deleted.
    pub fn idle(&self, root: &Path) -> bool {
        !self.slots().contains_key(root)
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Arc<Notify>>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The claim on a data folder. The folder is free again when it is dropped.
#[derive(Debug)]
pub struct Flight {
    flights: Arc<Flights>,
    root: PathBuf,
    stop: Arc<Notify>,
}

impl Flight {
    /// Completes when [`Flights::cancel`] is called for this folder, even if that happened
    /// before this was first polled.
    pub async fn cancelled(&self) {
        self.stop.notified().await;
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.flights.slots().remove(&self.root);
    }
}

#[cfg(test)]
mod tests;
