use std::sync::Mutex;

use camdeck_core::frame::RepaintFn;
use camdeck_core::sync::lock;

/// What the panel says about the HTTP server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpStatus {
    /// Not wanted: "Allow AI agents" is off.
    #[default]
    Off,
    Running,
    /// Another program holds the port; the user can pick a new one.
    PortBusy,
    /// Windows reserved the port and no program is listening on it.
    PortReserved,
    /// The server could not start.
    Failed,
    /// The Credential Manager would not give or keep the token.
    NoToken,
    /// A tool call failed inside Peeper, so agent access stays off until Peeper restarts. The
    /// host itself never reports this; the app sets it.
    Broken,
}

pub(super) type Status = std::sync::Arc<Mutex<HttpStatus>>;

pub(super) fn set_status(status: &Mutex<HttpStatus>, repaint: Option<&RepaintFn>, new: HttpStatus) {
    let changed = {
        let mut now = lock(status);
        let changed = *now != new;
        *now = new;
        changed
    };
    if changed && let Some(repaint) = repaint {
        repaint();
    }
}
