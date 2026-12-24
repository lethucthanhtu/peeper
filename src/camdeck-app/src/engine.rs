//! The window-free core of the app (ADR-0089).
//!
//! [`Engine`] owns the state, the runtime and the startup steps. The shell
//! ([`crate::app::CamDeckApp`]) calls the steps between its own window work; `Engine::pump`
//! (tests only) runs them in the same order without a window. Nothing here names the window toolkit.

use std::path::PathBuf;

use camdeck_core::ids::DeviceId;

use crate::eco;
use crate::single_instance::{Guard, ShellEvent};
use crate::state::{AppState, Msg, update};
use crate::wiring::{Runtime, apply};

#[cfg(test)]
pub(crate) mod tests;

/// Startup progress across the first frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Nothing started yet.
    Skeleton,
    /// Tiles started; bridges start on the next frame.
    TilesStarted,
    Running,
}

pub struct Engine {
    pub state: AppState,
    pub rt: Runtime,
    // Fields drop in this order: `rt`, then Tokio, whose drop waits for blocking work that may
    // still write to the data folder, then the guard, so no second start gets in before that.
    /// Keeps the Tokio runtime alive as long as the engine.
    _tokio: Option<tokio::runtime::Runtime>,
    shell: Option<Guard>,
    pub(crate) phase: Phase,
    exe_dir: PathBuf,
    /// When Eco trims the working set (ADR-0034).
    trimmer: eco::Trimmer,
}

impl Engine {
    pub(crate) fn new(
        state: AppState,
        rt: Runtime,
        tokio: Option<tokio::runtime::Runtime>,
        shell: Option<Guard>,
        exe_dir: PathBuf,
    ) -> Engine {
        rt.eco
            .store(state.settings.eco, std::sync::atomic::Ordering::Relaxed);
        Engine {
            state,
            rt,
            _tokio: tokio,
            shell,
            phase: Phase::Skeleton,
            exe_dir,
            trimmer: eco::Trimmer::default(),
        }
    }

    /// One step without a window, in the order of the shell's hidden pass: until startup is
    /// done it only advances startup; after that it takes the window change, the incoming
    /// messages and the Eco trim.
    #[cfg(test)]
    pub(crate) fn pump(&mut self, window: eco::Window) {
        if self.phase != Phase::Running {
            self.startup();
            return;
        }
        self.window_changed(window);
        let incoming = self.incoming();
        self.dispatch(incoming);
        self.trim_when_due(window);
    }

    /// Tells the state what the window looks like now. Runs before [`Self::incoming`], so a
    /// fetch Eco held back goes out when the window is back (ADR-0037).
    pub(crate) fn window_changed(&mut self, window: eco::Window) {
        self.dispatch(crate::state::window_msgs(window));
    }

    /// Advances startup by one step: tiles first, then bridges and the tickers.
    pub(crate) fn startup(&mut self) {
        match self.phase {
            Phase::Skeleton => {
                self.rt.ffmpeg_ok = camdeck_media::ffmpeg_check::ffmpeg_available(&self.exe_dir);
                if !self.rt.ffmpeg_ok {
                    tracing::error!("FFmpeg DLLs are missing next to peeper.exe");
                }
                self.rt.sync_lan(&self.state);
                self.rt.enumerate_gpus();
                self.rt.start_all(&self.state);
                self.phase = Phase::TilesStarted;
            }
            Phase::TilesStarted => {
                self.rt.start_bridges(&self.state);
                self.after_start();
                self.phase = Phase::Running;
            }
            Phase::Running => {}
        }
    }

    /// Once the window is up: fixes a Run value that points at an old exe path, shows how the
    /// last update install went, and starts the tickers.
    fn after_start(&mut self) {
        match crate::autostart::repair_with_options(
            &*self.rt.run_key,
            &self.rt.exe_path,
            self.state.settings.start_minimized,
        ) {
            crate::autostart::Repair::Fixed => {
                tracing::info!("start-up entry now points at this exe")
            }
            crate::autostart::Repair::Failed => tracing::warn!("could not fix the start-up entry"),
            _ => {}
        }
        let updates = crate::update::updates_dir(self.rt.data_dir().root());
        if let Some(report) = crate::update::helper::take_install_report(&updates) {
            // The helper has no log of its own; what went wrong there lands here.
            match &report.error {
                Some(error) => tracing::warn!(result = ?report.result, %error, "update helper"),
                None => tracing::info!(result = ?report.result, "update helper"),
            }
            self.dispatch(vec![Msg::UpdateInstalled(report)]);
        }
        crate::update::helper::clear_stale(&updates, crate::update::Version::current());
        self.start_tickers();
        self.dispatch(vec![Msg::Sitemap(crate::sitemap::SitemapMsg::Load)]);
    }

    /// Starts the update, preset and record-sync tickers and the sleep watch, then syncs once.
    fn start_tickers(&mut self) {
        self.rt.start_update_ticker();
        self.rt.start_preset_scheduler();
        self.rt.start_sync_ticker();
        self.rt.start_wake_watch();
        // Sync on start: a signed-in account syncs without a click (ADR-0061).
        self.dispatch(vec![Msg::SyncStart]);
    }

    /// Hands what the state now plans to the runtime: preset schedules, the next record
    /// sync, PTZ observers and Eco.
    fn follow_state(&mut self) {
        self.rt
            .set_schedules_active(self.state.has_enabled_preset_schedule());
        self.rt.set_sync_planned(self.state.sync_auto.planned());
        crate::wiring::sync_ptz_observers(&self.state, &mut self.rt);
        self.rt.eco.store(
            self.state.settings.eco,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// What arrived since the last step: shell events, clicked toasts, background results and
    /// tile updates, in that order.
    pub(crate) fn incoming(&mut self) -> Vec<Msg> {
        let mut msgs = Vec::new();
        if let Some(shell) = &self.shell {
            msgs.extend(shell.events().try_iter().map(|e| match e {
                ShellEvent::Activate => Msg::ShellActivate,
                // A tile waiting to reconnect retries now; live tiles ignore it.
                ShellEvent::Resumed | ShellEvent::NetworkChanged => Msg::Resumed,
            }));
        }
        msgs.extend(
            crate::notify_toast::take_pending_activations()
                .into_iter()
                .map(toast_activation),
        );
        msgs.extend(self.rt.drain_msgs());
        msgs.extend(self.rt.tiles.drain_updates());
        msgs.extend(self.rt.tiles.drain_names());
        msgs
    }

    /// Runs the messages through the reducer and carries out their effects.
    pub(crate) fn dispatch(&mut self, msgs: Vec<Msg>) {
        for msg in msgs {
            for effect in update(&mut self.state, msg) {
                crate::sitemap::observe(&mut self.state, &effect);
                apply(effect, &self.state, &mut self.rt);
            }
        }
        self.follow_state();
    }

    /// Eco gives cold pages back to Windows after startup and while the window is away.
    pub(crate) fn trim_when_due(&mut self, window: eco::Window) {
        let eco = self.state.settings.eco;
        if self
            .trimmer
            .due(std::time::Instant::now(), eco, window.away())
        {
            // The call can take tens of milliseconds on a large working set: not on the UI thread.
            let spawned = std::thread::Builder::new()
                .name("eco-trim".into())
                .spawn(|| {
                    let ok = eco::trim_working_set();
                    tracing::debug!(ok, "eco trimmed the working set");
                });
            if let Err(e) = spawned {
                tracing::debug!("eco trim thread did not start: {e}");
            }
        }
    }
}

/// What a toast click does. The launch string names the update toast, an action (the startup
/// summary opens the notification centre) or else the camera an event toast is about.
fn toast_activation(launch: String) -> Msg {
    use crate::actions::{ActionId, from_toast_launch};
    if launch == crate::update::UPDATE_TOAST_LAUNCH {
        return Msg::OpenUpdate;
    }
    match from_toast_launch(&launch) {
        // Open rather than toggle: the click must never close a centre that is already open.
        Some(ActionId::Notifications) => Msg::OpenNotificationCenter,
        _ => match crate::notify_toast::parse_event_launch(&launch) {
            Some((dev, alarm)) => {
                Msg::ToastEventActivated(DeviceId::new(dev), camdeck_core::ids::AlarmId::new(alarm))
            }
            None => Msg::ToastActivated(DeviceId::new(launch)),
        },
    }
}
