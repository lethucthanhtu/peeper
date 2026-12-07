//! Where the object model runs: the GPU through Windows ML, or the CPU through tract (ADR-0030).
//!
//! [`choose`] builds an [`Engine`] from the user's [`DetectDevice`]. The engine always keeps the
//! CPU model next to a GPU one, so a GPU that fails while detecting costs one frame, not the
//! feature: the engine switches to the CPU once, logs the kind of the error and carries on.

use std::time::{Duration, Instant};

use camdeck_config::model::DetectDevice;

use super::model::{INPUT, Infer};
use super::yolox;

/// Which engine produced the results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Cpu,
    /// Windows ML on DirectML.
    Gpu,
}

/// How far a GPU output value may be from the CPU's in the self-check: absolute for values near
/// zero, relative for large ones (boxes are in model pixels, scores in `0..=1`).
pub const TOLERANCE: f32 = 0.05;

/// In Auto the GPU must take less than this share of the CPU's time for one frame, or the CPU
/// stays: a slow adapter (software rendering, an old iGPU) is no gain and costs power.
pub const GPU_MAX_RATIO: f64 = 0.8;

/// Whether a warm GPU run is clearly faster than a warm CPU run on the same input.
pub fn gpu_is_faster(gpu: Duration, cpu: Duration) -> bool {
    gpu.as_secs_f64() < cpu.as_secs_f64() * GPU_MAX_RATIO
}

/// The CPU engine, plus the GPU one when it is in use.
pub struct Engine {
    active: Box<dyn Infer>,
    backend: Backend,
    /// The CPU model to fall back to; present exactly while the GPU one is active.
    cpu: Option<Box<dyn Infer>>,
}

impl Engine {
    /// Runs on the CPU only.
    pub fn cpu(model: Box<dyn Infer>) -> Self {
        Engine {
            active: model,
            backend: Backend::Cpu,
            cpu: None,
        }
    }

    fn gpu(gpu: Box<dyn Infer>, cpu: Box<dyn Infer>) -> Self {
        Engine {
            active: gpu,
            backend: Backend::Gpu,
            cpu: Some(cpu),
        }
    }
}

/// A short description of an error that is safe to log: the HRESULT of a Windows error, nothing
/// else. The message text can carry paths or adapter names.
pub fn error_kind(e: &anyhow::Error) -> String {
    match e.downcast_ref::<windows::core::Error>() {
        Some(w) => format!("hresult {:#010x}", w.code().0 as u32),
        None => "other".to_owned(),
    }
}

/// An output a healthy model can produce: the right length and finite numbers.
fn sane(out: &[f32]) -> bool {
    out.len() == yolox::cells(INPUT) * yolox::CELL && out.iter().all(|v| v.is_finite())
}

impl Infer for Engine {
    fn run(&mut self, input: &[f32]) -> anyhow::Result<Vec<f32>> {
        if self.backend == Backend::Cpu {
            return self.active.run(input);
        }
        let failed = match self.active.run(input) {
            Ok(out) if sane(&out) => return Ok(out),
            Ok(_) => "unusable output".to_owned(),
            Err(e) => error_kind(&e),
        };
        let Some(cpu) = self.cpu.take() else {
            anyhow::bail!("the GPU failed and there is no CPU model");
        };
        tracing::warn!(kind = %failed, "GPU detection failed; continuing on the CPU");
        self.active = cpu;
        self.backend = Backend::Cpu;
        self.active.run(input)
    }

    fn backend(&self) -> Backend {
        self.backend
    }
}

/// A fixed picture-like input for the self-check: a gradient with two blocks and some noise.
pub fn check_input() -> Vec<f32> {
    let plane = INPUT * INPUT;
    let mut v = vec![0.0f32; 3 * plane];
    let mut seed = 12345u32;
    for c in 0..3 {
        for y in 0..INPUT {
            for x in 0..INPUT {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 24) as f32 / 255.0 * 20.0;
                let mut p = 60.0 + (x + y + 40 * c) as f32 / (2 * INPUT) as f32 * 120.0 + noise;
                if (100..220).contains(&x) && (80..300).contains(&y) {
                    p = 200.0 - 30.0 * c as f32;
                }
                if (260..380).contains(&x) && (200..330).contains(&y) {
                    p = 30.0 + 50.0 * c as f32;
                }
                v[c * plane + y * INPUT + x] = p;
            }
        }
    }
    v
}

/// The largest scaled difference between two outputs: `|a - b| / (1 + |b|)`; NaN if any is NaN.
pub fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs() / (1.0 + y.abs()))
        .fold(0.0, |m, d| if d.is_nan() || d > m { d } else { m })
}

/// Runs the check input through the GPU model and, when `compare` is set, the CPU model too.
/// `Err` carries the reason, for the log.
fn self_check(gpu: &mut dyn Infer, cpu: &mut dyn Infer, compare: bool) -> Result<(), String> {
    let input = check_input();
    let out = gpu.run(&input).map_err(|e| error_kind(&e))?;
    if !sane(&out) {
        return Err("unusable output".to_owned());
    }
    if compare {
        let reference = cpu.run(&input).map_err(|e| error_kind(&e))?;
        let diff = max_diff(&out, &reference);
        if diff.is_nan() || diff > TOLERANCE {
            return Err(format!("output differs from the CPU by {diff:.3}"));
        }
    }
    Ok(())
}

/// Times one run of each model on the check input, after the self-check has warmed both up.
/// `None` when either run fails.
fn time_both(gpu: &mut dyn Infer, cpu: &mut dyn Infer) -> Option<(Duration, Duration)> {
    let input = check_input();
    let time = |m: &mut dyn Infer| {
        let t = Instant::now();
        m.run(&input).ok().map(|_| t.elapsed())
    };
    let g = time(gpu)?;
    let c = time(cpu)?;
    Some((g, c))
}

/// Picks the engine for `device`. `gpu` builds the GPU model and is not called for
/// [`DetectDevice::Cpu`]. Auto checks the GPU output against the CPU's and keeps the CPU unless
/// the GPU is clearly faster ([`gpu_is_faster`]); Gpu only checks that the output is usable.
/// Either way, a GPU that fails to load or to pass falls back to the CPU.
pub fn choose(
    device: DetectDevice,
    cpu: Box<dyn Infer>,
    gpu: impl FnOnce() -> anyhow::Result<Box<dyn Infer>>,
) -> Engine {
    if device == DetectDevice::Cpu {
        return Engine::cpu(cpu);
    }
    let mut cpu = cpu;
    let mut g = match gpu() {
        Ok(g) => g,
        Err(e) => {
            let kind = error_kind(&e);
            if device == DetectDevice::Auto {
                tracing::info!(%kind, "no GPU for detection; using the CPU");
            } else {
                tracing::warn!(%kind, "GPU detection unavailable; using the CPU");
            }
            return Engine::cpu(cpu);
        }
    };
    let auto = device == DetectDevice::Auto;
    if let Err(why) = self_check(g.as_mut(), cpu.as_mut(), auto) {
        tracing::warn!(%why, "GPU detection failed its self-check; using the CPU");
        return Engine::cpu(cpu);
    }
    if auto {
        let Some((gpu_t, cpu_t)) = time_both(g.as_mut(), cpu.as_mut()) else {
            tracing::warn!("GPU detection failed its timing run; using the CPU");
            return Engine::cpu(cpu);
        };
        let faster = gpu_is_faster(gpu_t, cpu_t);
        tracing::info!(
            gpu_ms = gpu_t.as_secs_f64() * 1000.0,
            cpu_ms = cpu_t.as_secs_f64() * 1000.0,
            faster,
            "GPU against CPU speed"
        );
        if !faster {
            return Engine::cpu(cpu);
        }
    }
    Engine::gpu(g, cpu)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const LEN: usize = 3549 * 85;

    /// Returns `value` everywhere after `delay`, or fails; counts its calls.
    struct Fake {
        value: f32,
        fail: bool,
        delay: Duration,
        calls: Arc<AtomicUsize>,
    }

    impl Fake {
        fn ok(value: f32) -> (Box<dyn Infer>, Arc<AtomicUsize>) {
            Fake::slow(value, 0)
        }

        /// Takes `ms` milliseconds per run: a CPU the GPU can be measured against.
        fn slow(value: f32, ms: u64) -> (Box<dyn Infer>, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let f = Fake {
                value,
                fail: false,
                delay: Duration::from_millis(ms),
                calls: Arc::clone(&calls),
            };
            (Box::new(f), calls)
        }

        fn failing() -> Box<dyn Infer> {
            Box::new(Fake {
                value: 0.0,
                fail: true,
                delay: Duration::ZERO,
                calls: Arc::default(),
            })
        }
    }

    impl Infer for Fake {
        fn run(&mut self, _: &[f32]) -> anyhow::Result<Vec<f32>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(self.delay);
            anyhow::ensure!(!self.fail, "device removed");
            Ok(vec![self.value; LEN])
        }
    }

    /// A GPU that works for `ok` runs and then fails.
    struct Dying {
        ok: usize,
    }

    impl Infer for Dying {
        fn run(&mut self, _: &[f32]) -> anyhow::Result<Vec<f32>> {
            if self.ok == 0 {
                anyhow::bail!("device lost");
            }
            self.ok -= 1;
            Ok(vec![0.5; LEN])
        }
    }

    fn input() -> Vec<f32> {
        vec![0.0; 3 * INPUT * INPUT]
    }

    #[test]
    fn the_input_length_matches_the_constants_used_here() {
        assert_eq!(yolox::cells(INPUT) * yolox::CELL, LEN);
        assert_eq!(check_input().len(), 3 * INPUT * INPUT);
    }

    #[test]
    fn cpu_never_builds_the_gpu_model() {
        let (cpu, _) = Fake::ok(0.5);
        let e = choose(DetectDevice::Cpu, cpu, || panic!("GPU must not be touched"));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn auto_uses_a_gpu_that_agrees_with_the_cpu_and_is_faster() {
        let (cpu, _) = Fake::slow(0.5, 40);
        let (gpu, _) = Fake::ok(0.51);
        let mut e = choose(DetectDevice::Auto, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Gpu);
        assert!(e.run(&input()).is_ok());
        assert_eq!(e.backend(), Backend::Gpu);
    }

    #[test]
    fn auto_keeps_the_cpu_when_the_gpu_is_not_clearly_faster() {
        // As fast as the CPU: no gain. Checked on the rule itself, because two equal real
        // sleeps can differ by a whole timer tick on a busy Windows runner.
        let same = Duration::from_millis(20);
        assert!(!gpu_is_faster(same, same));
        // Slower than the CPU: a software adapter.
        let (cpu, _) = Fake::ok(0.5);
        let (gpu, _) = Fake::slow(0.5, 20);
        let e = choose(DetectDevice::Auto, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn auto_times_one_warm_run_of_each_after_the_self_check() {
        let (cpu, cpu_calls) = Fake::slow(0.5, 40);
        let (gpu, gpu_calls) = Fake::ok(0.5);
        choose(DetectDevice::Auto, cpu, || Ok(gpu));
        // The self-check run, then the timed one: the same input, both warm.
        assert_eq!(gpu_calls.load(Ordering::Relaxed), 2);
        assert_eq!(cpu_calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn auto_falls_back_when_a_timing_run_fails() {
        // Fine for the self-check run, then fails.
        let (cpu, _) = Fake::slow(0.5, 40);
        let e = choose(DetectDevice::Auto, cpu, || Ok(Box::new(Dying { ok: 1 })));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn gpu_mode_forces_the_gpu_even_when_it_is_slower() {
        let (cpu, cpu_calls) = Fake::ok(0.5);
        let (gpu, _) = Fake::slow(0.5, 20);
        let e = choose(DetectDevice::Gpu, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Gpu);
        assert_eq!(
            cpu_calls.load(Ordering::Relaxed),
            0,
            "no timing in Gpu mode"
        );
    }

    #[test]
    fn the_gpu_must_take_under_four_fifths_of_the_cpu_time() {
        let ms = Duration::from_millis;
        assert!(gpu_is_faster(ms(5), ms(34)));
        assert!(gpu_is_faster(ms(79), ms(100)));
        assert!(!gpu_is_faster(ms(81), ms(100)));
        assert!(!gpu_is_faster(ms(100), ms(100)));
        assert!(!gpu_is_faster(ms(120), ms(100)));
        assert!(!gpu_is_faster(ms(1), Duration::ZERO));
    }

    #[test]
    fn auto_falls_back_when_the_gpu_cannot_start() {
        let (cpu, _) = Fake::ok(0.5);
        let e = choose(DetectDevice::Auto, cpu, || anyhow::bail!("no adapter"));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn auto_falls_back_when_the_self_check_fails() {
        // The GPU errors on the check input.
        let (cpu, _) = Fake::ok(0.5);
        let e = choose(DetectDevice::Auto, cpu, || Ok(Fake::failing()));
        assert_eq!(e.backend(), Backend::Cpu);
        // The GPU answers, but not what the CPU answers.
        let (cpu, _) = Fake::ok(0.5);
        let (gpu, _) = Fake::ok(9.0);
        let e = choose(DetectDevice::Auto, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Cpu);
        // The GPU answers with garbage.
        let (cpu, _) = Fake::ok(0.5);
        let (gpu, _) = Fake::ok(f32::NAN);
        let e = choose(DetectDevice::Auto, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn auto_compares_with_the_cpu_but_gpu_only_needs_usable_output() {
        let (cpu, cpu_calls) = Fake::ok(0.5);
        let (gpu, _) = Fake::ok(9.0);
        let e = choose(DetectDevice::Gpu, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Gpu, "Gpu skips the comparison");
        assert_eq!(cpu_calls.load(Ordering::Relaxed), 0);
        // Still falls back when the GPU cannot start or returns garbage.
        let (cpu, _) = Fake::ok(0.5);
        let e = choose(DetectDevice::Gpu, cpu, || anyhow::bail!("no adapter"));
        assert_eq!(e.backend(), Backend::Cpu);
        let (cpu, _) = Fake::ok(0.5);
        let (gpu, _) = Fake::ok(f32::INFINITY);
        let e = choose(DetectDevice::Gpu, cpu, || Ok(gpu));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn a_gpu_that_fails_while_detecting_falls_back_to_the_cpu_once() {
        let (cpu, cpu_calls) = Fake::ok(0.5);
        // The check run and one frame succeed, the next frame fails.
        let mut e = choose(DetectDevice::Gpu, cpu, || Ok(Box::new(Dying { ok: 2 })));
        assert_eq!(e.backend(), Backend::Gpu);
        assert!(e.run(&input()).is_ok());
        assert_eq!(e.backend(), Backend::Gpu);
        // This frame fails on the GPU and is answered by the CPU within the same call.
        let out = e.run(&input()).unwrap();
        assert_eq!(out.len(), LEN);
        assert_eq!(e.backend(), Backend::Cpu);
        assert_eq!(cpu_calls.load(Ordering::Relaxed), 1);
        // It stays on the CPU and keeps detecting.
        assert!(e.run(&input()).is_ok());
        assert_eq!(e.backend(), Backend::Cpu);
        assert_eq!(cpu_calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn unusable_gpu_output_while_detecting_also_falls_back() {
        struct Garbage(usize);
        impl Infer for Garbage {
            fn run(&mut self, _: &[f32]) -> anyhow::Result<Vec<f32>> {
                self.0 += 1;
                // Fine for the self-check run, then NaN.
                Ok(vec![if self.0 == 1 { 0.5 } else { f32::NAN }; LEN])
            }
        }
        let (cpu, _) = Fake::ok(0.5);
        let mut e = choose(DetectDevice::Gpu, cpu, || Ok(Box::new(Garbage(0))));
        assert_eq!(e.backend(), Backend::Gpu);
        let out = e.run(&input()).unwrap();
        assert!(out.iter().all(|v| v.is_finite()));
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn a_cpu_failure_is_an_error_not_a_fallback() {
        let mut e = Engine::cpu(Fake::failing());
        assert!(e.run(&input()).is_err());
        assert_eq!(e.backend(), Backend::Cpu);
    }

    #[test]
    fn only_the_hresult_of_an_error_is_named() {
        let w = anyhow::Error::from(windows::core::Error::from(windows::core::HRESULT(
            0x887A_0005_u32 as i32,
        )))
        .context("C:\\secret\\path.onnx");
        assert_eq!(error_kind(&w), "hresult 0x887a0005");
        assert_eq!(error_kind(&anyhow::anyhow!("C:\\secret")), "other");
    }

    #[test]
    fn the_diff_is_scaled_so_large_boxes_are_not_over_strict() {
        assert!(max_diff(&[400.0], &[400.5]) < 0.01);
        assert!(max_diff(&[0.9], &[0.1]) > 0.3);
        assert!(max_diff(&[0.0, 1.0], &[0.0, f32::NAN]).is_nan());
    }
}
