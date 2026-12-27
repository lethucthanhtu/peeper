use super::*;

impl DetectUi {
    /// [`DetectUi::offer`] for a camera that looks where `view` says: only its area is analysed,
    /// and for [`SETTLE_SECS`] after a move no frame is offered at all; the first frame after
    /// that starts a new motion reference. Returns whether the worker took the frame.
    pub fn offer_in(
        &mut self,
        cfg: &DetectionConfig,
        eco: bool,
        id: &DeviceId,
        frame: DecodedFrame,
        view: DetectView,
    ) -> bool {
        self.offer_in_inner(cfg, eco, id, frame, view, None)
    }

    pub(crate) fn offer_in_with_wakeup(
        &mut self,
        cfg: &DetectionConfig,
        eco: bool,
        id: &DeviceId,
        frame: DecodedFrame,
        view: DetectView,
        ctx: &egui::Context,
    ) -> bool {
        self.offer_in_inner(cfg, eco, id, frame, view, Some(ctx))
    }

    fn offer_in_inner(
        &mut self,
        cfg: &DetectionConfig,
        eco: bool,
        id: &DeviceId,
        frame: DecodedFrame,
        view: DetectView,
        wakeup_ctx: Option<&egui::Context>,
    ) -> bool {
        self.eco = eco;
        let mode = mode_of(cfg, id);
        if mode == DetectMode::Off || !active(cfg) {
            return false;
        }
        let now = self.now();
        let settle = self.moves.entry(id.clone()).or_insert(Settle {
            moves: view.moves,
            until: f64::NEG_INFINITY,
            fresh: false,
        });
        if settle.moves != view.moves {
            *settle = Settle {
                moves: view.moves,
                until: now + SETTLE_SECS,
                fresh: true,
            };
        }
        if view.travelling {
            // The camera is still turning to its preset: the first frame after it arrives
            // starts the new motion reference.
            settle.fresh = true;
            return false;
        }
        if view.arrived {
            // The new area applies to the first frame after the camera rests on its preset.
            settle.until = settle.until.min(now);
        }
        if now < settle.until {
            return false;
        }
        let fresh = settle.fresh;
        self.sync_device(cfg);
        if self.detector.is_none() && !self.spawn_failed {
            let device = cfg.device_for(self.eco);
            match Detector::spawn(file_loader(device, self.marker.clone())) {
                Ok(d) => {
                    self.device = device;
                    self.detector = Some(d);
                }
                Err(e) => {
                    tracing::warn!("detection worker did not start: {e}");
                    self.spawn_failed = true;
                }
            }
        }
        let limits = self.limits(cfg);
        if self.progress.is_none() && self.detector.is_some() {
            // The wait starts with the first offered frame, not when detection is switched on.
            self.progress = Some((self.analysed(), now));
        }
        let Some(d) = &mut self.detector else {
            return false;
        };
        if let Some(ctx) = wakeup_ctx {
            let ctx = ctx.clone();
            d.set_wakeup(std::sync::Arc::new(move || ctx.request_repaint()));
        }
        d.set_story_tracking(cfg.story_tracking);
        let scope = Scope {
            area: view.area,
            fresh,
        };
        let taken = d.offer_in(id, frame, mode, cfg.motion_sensitivity, &limits, now, scope);
        if taken && let Some(s) = self.moves.get_mut(id) {
            s.fresh = false;
        }
        taken
    }

    #[cfg(test)]
    pub(crate) fn push_outcome_for_test(&self, outcome: crate::detect::worker::Outcome) {
        self.detector
            .as_ref()
            .expect("test outcome needs an installed detector")
            .push_outcome_for_test(outcome);
    }
}
