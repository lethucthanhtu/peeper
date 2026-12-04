# ADR-0030: GPU object detection

- Status: accepted
- Date: 2026-12-04

## Context

ADR-0025 runs YOLOX-nano on the CPU through tract-onnx (78.6 ms median per frame, about half
a core for four cameras) and left a GPU backend as a follow-up. The owner wants detection on
the GPU when there is one, with no new DLLs, no installer growth and no new crates, and a
safe fall-back to the CPU so a driver problem never stops detection.

## Decision outcome

- **Runtime: Windows ML with DirectML.** `Windows.AI.MachineLearning` ships with Windows 10
  1809+ and runs the same `yolox_nano.onnx` on the GPU (`DirectXHighPerformance`). It is
  reached through the `windows` crate already in the tree (features `AI_MachineLearning` and
  `Foundation_Collections`), so there is no new crate, no onnxruntime DLL to bundle and no
  `unsafe`. `LearningModelSession` is `Send`, so it lives on the detection worker thread.
- **Spike** (release build, RTX 5070, Windows 11 build 26340, 416x416 check input):

  | | load | min | median |
  |---|---|---|---|
  | tract (CPU) | 0.4 s | 27.2 ms | 34.3 ms |
  | Windows ML (GPU) | 2.2 s | 3.4 ms | 5.1 ms |

  The GPU is about 6.7 times faster by median. Over all 301,665 outputs the largest absolute
  difference to tract is 1.0e-4 and the mean 2.3e-7, so the decoded boxes are the same.
  ADR-0025 reported 78.6 ms median for tract under a different setup; the table ran both
  engines back to back on the same input, so the ratio is the figure to rely on.
- **Abstraction.** `detect::model::Infer` is the one inference seam (`run(&mut self, &[f32])`
  plus `backend()`). `detect::backend::Engine` wraps the GPU model and always keeps the tract
  model for the fall-back. `backend::choose(device, cpu, gpu_loader)` picks the engine.
- **Device setting.** `[detection] device = "auto" | "gpu" | "cpu"` (default `auto`; old
  files load unchanged). The legacy `gpu` key from ADR-0025 is still accepted and ignored so
  the config parser does not warn about it.
  - **Auto**: use the GPU only if it loads, passes the self-check and agrees with the CPU.
  - **GPU**: use the GPU if it loads and its output is usable; otherwise run on the CPU and
    say so.
  - **CPU**: never touch Windows ML.
- **Self-check.** Once, after loading, the GPU runs a fixed picture-like input. The output
  must have the expected length (3549 x 85) and be finite. In Auto it must also match the CPU
  output within a scaled tolerance of 0.05 (`|a-b| / (1+|b|)`), which is 500 times the
  difference seen in the spike. This catches drivers that load a model but compute garbage.
- **Runtime fall-back.** If a GPU run fails or returns an unusable tensor, the engine logs one
  `warn` line with the error kind only (the HRESULT, never a device name or path), switches to
  the CPU for good, re-runs the same frame there and keeps detecting. It does not retry the
  GPU until the setting changes or Peeper restarts.
- **UI.** The settings row **Detection device** (`Thiết bị nhận diện`) replaces the disabled
  **Use the GPU** switch: Auto / GPU / CPU radios, right-to-left like the other rows. The
  status line adds the active backend ("Device: GPU (DirectML)", "Device: CPU", or "Device:
  CPU (GPU unavailable)" when GPU was wanted but not usable). Changing the setting drops the
  detector without waiting for it; the next offered frame starts a new one with the new
  device.
- **Tests.** Fakes cover selection, the self-check, the one-time fall-back and bad output.
  Two tests use the real GPU and the shipped model and skip with a printed reason when the
  model file or Windows ML is not available (CI, VMs). A `#[ignore]` benchmark reproduces the
  table above.

## Consequences

- The CPU model is always loaded, even when the GPU works, so the fall-back is instant. It
  costs the tract load time (about 0.4 s) and some memory.
- The GPU load takes about 2 s (shader compilation) and happens on the worker thread, so the
  UI does not wait for it; the status line shows the backend once it is known.
- The UI thread never waits for a worker. Dropping a `Detector` sets a stop flag and closes
  the queue, and the thread is detached: joining would wait through the frame in hand, a
  queued frame (a `sync_channel` still delivers its items after the sender is gone) and a
  model load, up to about 2.6 s when the device setting changes. The worker checks the flag
  after every frame and after a load. It discards queued frames, throws a model that finished
  loading away, and publishes nothing, so two workers alive for a moment cannot disturb each
  other: every `Detector` owns its own result state. The cost is that the old and the new
  worker (and a model each) briefly coexist when the device changes during a load.
- At exit `DetectUi::shutdown` waits up to 500 ms for the worker (`Detector::shutdown`). A
  worker still in a driver call after that is left behind and dies with the process, so exit
  never hangs.
- A GPU shared with the video decoder is busier; 5 ms per frame is small next to decoding.
- Machines without a DirectX 12 adapter, or with Windows ML missing, behave exactly as
  before (CPU).
- ADR-0025's "no GPU path" note is superseded by this decision; the rest of ADR-0025 stands.
