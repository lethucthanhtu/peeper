use super::*;

impl DetectUi {
    /// Collects finished results once per frame. Stops the worker when nothing needs it.
    /// Returns notification-centre entries when they are on.
    pub fn poll(&mut self, state: &AppState, ctx: &egui::Context) -> Vec<Msg> {
        let cfg = &state.settings.detection;
        let cameras = state.cameras.len();
        let now = self.now();
        self.eco = state.settings.eco;
        self.note_settings(state);
        if !active(cfg) {
            self.detector = None;
            self.spawn_failed = false;
            self.tracks.clear();
            self.moves.clear();
            self.progress = None;
            self.last_poll = now;
            let s = self.status(cfg, cameras);
            self.log_status(s);
            return Vec::new();
        }
        self.sync_device(cfg);
        self.expire_pending_story(Instant::now());
        let analysed = self.analysed();
        if let Some((seen, at)) = &mut self.progress
            && (*seen != analysed || now - self.last_poll > POLL_GAP)
        {
            *seen = analysed;
            *at = now;
        }
        self.last_poll = now;
        let s = self.status(cfg, cameras);
        self.log_status(s);
        let outcomes = self
            .detector
            .as_ref()
            .map(Detector::take)
            .unwrap_or_default();
        let on = state
            .cameras
            .iter()
            .filter(|c| mode_of(cfg, &c.id) != DetectMode::Off)
            .count();
        let interval = self.limits(cfg).sample_interval(on);
        let mut msgs = Vec::new();
        for o in outcomes {
            let cam = cfg.camera(&o.id);
            if o.mode != cam.mode {
                continue;
            }
            if let Some(story) = o.story {
                crate::ui::story_tick::feed_story(state, &mut self.story, ctx, &o.id, story, o.at);
            }
            if o.scene_jump {
                msgs.push(Msg::SceneJumped(o.id.clone()));
            }
            let dets: Vec<_> = o
                .detections
                .into_iter()
                .filter(|d| d.class.wanted(&cam))
                .collect();
            let started = self
                .tracks
                .entry(o.id.clone())
                .or_default()
                .update(&dets, now, interval);
            if cfg.notify {
                for class in started {
                    if self.throttle.allow(&o.id, class, now) {
                        msgs.push(self.alarm(&o.id, class, o.preview.clone()));
                    }
                }
            }
        }
        self.tracks.retain(|id, t| {
            t.prune(now);
            mode_of(cfg, id) != DetectMode::Off && !t.is_empty()
        });
        self.moves.retain(|id, _| state.camera(id).is_some());
        msgs
    }
}
