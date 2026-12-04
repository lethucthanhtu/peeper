//! The object model on the GPU through Windows ML (ADR-0030).
//!
//! Windows ML ships with Windows 10 1809+ (`Windows.AI.MachineLearning`, no DLL to bundle) and
//! runs ONNX on the GPU through DirectML. This is the same model file tract runs on the CPU.

use std::path::Path;

use anyhow::Context as _;
use windows::AI::MachineLearning::{
    LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind,
    LearningModelSession, TensorFloat,
};
use windows::Devices::Display::Core::DisplayAdapter;
use windows::core::{HSTRING, Interface as _};

use super::model::{INPUT, Infer};

/// PCI vendor id of Microsoft. Only Microsoft's own software adapters carry it: the WARP
/// rasteriser and the Basic Render Driver (also what a VM without GPU passthrough shows).
const MICROSOFT_VENDOR: u32 = 0x1414;

/// Whether an adapter with this PCI vendor id is a software renderer.
fn is_software_vendor(vendor: u32) -> bool {
    vendor == MICROSOFT_VENDOR
}

/// Whether the DirectX device Windows ML picked is a software adapter. Failing to find out
/// counts as "no": the speed check of Auto still catches a slow adapter.
fn is_software(device: &LearningModelDevice) -> bool {
    device
        .AdapterId()
        .and_then(DisplayAdapter::FromId)
        .and_then(|a| a.PciVendorId())
        .is_ok_and(is_software_vendor)
}

/// YOLOX on the GPU. Holds the Windows ML session; `run` blocks until the GPU is done.
pub struct WinMlModel {
    session: LearningModelSession,
    input: HSTRING,
    output: HSTRING,
}

impl WinMlModel {
    /// Loads the model on the high-performance DirectX adapter. Fails when Windows ML or a
    /// DirectX 12 adapter is missing, or the model uses something it cannot run. With
    /// `reject_software`, a software adapter (WARP) is an error too: it works but is slower
    /// than the CPU path, so Auto does not want it.
    pub fn load(path: &Path, reject_software: bool) -> anyhow::Result<Self> {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let model = LearningModel::LoadFromFilePath(&HSTRING::from(abs.as_os_str()))
            .context("Windows ML could not load the model")?;
        let input = model.InputFeatures()?.GetAt(0)?.Name()?;
        let output = model.OutputFeatures()?.GetAt(0)?.Name()?;
        let device = LearningModelDevice::Create(LearningModelDeviceKind::DirectXHighPerformance)
            .context("no DirectX device")?;
        if reject_software && is_software(&device) {
            anyhow::bail!("the DirectX adapter is a software renderer");
        }
        let session = LearningModelSession::CreateFromModelOnDevice(&model, &device)
            .context("Windows ML could not create a session")?;
        Ok(Self {
            session,
            input,
            output,
        })
    }
}

impl Infer for WinMlModel {
    fn run(&mut self, input: &[f32]) -> anyhow::Result<Vec<f32>> {
        let shape = [1, 3, INPUT as i64, INPUT as i64];
        let tensor = TensorFloat::CreateFromShapeArrayAndDataArray(&shape, input)?;
        let binding = LearningModelBinding::CreateFromSession(&self.session)?;
        binding.Bind(&self.input, &tensor)?;
        let result = self.session.Evaluate(&binding, &HSTRING::new())?;
        let out: TensorFloat = result.Outputs()?.Lookup(&self.output)?.cast()?;
        let view = out.GetAsVectorView()?;
        let mut data = vec![0.0f32; view.Size()? as usize];
        let n = view.GetMany(0, &mut data)?;
        data.truncate(n as usize);
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use camdeck_config::model::DetectDevice;

    use super::*;
    use crate::detect::backend::{
        Backend, TOLERANCE, check_input, choose, error_kind, gpu_is_faster, max_diff,
    };
    use crate::detect::model::{TractModel, find_or_skip};

    /// Loads both engines and runs the GPU once, or says why it cannot: no model file, or no
    /// Windows ML / GPU here, or a GPU that loads but cannot evaluate (a CI runner or a VM with
    /// a software adapter). `CAMDECK_REQUIRE_MODEL=1` turns the missing file into a failure.
    fn both() -> Option<(TractModel, WinMlModel)> {
        let path = find_or_skip()?;
        let tract = TractModel::load(&path).unwrap();
        let mut gpu = match WinMlModel::load(&path, false) {
            Ok(gpu) => gpu,
            Err(e) => {
                println!(
                    "SKIPPED: Windows ML is not available here ({})",
                    error_kind(&e)
                );
                return None;
            }
        };
        // Loading can work where evaluating does not, so one real inference decides.
        if let Err(e) = gpu.run(&check_input()) {
            println!(
                "SKIPPED: Windows ML loads but cannot evaluate here ({})",
                error_kind(&e)
            );
            return None;
        }
        Some((tract, gpu))
    }

    /// Median of five warm runs.
    fn median(m: &mut dyn Infer) -> Duration {
        let input = check_input();
        m.run(&input).unwrap();
        let mut t: Vec<Duration> = (0..5)
            .map(|_| {
                let at = Instant::now();
                m.run(&input).unwrap();
                at.elapsed()
            })
            .collect();
        t.sort();
        t[2]
    }

    #[test]
    fn only_microsofts_own_adapters_count_as_software() {
        assert!(is_software_vendor(0x1414), "WARP / Basic Render Driver");
        for vendor in [0x10DE, 0x1002, 0x8086, 0x5143] {
            assert!(!is_software_vendor(vendor), "{vendor:#x} is real hardware");
        }
    }

    /// The real GPU agrees with tract on a picture-like input, within the self-check tolerance.
    #[test]
    fn the_gpu_agrees_with_the_cpu_when_both_are_available() {
        let Some((mut tract, mut gpu)) = both() else {
            return;
        };
        let input = check_input();
        let a = tract.run(&input).unwrap();
        let b = gpu.run(&input).unwrap();
        assert_eq!(a.len(), b.len());
        let diff = max_diff(&b, &a);
        assert!(diff <= TOLERANCE, "GPU and CPU differ by {diff}");
    }

    /// The path the app takes: `choose` in Auto picks the GPU here and it keeps working.
    #[test]
    fn auto_picks_the_gpu_when_it_works_and_it_keeps_detecting() {
        let Some((mut tract, mut gpu)) = both() else {
            return;
        };
        // Auto keeps a CPU that the GPU does not clearly beat, so the GPU is only expected where
        // it is faster.
        let (g, c) = (median(&mut gpu), median(&mut tract));
        if !gpu_is_faster(g, c) {
            println!("SKIPPED: the GPU ({g:?}) is not clearly faster than the CPU ({c:?}) here");
            return;
        }
        let mut e = choose(DetectDevice::Auto, Box::new(tract), || {
            Ok(Box::new(gpu) as Box<dyn Infer>)
        });
        assert_eq!(e.backend(), Backend::Gpu);
        assert!(e.run(&check_input()).is_ok());
        assert_eq!(e.backend(), Backend::Gpu);
    }

    #[test]
    #[ignore = "benchmark: prints the tract/Windows ML latencies; needs the model and a GPU"]
    fn bench_against_tract() {
        let Some((mut tract, mut gpu)) = both() else {
            return;
        };
        let input = check_input();
        let time = |m: &mut dyn Infer| {
            for _ in 0..5 {
                m.run(&input).unwrap();
            }
            let mut ms: Vec<f64> = (0..40)
                .map(|_| {
                    let t = Instant::now();
                    m.run(&input).unwrap();
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            (ms[0], ms[ms.len() / 2])
        };
        let (tmin, tmed) = time(&mut tract);
        let (gmin, gmed) = time(&mut gpu);
        eprintln!("tract  min {tmin:.1} ms  median {tmed:.1} ms");
        eprintln!("winml  min {gmin:.1} ms  median {gmed:.1} ms");
    }
}
