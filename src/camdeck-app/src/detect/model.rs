//! The object detection model: where its file lives and how it runs (ADR-0025).
//!
//! The model is YOLOX-nano (Apache-2.0) exported to ONNX with a fixed `[1, 3, 416, 416]` input,
//! run on the CPU by tract, a pure-Rust inference engine: no DLL, no network, no TLS.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use tract_onnx::prelude::*;

/// Side of the square model input, in pixels.
pub const INPUT: usize = 416;
/// File name of the model, in the `models` folder next to `peeper.exe`.
pub const MODEL_FILE: &str = "yolox_nano.onnx";

/// Runs the model on one preprocessed `3 × INPUT × INPUT` tensor and returns the flat output.
/// A trait so the worker can be tested with a fake.
pub trait Infer: Send {
    fn run(&mut self, input: &[f32]) -> anyhow::Result<Vec<f32>>;

    /// What the model currently runs on; the CPU unless it says otherwise.
    fn backend(&self) -> super::backend::Backend {
        super::backend::Backend::Cpu
    }
}

/// Where to look for the model: `<exe dir>\models` first, then the developer tools folder.
pub fn candidates(exe_dir: Option<&Path>, tools_dir: Option<&Path>) -> Vec<PathBuf> {
    [exe_dir, tools_dir]
        .into_iter()
        .flatten()
        .map(|d| d.join("models").join(MODEL_FILE))
        .collect()
}

/// The first existing model file, if any.
pub fn find() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    let tools = std::env::var_os("CAMDECK_TOOLS")
        .filter(|t| !t.is_empty())
        .map(PathBuf::from);
    candidates(exe_dir, tools.as_deref())
        .into_iter()
        .find(|p| p.is_file())
}

/// For the tests that need the shipped model: its path, or `None` after printing
/// `SKIPPED: model not found`. A bare checkout and CI have no model, so that is not a failure
/// unless `CAMDECK_REQUIRE_MODEL` is set (the same convention as `CAMDECK_REQUIRE_HELPER`).
#[cfg(test)]
pub(crate) fn find_or_skip() -> Option<PathBuf> {
    let found = find();
    if found.is_none() {
        assert!(
            std::env::var_os("CAMDECK_REQUIRE_MODEL").is_none(),
            "CAMDECK_REQUIRE_MODEL is set but {MODEL_FILE} was not found"
        );
        println!("SKIPPED: model not found ({MODEL_FILE})");
    }
    found
}

/// YOLOX run by tract on the CPU, single-threaded.
pub struct TractModel {
    plan: Arc<TypedRunnableModel>,
}

impl TractModel {
    /// Loads and optimizes the model; takes about half a second.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let plan = tract_onnx::onnx()
            .model_for_path(path)
            .and_then(|m| m.with_input_fact(0, f32::fact([1, 3, INPUT, INPUT]).into()))
            .and_then(|m| m.into_optimized())
            .and_then(|m| m.into_runnable())
            .with_context(|| format!("loading {}", path.display()))?;
        Ok(Self { plan })
    }
}

impl Infer for TractModel {
    fn run(&mut self, input: &[f32]) -> anyhow::Result<Vec<f32>> {
        let tensor = Tensor::from_shape(&[1, 3, INPUT, INPUT], input)?;
        let out = self.plan.run(tvec!(tensor.into()))?;
        let first = out.first().context("model returned no output")?;
        Ok(first
            .to_plain_array_view::<f32>()?
            .iter()
            .copied()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_looked_up_next_to_the_exe_then_in_the_tools_folder() {
        let c = candidates(Some(Path::new("E:/app")), Some(Path::new("E:/tools")));
        assert_eq!(
            c,
            vec![
                PathBuf::from("E:/app/models/yolox_nano.onnx"),
                PathBuf::from("E:/tools/models/yolox_nano.onnx"),
            ]
        );
        assert_eq!(candidates(None, Some(Path::new("T"))).len(), 1);
        assert!(candidates(None, None).is_empty());
    }

    #[test]
    fn loading_a_missing_or_broken_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        assert!(TractModel::load(&dir.path().join("none.onnx")).is_err());
        let bad = dir.path().join("bad.onnx");
        std::fs::write(&bad, b"not a model").unwrap();
        assert!(TractModel::load(&bad).is_err());
    }

    /// Runs the shipped model when it is present (`fetch-tools.ps1` puts it in
    /// `%CAMDECK_TOOLS%\models`); prints `SKIPPED` otherwise so a bare checkout still passes.
    /// Run with `--no-capture` to see the skip; `CAMDECK_REQUIRE_MODEL=1` turns it into a failure.
    #[test]
    fn the_real_model_runs_on_a_synthetic_frame_when_present() {
        let Some(path) = find_or_skip() else {
            return;
        };
        let mut m = TractModel::load(&path).unwrap();
        let (v, stride) = crate::detect::testutil::solid(640, 360, [90, 120, 140]);
        let frame = crate::detect::Bgra {
            width: 640,
            height: 360,
            stride,
            data: &v,
        };
        let mut input = Vec::new();
        let lb = crate::detect::preprocess::letterbox(&frame, INPUT, &mut input).unwrap();
        let out = m.run(&input).unwrap();
        assert_eq!(
            out.len(),
            crate::detect::yolox::cells(INPUT) * crate::detect::yolox::CELL
        );
        assert!(out.iter().all(|v| v.is_finite()));
        // A flat grey picture holds no person, vehicle or animal.
        assert!(crate::detect::yolox::postprocess(&out, INPUT, &lb).is_empty());
    }
}
