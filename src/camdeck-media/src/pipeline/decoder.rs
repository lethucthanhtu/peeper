//! Decoder-thread state and control loop for a live pipeline.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};

use camdeck_core::caps::{Codec, DecodeMode};
use camdeck_core::error::{Error, MediaError};
use camdeck_core::frame::RepaintFn;
use tokio::sync::mpsc;

use super::decode_hw::DeviceProbe;
use super::{
    AccessUnit, CpuDecoder, CpuReason, Ctrl, DECODER_POLL, DecodePath, DecoderInfo, DeviceManager,
    HW_FALLBACK_LOG, HwDecoder, OutParts, PathChoice, PipelineEvent, Profile, Shared, SnapshotTx,
    TileDecoder, open_hw, select_decode, sps_profile,
};
use crate::path::GpuProbe;

pub(super) struct DecoderCfg {
    pub(super) shared: Arc<Shared>,
    pub(super) events: mpsc::Sender<PipelineEvent>,
    pub(super) ctrl: Receiver<Ctrl>,
    pub(super) repaint: RepaintFn,
    pub(super) decode_mode: DecodeMode,
    pub(super) env_cpu: bool,
    pub(super) gpu: Option<Arc<DeviceManager>>,
}

/// Hardware decoder context kept for the fallback WARN and device-loss reports.
struct HwInfo {
    adapter: String,
    profile: Profile,
    generation: u64,
}

pub(super) struct DecoderThread {
    cfg: DecoderCfg,
    codec: Codec,
    rx: Receiver<AccessUnit>,
    out: OutParts,
    dec: Option<Box<dyn TileDecoder>>,
    hw: Option<HwInfo>,
    /// What the current decoder is, reported with the first frame.
    info: Option<DecoderInfo>,
    /// (profile, w, h) the current decoder was opened for.
    opened_for: Option<(Profile, u32, u32)>,
    /// Waiting for `resume_decoder` (device loss or `stop_decoder`).
    stopped: bool,
    first_sent: bool,
    pending_snapshots: Vec<(u8, SnapshotTx)>,
}

enum Flow {
    Continue,
    Exit,
}

impl DecoderThread {
    pub(super) fn new(cfg: DecoderCfg, codec: Codec, rx: Receiver<AccessUnit>) -> DecoderThread {
        let out = OutParts::new(cfg.repaint.clone());
        DecoderThread {
            cfg,
            codec,
            rx,
            out,
            dec: None,
            hw: None,
            info: None,
            opened_for: None,
            stopped: false,
            first_sent: false,
            pending_snapshots: Vec::new(),
        }
    }

    pub(super) fn run(mut self) {
        loop {
            if self.cfg.shared.is_closed() {
                return;
            }
            loop {
                match self.cfg.ctrl.try_recv() {
                    Ok(c) => self.control(c),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            match self.rx.recv_timeout(DECODER_POLL) {
                Ok(au) => {
                    if let Flow::Exit = self.access_unit(au) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.serve_snapshots();
        }
    }

    fn control(&mut self, c: Ctrl) {
        match c {
            Ctrl::Snapshot(q, tx) => self.pending_snapshots.push((q, tx)),
            Ctrl::Stop => {
                self.dec = None;
                self.hw = None;
                self.stopped = true;
            }
            Ctrl::Resume(generation) => {
                tracing::debug!(generation, "decoder resumed");
                self.dec = None;
                self.hw = None;
                self.stopped = false;
            }
        }
    }

    fn serve_snapshots(&mut self) {
        if self.pending_snapshots.is_empty() {
            return;
        }
        let Some(dec) = self.dec.as_mut() else {
            return;
        };
        let mut still = Vec::new();
        for (q, tx) in self.pending_snapshots.drain(..) {
            match dec.snapshot_jpeg(q) {
                Some(r) => {
                    let _ = tx.send(r.map_err(|e| Error::Media(MediaError::Decoder(e))));
                }
                None => still.push((q, tx)),
            }
        }
        self.pending_snapshots = still;
    }

    fn fatal(&mut self, e: MediaError) -> Flow {
        self.cfg.shared.failed.store(true, Relaxed);
        let _ = self.cfg.events.try_send(PipelineEvent::Error(e));
        Flow::Exit
    }

    fn access_unit(&mut self, au: AccessUnit) -> Flow {
        #[cfg(feature = "fault-injection")]
        {
            let ns = self.cfg.shared.slow_ns.load(Relaxed);
            if ns > 0 {
                std::thread::sleep(std::time::Duration::from_nanos(ns));
            }
        }
        if self.stopped {
            self.cfg.shared.skips.fetch_add(1, Relaxed);
            return Flow::Continue;
        }
        if au.is_key {
            let key = (sps_profile(self.codec, &au.data), au.w, au.h);
            if self.dec.is_some() && self.opened_for.is_some_and(|o| o != key) {
                tracing::debug!(?key, "stream parameters changed; reopening the decoder");
                self.dec = None;
                self.hw = None;
            }
        }
        if self.dec.is_none() {
            if !au.is_key {
                self.cfg.shared.skips.fetch_add(1, Relaxed);
                return Flow::Continue;
            }
            if let Err(e) = self.open(&au) {
                let m = match e {
                    Error::Media(m) => m,
                    other => MediaError::Decoder(other.to_string()),
                };
                return self.fatal(m);
            }
        }
        let flow = self.decode(&au);
        if let Flow::Exit = flow {
            return flow;
        }
        if !self.first_sent
            && let (Some(dec), Some((w, h))) = (self.dec.as_ref(), self.out.first_src)
        {
            self.first_sent = true;
            let decoder = self.info.clone().unwrap_or(match dec.path() {
                DecodePath::Hw => DecoderInfo::Gpu {
                    adapter: String::new(),
                    adapter_fallback: false,
                },
                DecodePath::Cpu => DecoderInfo::Cpu(CpuReason::NoHardwareGpu),
            });
            let _ = self.cfg.events.try_send(PipelineEvent::FirstFrame {
                decoder,
                codec: self.codec,
                w,
                h,
            });
        }
        Flow::Continue
    }

    fn decode(&mut self, au: &AccessUnit) -> Flow {
        let Some(dec) = self.dec.as_mut() else {
            return Flow::Continue;
        };
        let mut out = self.out.output(&self.cfg.shared);
        let Err(e) = dec.decode(au, &mut out) else {
            self.cfg.shared.video_shown(au.pts_us);
            return Flow::Continue;
        };
        if dec.path() == DecodePath::Cpu {
            return self.fatal(MediaError::Decoder(e));
        }
        if !dec.produced_frame() {
            self.fall_back_to_cpu(&e, CpuReason::NoFirstFrame);
            return match CpuDecoder::open(self.codec) {
                Ok(cpu) => {
                    self.dec = Some(Box::new(cpu));
                    Flow::Continue
                }
                Err(e) => self.fatal(MediaError::Decoder(e)),
            };
        }
        let removed = self
            .cfg
            .gpu
            .as_ref()
            .and_then(|g| g.device())
            .is_some_and(|(d, _)| d.removed_reason().is_some());
        if removed {
            let generation = self.hw.as_ref().map_or(0, |h| h.generation);
            tracing::info!(generation, error = %e, "GPU device lost; waiting for recovery");
            if let Some(g) = &self.cfg.gpu {
                g.report_lost(generation);
            }
            self.dec = None;
            self.hw = None;
            self.stopped = true;
            return Flow::Continue;
        }
        self.fatal(MediaError::Decoder(e))
    }

    fn fall_back_to_cpu(&mut self, why: &str, reason: CpuReason) {
        let (adapter, profile) = self
            .hw
            .take()
            .map_or((String::new(), Profile::Other), |h| (h.adapter, h.profile));
        tracing::debug!(error = why, "hardware decode failed; using the CPU path");
        if reason.is_warning(self.cfg.decode_mode) {
            HW_FALLBACK_LOG.warn_once(&adapter, self.codec, profile);
        } else {
            tracing::info!(%reason, adapter, "hardware decode failed; using the CPU path");
        }
        self.info = Some(DecoderInfo::Cpu(reason.clone()));
        let _ = self.cfg.events.try_send(PipelineEvent::HwFallback(reason));
    }

    fn open(&mut self, au: &AccessUnit) -> Result<(), Error> {
        let profile = sps_profile(self.codec, &au.data);
        self.opened_for = Some((profile, au.w, au.h));
        let cpu_forced = self.cfg.env_cpu || self.cfg.decode_mode == DecodeMode::Cpu;
        let device = if cpu_forced {
            None
        } else {
            self.cfg.gpu.as_ref().and_then(|g| g.device())
        };
        let generation = device.as_ref().map_or(0, |(_, g)| *g);
        let device_fallback = device
            .as_ref()
            .is_some_and(|(d, _)| d.preferred_adapter_missing());
        let d3d = device.and_then(|(d, _)| d.d3d11_device());
        let probe = DeviceProbe(d3d.clone());
        let choice = select_decode(
            self.cfg.decode_mode,
            self.cfg.env_cpu,
            &probe,
            Some(self.codec),
            profile,
            au.w,
            au.h,
        )?;
        let adapter = probe.adapter().map(|a| a.name).unwrap_or_default();
        if choice == PathChoice::Hw {
            self.hw = Some(HwInfo {
                adapter: adapter.clone(),
                profile,
                generation,
            });
        }
        let codec = self.codec;
        let (info, hw) = open_hw(choice, &adapter, device_fallback, || {
            let d3d = d3d.as_ref().ok_or_else(|| "no D3D11 device".to_owned())?;
            HwDecoder::open(d3d, codec)
        });
        if let Some(hw) = hw {
            self.info = Some(info);
            self.dec = Some(Box::new(hw));
            return Ok(());
        }
        match info {
            DecoderInfo::Cpu(reason @ CpuReason::OpenFailed(_)) => {
                self.fall_back_to_cpu(&reason.to_string(), reason);
            }
            other => {
                self.hw = None;
                self.info = Some(other);
            }
        }
        let cpu = CpuDecoder::open(self.codec).map_err(|e| Error::Media(MediaError::Decoder(e)))?;
        self.dec = Some(Box::new(cpu));
        Ok(())
    }
}
