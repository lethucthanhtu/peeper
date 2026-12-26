use super::*;

/// User + kernel CPU time of this process in milliseconds.
fn process_cpu_ms() -> f64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: the pseudo-handle is always valid for this process; all four pointers
    // reference live, writable FILETIME locals.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .unwrap();
    let t = |f: windows::Win32::Foundation::FILETIME| {
        (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
    };
    (t(kernel) + t(user)) as f64 / 10_000.0
}

/// The 4-tile measurement from ADR-0025: four synthetic 1280x720 cameras offered at 25 fps
/// for 20 s with the default limits (2 fps each, 8 fps budget) and the real model. Run with
/// `cargo test -p camdeck-app --release -- --ignored four_tile --nocapture`; set
/// `CAMDECK_BENCH_DEVICE=gpu` to measure Windows ML instead of the CPU. The private working
/// set counts system memory only, not the GPU's own (dedicated) memory.
#[test]
#[ignore = "needs the model file and takes 20 s"]
fn four_tile_cpu_and_memory() {
    if model::find().is_none() {
        eprintln!("skipped: {} not found", model::MODEL_FILE);
        return;
    }
    let ws_before = crate::perf::win::private_working_set().unwrap_or(0);
    let pool = BufPool::new(16);
    let device = match std::env::var("CAMDECK_BENCH_DEVICE").as_deref() {
        Ok("gpu") => DetectDevice::Gpu,
        Ok("auto") => DetectDevice::Auto,
        _ => DetectDevice::Cpu,
    };
    let mut d = Detector::spawn(file_loader(device, None)).unwrap();
    let limits = Limits::from(&DetectionConfig::default());
    let ids: Vec<DeviceId> = (0..4).map(|i| DeviceId::new(format!("tile{i}"))).collect();
    let (w, h) = (1280, 720);
    let mk = |shade: u8| {
        let (mut v, stride) = testutil::solid(w, h, [shade, shade, shade]);
        let x = usize::from(shade) * 3 % (w - 200);
        testutil::fill(&mut v, stride, (x, 200, x + 160, 520), [200, 180, 160]);
        let mut data = pool.get(v.len());
        data.copy_from_slice(&v);
        DecodedFrame {
            seq: 0,
            width: w as u32,
            height: h as u32,
            stride: stride as u32,
            crop: camdeck_core::frame::CropRect::FULL,
            data,
        }
    };
    d.offer(&ids[0], mk(1), DetectMode::Objects, 0.5, &limits, 0.0);
    while d.model_state() == ModelState::Idle || d.stats().analysed == 0 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let warm = d.stats();
    let cpu0 = process_cpu_ms();
    let t0 = Instant::now();
    let mut offered = 0u32;
    let mut tick = 0u32;
    let mut per_tile: HashMap<DeviceId, u32> = HashMap::new();
    while t0.elapsed() < Duration::from_secs(20) {
        let now = 10.0 + t0.elapsed().as_secs_f64();
        for id in &ids {
            if d.offer(
                id,
                mk((tick % 250) as u8),
                DetectMode::Objects,
                0.5,
                &limits,
                now,
            ) {
                offered += 1;
            }
        }
        tick += 1;
        for o in d.take() {
            *per_tile.entry(o.id).or_default() += 1;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let wall = t0.elapsed().as_secs_f64() * 1000.0;
    let cpu = process_cpu_ms() - cpu0;
    let s = d.stats();
    let ws = crate::perf::win::private_working_set().unwrap_or(0);
    eprintln!(
        "device {device:?} -> {:?}; 4 tiles, 20 s: queued {offered}, analysed {}, dropped {}, mean {:.1} ms/frame, \
         process CPU {:.2} cores (incl. synthetic frames), private WS {:.1} MiB (+{:.1} MiB)",
        d.backend(),
        s.analysed - warm.analysed,
        s.dropped,
        s.mean_ms,
        cpu / wall,
        ws as f64 / 1_048_576.0,
        (ws.saturating_sub(ws_before)) as f64 / 1_048_576.0,
    );
    let mut counts: Vec<u32> = ids
        .iter()
        .map(|id| per_tile.get(id).copied().unwrap_or(0))
        .collect();
    eprintln!("per tile: {counts:?}");
    assert_eq!(d.model_state(), ModelState::Ready);
    counts.sort_unstable();
    assert!(counts[0] > 0, "{counts:?}");
    assert!(f64::from(offered) <= 8.0 * 20.0 + 8.0, "{offered}");
}
