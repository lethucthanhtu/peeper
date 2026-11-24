//! PTZ movement mapping, safety timeout, and simulated state notifications.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::api::ApiError;

/// Clamps PTZ timeout to a safe range (100 ms to 5000 ms).
#[must_use]
pub fn clamp_timeout(ms: Option<u64>) -> u64 {
    ms.unwrap_or(1000).clamp(100, 5000)
}

/// Maps continuous move velocity (pan, tilt) to an Imou Open Platform operation code.
///
/// Imou operation codes:
/// - 0: Up
/// - 1: Down
/// - 2: Left
/// - 3: Right
/// - 4: LeftUp
/// - 5: LeftDown
/// - 6: RightUp
/// - 7: RightDown
/// - 8: ZoomIn
/// - 9: ZoomOut
/// - 10: Stop
#[must_use]
pub fn plan_operation(pan: f64, tilt: f64) -> Option<u8> {
    const EPSILON: f64 = 0.05;
    let right = pan > EPSILON;
    let left = pan < -EPSILON;
    let up = tilt > EPSILON;
    let down = tilt < -EPSILON;

    match (left, right, up, down) {
        (true, false, true, false) => Some(4),  // LeftUp
        (false, true, true, false) => Some(7),  // RightUp
        (true, false, false, true) => Some(5),  // LeftDown
        (false, true, false, true) => Some(6),  // RightDown
        (true, false, false, false) => Some(2), // Left
        (false, true, false, false) => Some(3), // Right
        (false, false, true, false) => Some(0), // Up
        (false, false, false, true) => Some(1), // Down
        _ => None,                              // Both zero or conflicting -> Stop
    }
}

/// Sink for moving camera state changes (used by fake mode for `$/fake.ptzState`).
pub type PtzObserver = mpsc::UnboundedSender<(String, bool)>;

/// Trait for dispatching PTZ movements to the cloud or mock.
pub trait PtzSink: Send + Sync + 'static {
    fn move_ptz<'a>(
        &'a self,
        serial: &'a str,
        operation: u8,
        duration_ms: u32,
    ) -> crate::api::BoxFut<'a, Result<(), ApiError>>;
}

/// Coordinates PTZ movement, safety auto-stop timers, and fake notifications.
pub struct PtzController {
    sink: Arc<dyn PtzSink>,
    observer: Option<PtzObserver>,
    active_timers: Mutex<HashMap<String, JoinHandle<()>>>,
}

impl PtzController {
    #[must_use]
    pub fn new(sink: Arc<dyn PtzSink>, observer: Option<PtzObserver>) -> Self {
        Self {
            sink,
            observer,
            active_timers: Mutex::new(HashMap::new()),
        }
    }

    /// Moves a camera in the given direction with an auto-stop safety timeout.
    pub async fn move_camera(
        &self,
        serial: &str,
        operation: u8,
        timeout_ms: u64,
    ) -> Result<(), ApiError> {
        // Cancel existing timer for this camera
        let prev = {
            let mut lock = self.active_timers.lock().unwrap_or_else(|e| e.into_inner());
            lock.remove(serial)
        };
        if let Some(t) = prev {
            t.abort();
        }

        if let Some(obs) = &self.observer {
            let _ = obs.send((serial.to_string(), true));
        }

        self.sink
            .move_ptz(serial, operation, timeout_ms as u32)
            .await?;

        // Schedule auto-stop notification / completion
        let serial_owned = serial.to_string();
        let observer = self.observer.clone();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(timeout_ms)).await;
            if let Some(obs) = observer {
                let _ = obs.send((serial_owned, false));
            }
        });

        let mut lock = self.active_timers.lock().unwrap_or_else(|e| e.into_inner());
        lock.insert(serial.to_string(), timer);

        Ok(())
    }

    /// Explicitly stops a camera.
    pub async fn stop(&self, serial: &str) {
        let prev = {
            let mut lock = self.active_timers.lock().unwrap_or_else(|e| e.into_inner());
            lock.remove(serial)
        };
        if let Some(t) = prev {
            t.abort();
        }

        let _ = self.sink.move_ptz(serial, 10, 0).await;
        if let Some(obs) = &self.observer {
            let _ = obs.send((serial.to_string(), false));
        }
    }

    /// Stops all moving cameras on shutdown.
    pub async fn stop_all(&self) {
        let serials: Vec<String> = {
            let mut lock = self.active_timers.lock().unwrap_or_else(|e| e.into_inner());
            lock.drain()
                .map(|(s, t)| {
                    t.abort();
                    s
                })
                .collect()
        };

        for s in serials {
            let _ = self.sink.move_ptz(&s, 10, 0).await;
            if let Some(obs) = &self.observer {
                let _ = obs.send((s, false));
            }
        }
    }
}
