# ADR-0025: Local motion and object detection

- Status: accepted
- Date: 2026-12-03

## Context

Peeper should be able to mark people, vehicles and animals on live tiles and in fullscreen,
without sending video anywhere. Each camera opts in with Off, Motion only or Objects. The
work must run on an ordinary CPU, must never slow decoding or painting, and every new
dependency must have a permissive licence, pass `deny.ps1` and `check-deps`, and bring no TLS
into `peeper.exe` (ADR-0012). When local detection is off, the camera's own alarm events
(ADR-0019) should still highlight the tile.

## Options considered

### Model

| Model | Licence | Input | Size | Notes |
|-------|---------|-------|------|-------|
| **YOLOX-nano** | Apache-2.0 | 416 | 3.66 MB | Chosen. Official ONNX export, 80 COCO classes. |
| YOLOX-tiny | Apache-2.0 | 416 | 20 MB | 273.6 ms per frame on tract: too slow for 4 tiles. |
| YOLOv5/v8/v11 (Ultralytics) | AGPL-3.0 | 320–640 | — | Rejected: AGPL. |
| MobileNet-SSD variants | mixed | 300 | — | Weights with unclear or non-commercial terms; rejected. |

### Runtime (YOLOX-nano 416, same machine, release build)

| Runtime | Inference | Cost |
|---------|-----------|------|
| **tract-onnx 0.23** (pure Rust) | 78.6 ms median, 68.6 ms min; 401 ms load | `peeper.exe` 24.4 MB, nothing extra to ship. |
| tract-onnx 0.21 | 116.6 ms | Older; no reason to pin it. |
| `ort` 2.0 rc.15 + ONNX Runtime 1.31.1 | 34.3 ms on 1 thread, 12.2 ms on 4 | Needs a 17.25 MB `onnxruntime.dll` and `onnxruntime_providers_shared.dll`; the `download-binaries` feature fetches them over TLS at build time; the DirectML NuGet stops at 1.24.4, so DirectML would pin an old runtime. |

## Decision outcome

- **Model.** YOLOX-nano at 416×416, Apache-2.0, fetched by `scripts/fetch-tools.ps1` from
  the YOLOX `0.1.1rc0` release and checked against SHA-256
  `c789161ed43c8269fcd4e67c67eeeb4e80c622da2eb296a20bc6007bd18a0b7d` (3,659,407 bytes).
  `package.ps1` and the installer put it in `models\yolox_nano.onnx` next to `peeper.exe`;
  `THIRD_PARTY_NOTICES.md` carries its licence. Without the file Peeper still runs and
  Objects mode reports the model as missing.
- **Runtime.** tract-onnx 0.23 (MIT OR Apache-2.0), CPU only. It is about 2.3 times slower
  than ONNX Runtime on one thread but needs no DLLs, no build-time download and no extra
  licences, and 79 ms fits the 2–5 fps per camera target. The CPU is the fall-back; a GPU
  path through Windows ML was added later in [ADR-0030](0030-gpu-detection.md), which
  replaces the stored-but-disabled **Use the GPU** switch with a **Detection device** setting.
- **Decoding.** Letterbox to 416 with pad value 114, YOLOX grid decode over strides 8/16/32,
  score = objectness × class ≥ 0.35, class-wise NMS at IoU 0.45, at most 50 boxes. COCO 0 is
  Person; 1, 2, 3, 5, 7 (bicycle, car, motorcycle, bus, truck) are Vehicle; 14–23 are Animal;
  everything else is dropped.
- **Motion.** Frame differencing on a grey grid of at most 64 cells on the long side.
  Sensitivity (0–1) sets the brightness threshold and the minimum region size; changed
  cells are grouped into 8-connected regions. A change over 60 % of the picture is treated
  as lighting and ignored.
- **Worker.** One background thread at below-normal priority, fed by a one-slot
  `sync_channel`. The UI offers each frame it uploads; a `Gate` keeps at most
  `max_cameras` cameras (default 4, up to 16), `fps` frames per camera (default 2, up to 5)
  and `budget_fps` frames in total (default 8, up to 20). A kept frame is moved into the
  queue with `try_send`; when the worker is busy the frame is dropped and the gate's slot is
  refunded, so a busy worker does not starve some cameras while others get through. Panics
  in the model are caught and the camera reports an error. Cameras that stop sending frames
  free their slot after 3 s.
- **Tracks and drawing.** Boxes are matched across frames by class and IoU ≥ 0.3, held for
  1.5 s after the last hit and faded over 1 s. `ui/detect_overlay.rs` paints them in its own
  layer over the tile (and fullscreen), with a colour per class, a label and the confidence,
  and an optional tile border.
- **Camera-event fallback.** For cameras whose mode is Off, an ADR-0019 alarm event shows a
  border and a kind badge for 6 s and fades over 2 s.
- **Notifications.** Optional and off by default. Local detections become notification
  centre entries, at most one per camera and class per 60 s.
- **Settings.** `[detection]` in `config.toml`: `enabled` (off by default), `gpu`,
  `max_cameras`, `fps`, `budget_fps`, `motion_sensitivity`, `highlight_border`, `notify`,
  and per-camera mode and classes. The worker starts only when detection is enabled and a
  camera has a mode other than Off, and stops when neither holds.

## Measurement (4 tiles)

`detect::worker::tests::four_tile_cpu_and_memory` (ignored by default; run it with
`--ignored`) offers four synthetic 1280×720 cameras at 25 fps each for 20 s to the real model,
with the default settings (2 fps per camera, 8 fps budget), release build, on a machine
already 68–93 % busy:

| Metric | Value |
|--------|-------|
| Frames queued / analysed / dropped | 154 / 154 / 7 |
| Frames per tile | 40, 39, 38, 38 |
| Mean analysis time | 38.5 ms |
| Process CPU | 0.38 cores |
| Private working set | 23.7 MiB (+20.7 MiB for the model and worker) |

Before the refund fix only 80 of 160 frames were analysed and two tiles got none.

## Consequences

- Detection adds about 0.4 of a core and 21 MiB at the defaults; raising the budget scales
  CPU roughly linearly at about 80 ms per object frame.
- Detection quality is YOLOX-nano's: small or distant objects at 416 px are often missed.
- Camera alarm payloads (ADR-0019) carry no region today, so the fallback cannot draw one.
- A larger model and detection areas are follow-ups (the GPU backend shipped in ADR-0030);
  the config already has room for them.

## Update 2026-12-04: speed presets and smoother boxes

Boxes on the tiles felt like they moved every two seconds. Three things caused it: the clamps
capped `fps` at 5 and `budget_fps` at 20 while a saved config sat at 2 and 8; a box was held
1.5 s and faded over 1 s, so ghosts lingered; and matching by IoU alone broke a fast mover into
a new box each result.

- **Speed.** Settings has a Detection speed row with three presets stored in the existing
  `fps` and `budget_fps` fields: Saver (2, 8), Balanced (5, 15), Real-time (10, 30). A preset
  is shown as selected only when both values match it exactly; any other pair shows none.
  The clamps are now `fps` 1 to 15 and `budget_fps` 1 to 40. New installs default to
  Balanced. Existing configs are not migrated, so a saved 2 and 8 shows as Saver until the
  owner picks another. The row says that higher speed uses more CPU or GPU. The Settings
  bullet and the Measurement section above describe the older defaults (2 and 8, up to 5 and
  20); Saver is that old default.
- **Matching.** A detection continues a track of the same class when IoU is at least 0.3 or
  when the centres are within half the larger box diagonal, greedy by score, overlap first.
  A moved object is not reported as newly started.
- **Smoothing.** The shown box eases linearly from where it was to the new result over one
  sample interval (1 / the slower of `fps` and the budget share, clamped to 80 to 300 ms). It
  is a pure function of time. A box is held for about three intervals (0.4 to 1.5 s) and then
  fades over 0.3 s. The tile repaints every 16 ms only while a box glides or fades, and not at
  all when idle with no boxes.
