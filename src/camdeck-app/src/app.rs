//! Owner: T20b. eframe App implementation.
//!
//! Each frame: shell events and background results become [`Msg`]s, tile state changes
//! become [`Msg::TileUpdate`], the UI adds its own, the reducer turns them into effects and
//! [`apply`] executes them. Tiles start on the first frame; bridges after the first painted
//! frame so the window appears before any bridge process launches.

use std::path::PathBuf;

use eframe::egui;

use crate::single_instance::{Guard, ShellEvent};
use crate::state::{AppState, Msg, update};
use crate::ui;
use crate::wiring::{Runtime, apply};

/// Startup progress across the first frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Nothing started yet.
    Skeleton,
    /// Tiles started; bridges start on the next frame.
    TilesStarted,
    Running,
}

pub struct CamDeckApp {
    pub state: AppState,
    pub rt: Runtime,
    /// Keeps the tokio runtime alive for the lifetime of the window.
    _tokio: Option<tokio::runtime::Runtime>,
    shell: Option<Guard>,
    exe_dir: PathBuf,
    phase: Phase,
}

impl CamDeckApp {
    pub fn new(
        state: AppState,
        rt: Runtime,
        tokio: Option<tokio::runtime::Runtime>,
        shell: Option<Guard>,
        exe_dir: PathBuf,
    ) -> CamDeckApp {
        CamDeckApp {
            state,
            rt,
            _tokio: tokio,
            shell,
            exe_dir,
            phase: Phase::Skeleton,
        }
    }

    fn startup(&mut self) {
        match self.phase {
            Phase::Skeleton => {
                self.rt.ffmpeg_ok = camdeck_media::ffmpeg_check::ffmpeg_available(&self.exe_dir);
                if !self.rt.ffmpeg_ok {
                    tracing::error!("FFmpeg DLLs are missing next to camdeck.exe");
                }
                self.rt.sync_lan(&self.state);
                self.rt.start_all(&self.state);
                self.phase = Phase::TilesStarted;
            }
            Phase::TilesStarted => {
                self.rt.start_bridges(&self.state);
                self.phase = Phase::Running;
            }
            Phase::Running => {}
        }
    }

    fn incoming(&mut self) -> Vec<Msg> {
        let mut msgs = Vec::new();
        if let Some(shell) = &self.shell {
            msgs.extend(shell.events().try_iter().map(|e| match e {
                ShellEvent::Activate => Msg::ShellActivate,
                ShellEvent::Resumed => Msg::Resumed,
            }));
        }
        msgs.extend(self.rt.drain_msgs());
        msgs.extend(self.rt.tiles.drain_updates());
        msgs
    }

    fn dispatch(&mut self, msgs: Vec<Msg>) {
        for msg in msgs {
            for effect in update(&mut self.state, msg) {
                apply(effect, &self.state, &mut self.rt);
            }
        }
    }
}

impl eframe::App for CamDeckApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let first = self.phase != Phase::Running;
        let incoming = self.incoming();
        self.dispatch(incoming);
        let msgs = ui::draw(ui, frame, &self.state, &self.rt.tiles);
        self.dispatch(msgs);
        if first {
            // The skeleton is painted first; then tiles, then bridges on the next frame.
            self.startup();
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rt.shutdown();
    }
}
