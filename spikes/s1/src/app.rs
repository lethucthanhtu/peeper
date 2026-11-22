//! The two-tile eframe/glow viewer that drives one measured run and produces its report.
use crate::decode::d3d11::{self, AdapterInfo, GpuDevice};
use crate::decode::{DecodeMode, Knobs, TileSize};
use crate::frame::{DecodedFrame, RepaintFn};
use crate::metrics::{self, CpuClock, LatencyHist, mib};
use crate::report::{LatencyMs, RunReport, SCHEMA, Sample, TileReport, sample_near};
use crate::source::SourceSpec;
use crate::tile::{TileHandle, start_tile};
use anyhow::{Result, anyhow};
use eframe::egui;
use eframe::glow::{self, HasContext};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIVE_TIMEOUT: Duration = Duration::from_secs(30);
const FONT_PATH: &str = r"C:\Windows\Fonts\segoeui.ttf";

pub struct RunArgs {
    pub label: String,
    pub mode: DecodeMode,
    pub codec: String,
    pub knobs: Knobs,
    pub tile: TileSize,
    /// Seconds after live; default 75.
    pub duration_s: u64,
    pub report: PathBuf,
    /// `--renderer wgpu` (Task 11 Step 5b, owner comparison only; never the default).
    #[cfg(feature = "wgpu-compare")]
    pub wgpu: bool,
}

type ReportSlot = Arc<Mutex<Option<RunReport>>>;

struct TileView {
    h: TileHandle,
    tex: Option<(glow::Texture, egui::TextureId)>,
    /// The egui-managed texture used instead of `tex` under `--renderer wgpu`.
    #[cfg(feature = "wgpu-compare")]
    managed: Option<egui::TextureHandle>,
    presented: u64,
    presented_at_live: u64,
    /// For the overlay: presented count and time at the last 1 Hz tick.
    fps_mark: (u64, Instant),
    fps: f64,
}

struct S1App {
    args: RunArgs,
    tiles: Vec<TileView>,
    adapter: Option<AdapterInfo>,
    start_error: Option<String>,
    started: Instant,
    first_window_ms: Option<u64>,
    live_at: Option<Instant>,
    time_to_live_ms: Option<u64>,
    cpu: Option<CpuClock>,
    samples: Vec<Sample>,
    next_sample_s: f64,
    peak_ws_mb: f64,
    upload_nanos: u64,
    /// Σ copy + upload nanos at t_live = 30 s and 60 s.
    copy_mark_30: Option<u64>,
    copy_mark_60: Option<u64>,
    present_hist: LatencyHist,
    decode_hist: LatencyHist,
    overlay_p50: Option<f64>,
    slot: ReportSlot,
    done: bool,
    #[cfg(feature = "wgpu-compare")]
    ctx: egui::Context,
}

fn load_font(ctx: &egui::Context) {
    match std::fs::read(FONT_PATH) {
        Ok(bytes) => {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "segoeui".into(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "segoeui".into());
            }
            ctx.set_fonts(fonts);
        }
        Err(e) => eprintln!("warning: {FONT_PATH} not loaded: {e}"),
    }
}

impl S1App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        args: RunArgs,
        rt: tokio::runtime::Handle,
        slot: ReportSlot,
    ) -> S1App {
        let started = Instant::now();
        load_font(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let repaint: RepaintFn = Arc::new(move || ctx.request_repaint());
        let mut start_error = None;
        let mut gpu: Option<Arc<GpuDevice>> = None;
        if args.mode == DecodeMode::Hw {
            match d3d11::create_device() {
                Ok(d) => gpu = Some(d),
                Err(e) => start_error = Some(format!("D3D11 device: {e:#}")),
            }
        }
        let adapter = gpu.as_ref().map(|g| g.adapter.clone());
        let mut tiles = Vec::new();
        if start_error.is_none() {
            for index in 1..=2 {
                match SourceSpec::from_env_or_default(index, &args.codec) {
                    Ok(spec) => {
                        let h = start_tile(
                            &rt,
                            index,
                            spec,
                            args.mode,
                            gpu.clone(),
                            args.knobs,
                            args.tile,
                            repaint.clone(),
                        );
                        tiles.push(TileView {
                            h,
                            tex: None,
                            #[cfg(feature = "wgpu-compare")]
                            managed: None,
                            presented: 0,
                            presented_at_live: 0,
                            fps_mark: (0, started),
                            fps: 0.0,
                        });
                    }
                    Err(e) => {
                        start_error = Some(format!("source {index}: {e:#}"));
                        break;
                    }
                }
            }
        }
        S1App {
            args,
            tiles,
            adapter,
            start_error,
            started,
            first_window_ms: None,
            live_at: None,
            time_to_live_ms: None,
            cpu: None,
            samples: Vec::new(),
            next_sample_s: 0.0,
            peak_ws_mb: 0.0,
            upload_nanos: 0,
            copy_mark_30: None,
            copy_mark_60: None,
            present_hist: LatencyHist::new(),
            decode_hist: LatencyHist::new(),
            overlay_p50: None,
            slot,
            done: false,
            #[cfg(feature = "wgpu-compare")]
            ctx: cc.egui_ctx.clone(),
        }
    }

    fn copy_total(&self) -> u64 {
        self.tiles
            .iter()
            .map(|t| t.h.stats.copy_nanos.load(Relaxed))
            .sum::<u64>()
            + self.upload_nanos
    }

    /// Uploads one frame into the tile's texture, creating and registering it once.
    fn upload(&mut self, i: usize, f: &DecodedFrame, frame: &mut eframe::Frame) -> Result<()> {
        #[cfg(feature = "wgpu-compare")]
        if self.args.wgpu {
            return self.upload_managed(i, f);
        }
        let gl = frame
            .gl()
            .ok_or_else(|| anyhow!("no glow context"))?
            .clone();
        let (w, h) = (self.args.tile.width as i32, self.args.tile.height as i32);
        if f.width as i32 != w || f.height as i32 != h {
            return Err(anyhow!(
                "frame {}x{} does not match tile {w}x{h}",
                f.width,
                f.height
            ));
        }
        if self.tiles[i].tex.is_none() {
            // SAFETY: called on the UI thread that owns the current GL context; the texture is
            // allocated with no initial data.
            let tex = unsafe {
                let tex = gl
                    .create_texture()
                    .map_err(|e| anyhow!("create_texture: {e}"))?;
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::BGRA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                tex
            };
            // Registered exactly once per tile: eframe cannot replace or free it.
            let id = frame.register_native_glow_texture(tex);
            self.tiles[i].tex = Some((tex, id));
        }
        let (tex, _) = self.tiles[i].tex.unwrap();
        let need = f.stride as usize * (h as usize - 1) + w as usize * 4;
        if !f.stride.is_multiple_of(4) || f.data.len() < need {
            return Err(anyhow!("frame buffer too small or misaligned"));
        }
        let t0 = Instant::now();
        // SAFETY: UI thread with the current GL context; `f.data` holds at least `need` bytes,
        // which covers `h` rows of `stride` bytes as GL reads them with UNPACK_ROW_LENGTH.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, (f.stride / 4) as i32);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                w,
                h,
                glow::BGRA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&f.data[..need])),
            );
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.upload_nanos += t0.elapsed().as_nanos() as u64;
        Ok(())
    }

    /// `--renderer wgpu`: BGRA → `ColorImage` → `TextureHandle::set`; the conversion and
    /// hand-off count as upload time, like the GL upload.
    #[cfg(feature = "wgpu-compare")]
    fn upload_managed(&mut self, i: usize, f: &DecodedFrame) -> Result<()> {
        let (w, h) = (
            self.args.tile.width as usize,
            self.args.tile.height as usize,
        );
        if f.width as usize != w || f.height as usize != h {
            return Err(anyhow!(
                "frame {}x{} does not match tile {w}x{h}",
                f.width,
                f.height
            ));
        }
        let stride = f.stride as usize;
        if stride < w * 4 || f.data.len() < stride * (h - 1) + w * 4 {
            return Err(anyhow!("frame buffer too small"));
        }
        let t0 = Instant::now();
        let mut pixels = Vec::with_capacity(w * h);
        for row in 0..h {
            let line = &f.data[row * stride..row * stride + w * 4];
            pixels.extend(
                line.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| egui::Color32::from_rgb(p[2], p[1], p[0])),
            );
        }
        let image = egui::ColorImage::new([w, h], pixels);
        let opts = egui::TextureOptions::LINEAR;
        match &mut self.tiles[i].managed {
            Some(t) => t.set(image, opts),
            None => {
                self.tiles[i].managed = Some(self.ctx.load_texture(format!("tile{i}"), image, opts))
            }
        }
        self.upload_nanos += t0.elapsed().as_nanos() as u64;
        Ok(())
    }

    /// Advances the live/sampling timeline; returns the run error if the run must end now.
    fn tick(&mut self, now: Instant) -> Option<Option<String>> {
        if let Some(e) = &self.start_error {
            return Some(Some(e.clone()));
        }
        for (i, t) in self.tiles.iter().enumerate() {
            if let Some(e) = t.h.error.lock().unwrap().clone() {
                return Some(Some(format!("tile {}: {e}", i + 1)));
            }
        }
        let Some(live_at) = self.live_at else {
            if self
                .tiles
                .iter()
                .all(|t| t.h.stats.first_frame_at.get().is_some())
            {
                self.live_at = Some(now);
                self.time_to_live_ms = Some(metrics::ms_since_process_creation());
                self.cpu = Some(CpuClock::start());
                for t in &mut self.tiles {
                    t.presented_at_live = t.presented;
                }
                return None;
            }
            if now - self.started > LIVE_TIMEOUT {
                return Some(Some(format!(
                    "not live within {} s",
                    LIVE_TIMEOUT.as_secs()
                )));
            }
            return None;
        };
        let t_live = (now - live_at).as_secs_f64();
        if t_live >= 30.0 && self.copy_mark_30.is_none() {
            self.copy_mark_30 = Some(self.copy_total());
        }
        if t_live >= 60.0 && self.copy_mark_60.is_none() {
            self.copy_mark_60 = Some(self.copy_total());
        }
        if t_live >= self.next_sample_s {
            self.next_sample_s += 1.0;
            let cpu_pct = self.cpu.as_mut().map(|c| c.sample()).unwrap_or(0.0);
            let (pws, ws) = match metrics::mem_sample() {
                Ok(m) => (mib(m.private_ws), mib(m.working_set)),
                Err(_) => (0.0, 0.0),
            };
            self.peak_ws_mb = self.peak_ws_mb.max(pws);
            self.samples.push(Sample {
                t_live_s: t_live,
                private_ws_mb: pws,
                working_set_mb: ws,
                cpu_pct,
                gpu_local_mb: metrics::gpu_local_usage_bytes().map(mib),
            });
            self.overlay_p50 = self.present_hist.percentile_ms(50.0);
            for t in &mut self.tiles {
                let secs = (now - t.fps_mark.1).as_secs_f64();
                if secs > 0.0 {
                    t.fps = (t.presented - t.fps_mark.0) as f64 / secs;
                }
                t.fps_mark = (t.presented, now);
            }
        }
        if t_live >= self.args.duration_s as f64 {
            return Some(None);
        }
        None
    }

    fn build_report(&self, error: Option<String>, now: Instant) -> RunReport {
        let live_secs = self.live_at.map(|l| (now - l).as_secs_f64());
        let now_ms = metrics::ms_since_process_creation();
        let tiles = self
            .tiles
            .iter()
            .map(|t| {
                let s = &t.h.stats;
                let info = t.h.info.get();
                TileReport {
                    source: t.h.source_label.clone(),
                    codec: info.map(|i| i.codec.as_str().to_string()),
                    width: info.map(|i| i.width),
                    height: info.map(|i| i.height),
                    decode_used: t.h.path_used.get().copied(),
                    time_to_first_frame_ms: s
                        .first_frame_at
                        .get()
                        .map(|f| now_ms.saturating_sub((now - *f).as_millis() as u64)),
                    frames_presented: t.presented,
                    frames_decoded: s.frames_decoded.load(Relaxed),
                    frames_dropped_slot: s.frames_dropped_slot.load(Relaxed),
                    frames_dropped_nobuf: s.frames_dropped_nobuf.load(Relaxed),
                    aus_skipped: s.aus_skipped.load(Relaxed),
                    decode_errors: s.decode_errors.load(Relaxed),
                    fps_live: match live_secs {
                        Some(secs) if secs > 0.0 => {
                            (t.presented - t.presented_at_live) as f64 / secs
                        }
                        _ => 0.0,
                    },
                    error: t.h.error.lock().unwrap().clone(),
                }
            })
            .collect();
        let at = |t| sample_near(&self.samples, t);
        let cores = metrics::logical_cores();
        let window: Vec<f64> = self
            .samples
            .iter()
            .filter(|s| (30.0..=60.0).contains(&s.t_live_s))
            .map(|s| s.cpu_pct)
            .collect();
        let copy_ns = match (self.copy_mark_30, self.copy_mark_60) {
            (Some(a), Some(b)) => Some(b.saturating_sub(a) as f64),
            _ => None,
        };
        let copy_core_pct = copy_ns.map(|ns| ns / 30e9 * 100.0);
        RunReport {
            schema: SCHEMA,
            label: self.args.label.clone(),
            decode_requested: match self.args.mode {
                DecodeMode::Hw => "hw".into(),
                DecodeMode::Cpu => "cpu".into(),
            },
            knobs: self.args.knobs,
            adapter: self.adapter.clone(),
            logical_cores: cores,
            tiles,
            samples: self.samples.clone(),
            time_to_first_window_ms: self.first_window_ms.unwrap_or(0),
            time_to_live_ms: self.time_to_live_ms,
            private_ws_mb_at_60s: at(60.0).map(|s| s.private_ws_mb),
            private_ws_growth_mb_30_60: at(60.0)
                .zip(at(30.0))
                .map(|(b, a)| b.private_ws_mb - a.private_ws_mb),
            peak_private_ws_mb: self.peak_ws_mb,
            cpu_pct_30_60: (!window.is_empty())
                .then(|| window.iter().sum::<f64>() / window.len() as f64),
            copy_cpu_pct: copy_core_pct.map(|p| p / cores as f64),
            copy_core_pct,
            gpu_local_mb_at_60s: at(60.0).and_then(|s| s.gpu_local_mb),
            latency_present_ms: LatencyMs::from_hist(&self.present_hist),
            latency_decode_ms: LatencyMs::from_hist(&self.decode_hist),
            error,
        }
    }

    fn finish(&mut self, ctx: &egui::Context, error: Option<String>, now: Instant) {
        self.done = true;
        let report = self.build_report(error, now);
        match report.write_json(&self.args.report) {
            Ok(()) => *self.slot.lock().unwrap() = Some(report),
            Err(e) => eprintln!("error: report not written: {e:#}"),
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for S1App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_window_ms.is_none() {
            self.first_window_ms = Some(metrics::ms_since_process_creation());
        }
        if self.done {
            return;
        }
        let now = Instant::now();
        for i in 0..self.tiles.len() {
            let Some(f) = self.tiles[i].h.slot.take() else {
                continue;
            };
            if let Err(e) = self.upload(i, &f, frame) {
                let mut g = self.tiles[i].h.error.lock().unwrap();
                g.get_or_insert_with(|| format!("present: {e:#}"));
                continue;
            }
            self.tiles[i].presented += 1;
            if self.live_at.is_some() {
                let presented_at = Instant::now();
                self.present_hist.record(presented_at - f.recv_at);
                self.decode_hist
                    .record(f.decoded_at.saturating_duration_since(f.recv_at));
            }
            // `f` drops here and returns its buffer to the pool.
        }
        if let Some(end) = self.tick(now) {
            self.finish(&ctx, end, now);
            return;
        }

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, egui::Color32::BLACK);
        let tw = full.width() / 2.0;
        let th =
            (tw * self.args.tile.height as f32 / self.args.tile.width as f32).min(full.height());
        for (i, t) in self.tiles.iter().enumerate() {
            let rect = egui::Rect::from_min_size(
                full.min + egui::vec2(tw * i as f32, 0.0),
                egui::vec2(tw, th),
            );
            let id = t.tex.map(|(_, id)| id);
            #[cfg(feature = "wgpu-compare")]
            let id = id.or_else(|| t.managed.as_ref().map(|m| m.id()));
            if let Some(id) = id {
                egui::Image::new(egui::load::SizedTexture::new(id, rect.size())).paint_at(ui, rect);
            }
            let codec = t.h.info.get().map(|i| i.codec.as_str()).unwrap_or("-");
            let path = match t.h.path_used.get() {
                Some(p) => format!("{p:?}").to_lowercase(),
                None => "-".into(),
            };
            let p50 = self
                .overlay_p50
                .map(|v| format!("{v:.0} ms"))
                .unwrap_or_else(|| "-".into());
            let text = format!(
                "{}  {codec}  {path}  {:.1} fps  p50 {p50}",
                t.h.source_label, t.fps
            );
            ui.painter().text(
                rect.left_top() + egui::vec2(8.0, 8.0),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(16.0),
                egui::Color32::WHITE,
            );
        }
        // Keep the timeline moving even if no frame arrives.
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

/// Runs one measured configuration. Blocks until the window closes.
pub fn run_ui(args: RunArgs) -> Result<RunReport> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let slot: ReportSlot = Arc::new(Mutex::new(None));
    #[cfg(feature = "wgpu-compare")]
    let renderer = if args.wgpu {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    };
    #[cfg(not(feature = "wgpu-compare"))]
    let renderer = eframe::Renderer::Glow;
    let options = eframe::NativeOptions {
        renderer,
        // vsync stays on (glow_options default). No window state on disk, no system font scan.
        persist_window: false,
        system_font_fallback: false,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1920.0, 600.0])
            .with_title("CamDeck S1"),
        ..Default::default()
    };
    let (handle, app_slot) = (rt.handle().clone(), slot.clone());
    let result = eframe::run_native(
        "CamDeck S1",
        options,
        Box::new(move |cc| Ok(Box::new(S1App::new(cc, args, handle, app_slot)))),
    );
    rt.shutdown_background();
    result.map_err(|e| anyhow!("eframe: {e}"))?;
    slot.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow!("window closed before the report was written"))
}
