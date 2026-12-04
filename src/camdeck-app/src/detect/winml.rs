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
use windows::core::{HSTRING, Interface as _};

use super::model::{INPUT, Infer};

/// YOLOX on the GPU. Holds the Windows ML session; `run` blocks until the GPU is done.
pub struct WinMlModel {
    session: LearningModelSession,
    input: HSTRING,
    output: HSTRING,
}

impl WinMlModel {
    /// Loads the model on the high-performance DirectX adapter. Fails when Windows ML or a
    /// DirectX 12 adapter is missing, or the model uses something it cannot run.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let model = LearningModel::LoadFromFilePath(&HSTRING::from(abs.as_os_str()))
            .context("Windows ML could not load the model")?;
        let input = model.InputFeatures()?.GetAt(0)?.Name()?;
        let output = model.OutputFeatures()?.GetAt(0)?.Name()?;
        let device = LearningModelDevice::Create(LearningModelDeviceKind::DirectXHighPerformance)
            .context("no DirectX device")?;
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
    use std::time::Instant;

    use camdeck_config::model::DetectDevice;

    use super::*;
    use crate::detect::backend::{Backend, TOLERANCE, check_input, choose, error_kind, max_diff};
    use crate::detect::model::{TractModel, find_or_skip};

    /// Loads both engines, or says why it cannot: no model file, or no Windows ML / GPU here
    /// (a CI runner or a VM). `CAMDECK_REQUIRE_MODEL=1` turns the missing file into a failure.
    fn both() -> Option<(TractModel, WinMlModel)> {
        let path = find_or_skip()?;
        let tract = TractModel::load(&path).unwrap();
        match WinMlModel::load(&path) {
            Ok(gpu) => Some((tract, gpu)),
            Err(e) => {
                println!(
                    "SKIPPED: Windows ML is not available here ({})",
                    error_kind(&e)
                );
                None
            }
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
        let Some((tract, gpu)) = both() else { return };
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
