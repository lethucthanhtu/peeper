# ADR-0079: Audio intelligence: talk detection, live caption, two-way talk with system ducking

- Status: Accepted 2026-12-13 (owner decisions 1 to 7 below, all A)
- Date: 2026-12-13
- S2 status (2026-12-29): preview-only speech alerts are wired for opted-in, already-open streams; alert policy, status presentation, a 10 s no-audio state, reconnect gaps and synthetic wiring tests exist. S2 treats a steady level (P90-P10 spread under 6 dB) as noise and reports "likely speech"; rain, traffic and music can still alert (S4). Detection quality is not measured, and release remains blocked on the privacy update and counsel approval.

## Context

The owner asked for three things:
- **B1:** an alert when someone talks near a camera.
- **B2:** live captions, local first.
- **B3:** while two-way talk is active, other PC sound gets quieter, then comes back.

How the code works today:
- **Listen (ADR-0015).**
  - A muted tile has no decoder and no WASAPI client.
  - `AudioTap::push` drops packets while the tile is muted (`camdeck-media/src/audio/mod.rs:195-204`).
- **One audio fan-in.**
  - Every provider sends compressed packets through `Shared::tap_audio` (`pipeline/mod.rs:248-258`).
  - The recorder gets each packet first. The listen tap also needs `slot().is_some()`.
  - The slot is the tile's frame slot, not a visibility flag. Only a pending or closed session clears it (`runner.rs:1049-1052,1349,1433`). Hiding a tile does not clear it (`pipeline/mod.rs:921`).
- **Hidden tiles.**
  - A hidden tile closes its session after `HIDDEN_PAUSE` = 10 s (`session.rs:23,366-392`), unless `keep_stream` is set.
  - Recording sets `keep_stream` (`runner.rs:819-849`). Then only the video decoder stops (`pipeline/mod.rs:684-688`). The demux and the audio tap keep running.
- **Eco.** `idle` stops non-detection cameras when the window is away (`eco.rs:68-70`). Detection cameras stay on a headless stream (`ui/grid.rs:265-312`). A camera that is not streaming cannot be analysed.
- **Audio formats.**
  - Camera audio is mono G.711 at 8 kHz or AAC at about 16 kHz. EZVIZ audio arrives through the helper pipe (`pipe_common.rs:253`). The mobile app has no audio.
  - The audio decoder accepts only AAC, PCMU and PCMA (`audio/decode.rs:35-41`).
  - `AudioTap::codec()` is `None` until audio has been seen (`audio/mod.rs:134-135`). "No audio" can only be known by a timeout.
- **ML runtime.**
  - Detection runs YOLOX on tract 0.23 or WinML.
  - The model is bundled with a SHA-256 pin by `scripts/fetch-tools.ps1`.
  - ADR-0025 rejected ONNX Runtime (`ort`) as a second runtime: it needed `onnxruntime.dll`, added size, and downloaded binaries at build time. It did not rule out a statically linked native build; that is an open fact (see S6 link audit).
  - `Infer::run` takes one image tensor (`detect/model.rs:18-19,84`).
- **Alerts.**
  - `EventKind` has `Sound`, `BabyCry` and `Person`, but no speech kind (`camdeck-core/src/caps.rs:111-154`).
  - Local alarms go through `Msg::LocalAlarm`, then `receive_alarm` (`state/alarms.rs:383`), then DND, then a toast.
  - The 60 s throttle is only for video detections (`ui/detect_overlay.rs:37,257`).
  - There is no per-camera cooldown and no quiet hours.
- **Notification defaults.**
  - Notifications are on by default (`NotificationConfig.enabled = true`, `camdeck-config/src/model.rs:852-857,889-906`).
  - A kind is on unless it is in `off_kinds` (`model.rs:864-866,914-919`). The default `off_kinds` holds only `online`.
  - An older config file may carry any `off_kinds`; a kind it does not list is on. So a new kind is on for upgraded users unless something else gates it.
  - Config files are versioned (`migrate.rs`, `CURRENT = 2`). A missing key takes its `#[serde(default)]` value.
- **Talk (ADR-0017/0054).**
  - It works only on LAN ONVIF: PCMU/PCMA at 8 kHz, full duplex, no AEC.
  - Capture opens `eCapture, eCommunications` (`talk/capture.rs:159`). That only picks the endpoint role. `Initialize` passes share mode and `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | SRC_DEFAULT_QUALITY` (`capture.rs:186-194`). No code sets an audio stream category (`IAudioClient2::SetClientProperties`).
  - EZVIZ and Imou talk are `not_supported`.
  - No file in `src/` calls `SetDuckingPreference`, `IAudioSessionControl`, `IAudioSessionManager2`, `ISimpleAudioVolume` or `SetClientProperties` (searched).
  - The listen sink is a shared-mode render client on `eConsole`/`eRender` (`audio/sink.rs:82,101`). It sets no ducking preference.
  - Capture errors: only `E_ACCESSDENIED` becomes `Denied`; every other error becomes `Failed` (`talk/capture.rs:96-101`). `TalkFailure` has no `Busy` (`camdeck-app/src/talk.rs:18-28`).
- **One audible tile.** `AudioState.on` holds the one unmuted tile; a full-duplex talk overrides it (`state/audio.rs:12-26,54-60`).
- **Toasts and the alarm list.**
  - A `Notice` (in-app toast) carries at most one button (`ui/toast.rs:63-77`).
  - The Windows toast XML has no `<actions>` (`notify_toast.rs:388-414`; no `<actions>` anywhere in `src/`). A body click opens the event through `event_launch` (`notify_toast.rs:329-353`).
  - `AlarmView.detail` is an optional string in a list capped at 500 (`state/alarms.rs:27-28,100,141`).
- **Settings.**
  - The sections are Appearance, Accounts, Areas, Storage, Video (shown as "Video and sound", `i18n/en.rs:1677`), Notifications, Gamepad, Shortcuts, Detection, Startup and Advanced (`ui/settings.rs:45-58`). There is no Audio section.
  - The Sound kind group is in Notifications (`ui/settings/notifications.rs:74-77`). `mute_live_while_talking` is in Video (`ui/settings/video.rs:208`).
  - `ui/tile_caption.rs` is the tile name and chips scrim (UX-70), not a text overlay (`tile_caption.rs:1`).
- **Privacy and legal text.**
  - `PRIVACY.md:75` says Peeper downloads nothing at run time except updates. `:43` says the model ships in the installer. ADR-0012/0025: no TLS inside `peeper.exe`.
  - `PRIVACY.md:9-10` says Peeper has no telemetry and no crash reporting.
  - `PRIVACY.md` has no section on audio analysis, captions, saved transcripts, crash dumps or page files. Every privacy statement about audio in this ADR is therefore a required update, not a current fact.
  - `DISCLAIMER.md:49-64` warns that sound-recording rules vary. It names Law 91/2025/QH15, Decree 356/2025/ND-CP and the GDPR. It is a warning, not a consent text for continuous analysis.

Checked outside the repo:
- **Silero VAD.** The stock ONNX fails shape inference in tract 0.21 and 0.23 (snakers4/silero-vad #728). `silero_vad_op18_ifless.onnx` (v6.2.3, MIT, 16 kHz only) loads. A port measured a max difference of 8.7e-7 against onnxruntime.
- **sherpa-onnx.** The official crate (v2.0.x) is documented to link ONNX Runtime statically by default. Not verified for the Windows target. Whether a DLL or a build-time download is involved is unknown until the S6 link audit. It is a second ML runtime either way.
- **Vietnamese speech-to-text.**
  - `sherpa-onnx-zipformer-vi-30M-int8` is offline, not streaming; captions come per utterance.
  - Its upstream model (hynt/Zipformer-30M-RNNT-6000h) is licensed **Creative Commons Attribution-NonCommercial-NoDerivatives 4.0**. It reports a WER of 7.6-12.3% on VLSP2020/2023/2025 and GigaSpeech2.
- **Windows ducking (Microsoft Learn, "Disabling the Default Ducking Experience").**
  - Windows can duck other apps while a communications stream is active. The default is "reduce by 80%", with a 1 s fade. The user can change it in Sound > Communications to: mute all other sounds, reduce by 80%, reduce by 50%, or do nothing.
  - `SetDuckingPreference` only opts the calling session out of being ducked.
  - Which stream property triggers ducking (endpoint role, stream category, or both) is not proven for Peeper's streams. S1 settles it.

## Decision 1: audio tap and keeping the stream

Options:
- **A. Decoded PCM at `audio/mod.rs:361`.** Only works for an unmuted listen tile. Rejected.
- **B. A distinct analyzer subscriber on the compressed packets in `Shared::tap_audio`.** See the wiring below.
- **C. Camera or cloud "sound" events only.** Depends on the vendor; most LAN cameras have none.

Decision: B, in two steps.
- **Step 1 (S2):** only cameras with an open session (shown, or hidden for less than 10 s), muted or not. Cameras that are not analysed show a `not_streaming` status. We never imply they are armed.
- **Step 2 (S3, owner decision 2):** a watched camera sets `keep_stream`, the way recording does. It counts as "detecting" in `eco::idle` and `grid::background`. The video decoder stays stopped, so the cost is the stream bandwidth plus audio decode and VAD.

Why step 2 is a small extension and not a new pipeline: `slot()` is not a visibility bit, and with `keep_stream` the demux and the audio fan-in keep running while the tile is hidden. It is still a separate slice and an owner decision, because a camera that is not streaming (Eco, hidden over 10 s without `keep_stream`) cannot be analysed, and cameras may limit sessions.

Analyzer wiring (new, not reuse of the playback tap):
- **Where.** A new optional subscriber held by `Shared`. In `tap_audio` (`pipeline/mod.rs:248-258`) it is called between the recorder push (`:249-252`) and the `slot().is_some()` listen gate (`:253-257`). It is not part of `AudioTap`, so the mute gate at `audio/mod.rs:195-204` does not apply to it, and it does not depend on `slot()`.
- **No output device.** The analyzer opens no WASAPI client and never touches `AudioState` (`state/audio.rs:12-26`). Speech analysis cannot change which tile is audible.
- **Opt-in.** The subscriber exists while the camera has `speech` or `captions` on (Decision 4 table) and the session is open. It is created at session open and dropped at session teardown.
  - Captions only: the subscriber and VAD run, the STT feed is used, and no alarm can be raised (the alarm path checks `speech`).
  - Speech only: VAD only, no STT job is ever queued.
  - Neither on: no subscriber, no thread, no decoder.
- **Decoder ownership.**
  - The analyzer worker owns its own FFmpeg audio decoder instance, created from the stream's codec parameters.
  - It never shares state with the listen decoder. The listen path needs no WASAPI client and no listen client for the analyzer to work.
  - The worker converts to 16 kHz mono and runs the VAD.
- **Queue and drops.**
  - `try_send` on a bounded queue of 8 packets. When full, the oldest packet is dropped and counted. The demux never blocks.
  - After a drop, the worker resets the decoder at the next packet (AAC is not stateless) and marks the gap as "unknown", never as "quiet". Windows that contain an unknown gap longer than 0.5 s do not update the noise floor.
- **Reconnect.** A reconnect builds a fresh decoder and VAD state. The noise floor survives only if the gap was shorter than 60 s (hypothesis).
- **Status to the UI.**
  - The worker keeps one small snapshot per camera: `status`, `speech_share` (0-100%, see Decision 4) and `snr_margin_db`. No audio and no text are in it.
  - The UI reads the snapshot. It never calls into the worker.
  - A status change is always published. The two numbers are published at a low rate (hypothesis: 4 Hz) and only while Settings shows that camera. The UI repaints with `request_repaint_after` only then, so the idle repaint budget is untouched.
  - One enum, `AnalyzerStatus`, feeds the tile chip, the sidebar and Settings:
    - `Off`;
    - `NotStreaming(reason)`: hidden, Eco or offline, no `keep_stream`. A visible tile never shows it: it shows connecting or offline;
    - `Listening` (carries a `background` flag when `keep_stream` holds the stream, owner decision 2);
    - `Speech`, `Cooldown`, `QuietHours`, `SweepHold`. The `Cooldown` chip reads "Waiting" and shows no countdown: the snapshot has no remaining-time field, and a countdown needs one (a later change);
    - `LowQuality` (clipped or undecodable);
    - `Degraded` (queue drops or unknown gaps);
    - `Reconnecting`;
    - `NoAudio`: set only after a timeout with no audio seen (hypothesis 10 s), never at once, because `codec()` is `None` until audio arrives. It never locks the switch;
    - `UnsupportedCodec`: audio is not AAC, PCMU or PCMA (`audio/decode.rs:35-41`);
    - `ModelFailed`: the VAD model did not load. The energy VAD has no model, so this is for Silero only. A Retry button, and a fall back to the energy VAD.
  - Captions have a second small enum, `CaptionStatus`: `Off`, `Loading` (indeterminate, load progress is not measurable), `ModelFailed` (with Retry), `Ready`, `Busy` ("captions run on another camera", with a switch button, Decision 2) and `Empty(reason)` (cleared by one of the triggers in Decision 5). A caption panel for a camera in any `AnalyzerStatus` that cannot hear shows that status, not an empty panel.
  - **Text for the three "cannot hear" statuses** (the caption panel shows one at a time; the status name is shown in monospace beside it):
    - `NoAudio`: "The camera sends no audio." Detail: "This camera has no audio stream, so there are no captions."
    - `UnsupportedCodec`: "This audio format is not supported yet." Detail: "Peeper cannot decode this camera's audio yet, so there are no captions."
    - `NotStreaming`: "The camera is not streaming." Detail: "The tile is hidden, offline or in Eco. Captions run while a stream is open."
    - Vietnamese text follows the same meaning in the i18n catalogue.
- **Tests** (each runs without a real camera, on a fake packet source):
  - tile muted: analyzer receives packets, no listen decoder and no WASAPI client exist;
  - captions only: subscriber and VAD run, 0 `Speech` alarms;
  - tile unmuted: both receive the same packets, listen output unchanged;
  - tile hidden: analyzer runs for 10 s, then stops when the session closes; with `keep_stream` it keeps running;
  - teardown: worker thread joined, queue freed, no packets delivered afterwards;
  - reconnect: fresh decoder, one `unknown` gap, no duplicate or stale alarm;
  - no listen client: analyzer works with listening never opened;
  - demux not blocked: with a stalled worker, the packet push time stays under 1 ms at p99 (hypothesis) and drops are counted.

Budget per camera (hypotheses, measured in S2/S3 with the procedure in "Hypotheses to confirm"):
- G.711 + energy VAD: under 0.5% of one core, under 1 MiB.
- AAC: under 1% of one core, under 3 MiB.

Change my mind if: background streams push the ADR-0034 Eco baseline (about 40-52 MB WS) past +15 MB per camera, or cameras reject extra sessions. Then B1 stays active-stream only.

## Decision 2: VAD and STT engines

VAD:
- **A. Energy/SNR detector, pure Rust, no model (S2 baseline).** It goes first because it needs no runtime and sets the number Silero has to beat.
- **B. Silero v6 `ifless` on tract (S4, only if A fails the false-alarm target).**
  - It gets its own small audio adapter that carries the state tensor and the sample rate. `detect/model.rs` stays untouched, because `Infer::run` takes one image tensor.
  - G.711 is upsampled from 8 to 16 kHz.
- **C. `ort` or `silero-vad-rust`.** Rejected by ADR-0025.

STT, chosen by a bake-off in S6 on the locked corpus (Decision 8):
- **A. sherpa-onnx offline zipformer driven by VAD segments (the 30M Vietnamese int8 model).** Best published Vietnamese WER, but it derives from hynt Zipformer-30M-RNNT-6000h, which is licensed Creative Commons Attribution-NonCommercial-NoDerivatives 4.0. It stays excluded, including converted or int8 copies (owner decision 1: permissive licences only).
- **B. whisper.cpp (MIT) through FFI.** Chunked; small Vietnamese models are weaker. The runtime and the OpenAI Whisper weights are MIT.
- **C. A community streaming zipformer (about 78 M parameters).** Excluded until its licence is verified. It has no verified name or source today.

Permissive candidates added to the S6 bake-off (from the legal pre-check):
- **PhoWhisper (VinAI).** BSD-3-Clause. A Whisper model fine-tuned for Vietnamese; it runs through whisper.cpp after conversion to the ggml format.
- **`sherpa-onnx-zipformer-vi-2025-04-20`.** Tagged Apache-2.0, but the model card is empty and the training data is unknown. Its provenance must be checked before it can ship.

Size tension: the Whisper ggml fp16 files are roughly 142 MB (base) and 466 MB (small) (sizes approximate). Only tiny, base or quantised builds fit the 30-80 MB budget, and Vietnamese accuracy at that size is weak. The model choice is a result of the S6 bake-off, and only permissive candidates enter it. Open question, pending: if the chosen model is over 80 MB, the owner decides between the installer and an optional pack.

The candidate table with sizes, licences and sources is in [speech-model-options](../design/speech-model-options.md).

Scheduler rules for every option (one shared model, one worker):
- **Unit of work.** A job is one VAD segment: camera id, segment id, start time, PCM. Segments are capped at 30 s (hypothesis).
- **Camera association.** The camera id and segment id are fixed when the job is queued. A result goes to that camera's caption ring even if the tile moved, hid or was reordered. A result for a camera that no longer has captions on is dropped.
- **Fair scheduling.** Round-robin over cameras that have pending jobs, one job at a time. A busy camera cannot starve a quiet one.
- **Bounded backlog.**
  - At most 3 pending jobs per camera and 8 in total (hypotheses). When a camera is full, its oldest job is dropped.
  - A job older than 20 s when it reaches the front expires (hypothesis). A dropped or expired job leaves a "skipped" marker line, so the user sees a gap and not a false silence.
- **Start, stop, cancel (per camera).**
  - Captions on: start the camera's VAD feed.
  - Captions off, camera hidden without `keep_stream`, camera removed, disconnect or app exit: stop the feed, remove that camera's queued jobs, and cancel its running job.
  - A running job is cancelled at the next decode step. A generation counter per camera makes any late result be discarded.
- **Concurrency default.** Captions for one camera at a time. A second camera is allowed only if the measured aggregate real-time factor stays at or below 0.8 (hypothesis). Until then a second camera shows `CaptionStatus::Busy`.
- **Latency.**
  - Latency = VAD hangover + RTF x segment length + queue wait. An offline model cannot meet a fixed latency for long segments, so the target is stated by length bucket: under 3 s, 3-10 s, over 10 s. The AUD-22 target applies to the under-3 s bucket; the other buckets are reported.
  - Measured with 1, 2 and 4 cameras speaking at once on the corpus, p50 and p95 per camera count and bucket. A result that misses the target is reported, not averaged away.
  - A dropped or expired job shows a "skipped" marker line (above), never a blank.
- Windows built-in speech is not used: it depends on installed language packs.

Change my mind if: tract cannot run the `ifless` model. Then use Silero only if S6 already brings in ONNX Runtime; otherwise keep the energy baseline.

## Decision 3: model bundling and native runtime

Model delivery:
- **A. Installer bundle via `fetch-tools.ps1`:** pinned version, SHA-256, licence notices. Keeps `PRIVACY.md:75` true.
- **B. Opt-in download:** pinned hash, WinHTTP, and a rewrite of the PRIVACY.md promise.
- **C. The user supplies the files.**

Decision:
- Silero (about 2 MB) is bundled (A) if used.
- The STT model and runtime (30-80 MB, hypothesis) wait for owner decisions 1 and 6.
- Never a silent run-time fetch. `cargo deny` and `THIRD_PARTY_NOTICES` cover every model and native library.

ONNX Runtime (conditional, S6 Windows link audit):
- We do not assume ORT is static. Before an STT runtime enters the build, the S6 audit records, for each candidate (sherpa-onnx, whisper.cpp):
  - pinned crate versions and native-bundle revisions, with hashes;
  - the link directives from the build scripts (`rustc-link-lib` with `static=` or `dylib=`) on `x86_64-pc-windows-msvc`;
  - the dependency list of the built `peeper.exe` (is any ORT or other DLL needed?);
  - every build-time download: URL, pinned hash, and whether the build still works offline;
  - exe size change and MSI size change;
  - licence notices to add, and the duplicate-runtime memory cost (tract, WinML and ORT in one process).
- Then decide the ADR-0025 addendum:
  - ORT fully inside the exe, no DLL, no unpinned build download: write a narrow addendum that allows it for STT only.
  - A DLL, or an unpinned or online build download: no addendum. Prefer the whisper.cpp FFI path if its own audit is clean; otherwise STT waits.

## Decision 4: B1 policy

New kind:
- Add the typed kind `EventKind::Speech`. User label: "Speech detected". The name is short and sits beside `Sound` and `BabyCry` in `KNOWN`. It is never shown as "person at camera", and never as "Sound".
- Route it through `Msg::LocalAlarm`.
- Files to touch: `caps.rs` (variant, `KNOWN`, `as_str`), i18n en/vi, `ui/icons.rs:166`, `ui/settings/notifications.rs:58-97`, `state/scan/alerts.rs` `sweep_cannot_cause`. `camdeck-mobile/src/notifications.rs` needs a test and a comment, not a new arm: its wildcard already maps an unknown kind to `Other` (`:17-30`).

Off by default, including after an upgrade:
- **Do not rely on `off_kinds`.** An upgraded file lists only the kinds the user chose, and an unlisted kind is on.
- **A per-camera opt-in decides whether anything is analysed.** `speech` is the alert, `captions` is Decision 5. Both live in the new `[audio]` table below. A missing entry means both are false.
- No analyzer subscriber exists for a camera with neither on, and no alarm can be raised for a camera with `speech` off. The notification kind filter only controls toasts after that.
- No version bump or migration step is needed. A missing key takes its default and `CURRENT` stays 2. The config reader tolerates unknown keys (`model.rs:4,2379`), so an older build ignores `[audio]` and drops it on save, which fails safe: everything off.
- Tests, on config files:
  - a fresh file: no `[audio]`, every camera `speech = false` and `captions = false`;
  - an upgraded v1 file and an upgraded v2 file with no `[audio]`;
  - an upgraded file with a non-empty `off_kinds` and the legacy `kinds` list that do not mention `speech`;
  - a file written by this build, read by this build: opt-ins survive a round trip;
  - for each file: 0 subscribers, 0 analysis threads, 0 `Speech` alarms.

The `[audio]` table (the one authoritative list; other sections point here):

| Field | Scope | Type and default | Rule |
|---|---|---|---|
| `speech` | per camera | bool, false | Speech alert opt-in |
| `captions` | per camera | bool, false | Caption opt-in (Decision 5) |
| `sensitivity` | per camera | high / normal / low, normal | Three presets. Each sets an SNR margin and an evidence share; values are hypotheses set in the S2 sweep. Outdoor opt-in preselects the strict one (`low`) |
| `threshold_step` | per camera | integer 0-2, 0 | Raised by one per "Not speech" tap, capped at 2. One step adds 3 dB to the SNR margin (hypothesis). Falls back one step after 7 days without a tap. The Settings reset writes 0. The preset label does not change; the meter marker includes the step |
| `background` | per camera | bool, false | Keep the stream while hidden or in Eco (S3). Enabled when S3 ships (owner decision 2 = yes) |
| `cooldown_s` | per camera | integer, 60 | Minimum 10, maximum 600, step 10. Never below the 10 s merge gap |
| `quiet_hours` | per camera | optional start and end, none | S5 |
| `only_with_person` | per camera | bool, false | Fusion switch (rule 3) |
| `transcript_dir` | global | path, none | Last folder used for Save transcript |
| `saved_transcripts` | global | list of paths | Paths only. An entry is removed when the user deletes the file through Peeper |
| `consent` | global | later | Only if cloud STT gets its own ADR |

Retention: removing a camera removes its record. Nothing in the table is audio or text. The counters below are not in config.

Not in v1: caption display options (font size, position, screen-reader read-out, a preview box; the caption text is drawn at one fixed style), a separate minimum-duration control, a TV/radio filter, a caption retention setting, a push-to-talk/toggle mode selector, dimming of uncertain words, a mic level meter in talk, and per-word confidence unless the S6 engine exposes a score.

Where the controls sit (there is no Audio section in Settings):
- **Settings > Notifications:** the `Speech` kind row in the Sound group, and under the camera picker the per-camera `speech` and `captions` switches, sensitivity, cooldown, quiet hours, the reset of `threshold_step`, and the background switch.
- **Settings > Video and sound:** the ducking line (Decision 6), Save transcript, "Delete saved transcripts" and "Open folder".

Routing (desktop, mobile, sweep):
- **Desktop Settings > Notifications.** `Speech` is its own row, "Speech detected", with its own icon. It joins the Sound group list in `notification_kind_groups` (`notifications.rs:74-77`) and is not merged into the `Sound` row. The existing test that every known kind sits in exactly one group must pass.
- **Alarm card and `AlarmView.detail`.** A Speech alarm carries `detail: None`. Caption text never goes into `AlarmView` or `detail`: that list is capped at 500 (`alarms.rs:100,141`) and would outlive the RAM ring. The card shows the label and time only.
- **Toast actions.**
  - The Windows toast for a Speech alarm has no button in v1. A body click opens the event, as for every alarm (`notify_toast.rs:329-353`).
  - Adding a "Not speech" button to the OS toast needs an `<actions>` element and activation-argument parsing. Neither exists (`notify_toast.rs:388-414`). That is a later slice, not v1.
  - "Not speech" is a button on the alarm card in the notification centre. After a tap, an in-app `Notice` shows "Less sensitive" with one Undo button (`Notice` allows one button, `toast.rs:63-77`; Undo needs one new `ToastAction` variant next to `toast_action.rs:32-45`). An undone tap is not counted as a label or a step.
- **Desktop default filter.** The Speech toast is on in the filter. It cannot fire before a camera is opted in, so the filter default does not decide the privacy outcome.
- **Mobile.** Mobile has no audio and no analyzer. If a Speech alarm ever reaches it, `notification_kind` maps `Speech` to `NotificationKind::Other`, not `Sound` and not `Person`. No new UniFFI variant is added now.
- **`sweep_cannot_cause`.** `Speech` gets an explicit arm returning `false`: a PTZ motor and a turning picture can make noise that a VAD may read as speech, so a speech alarm during a sweep is held like `Sound`. The match is exhaustive, so a missing arm fails to compile.
- Tests: `Speech.as_str()` differs from `sound` and `person`; the label key differs; the Settings row for `Speech` is not the `Sound` row; `notification_kind(Speech)` is `Other`; `sweep_cannot_cause(Speech)` is false while `Person` stays true; a `Speech` alarm never increments a `Sound` or `Person` counter or icon.

Rule:
1. Noise floor: a rolling 20th percentile over 60 s of non-speech frames. It does not adapt during likely speech.
2. Evidence: VAD or energy speech in at least 1.5 s of a 3 s window, and SNR above the floor plus a margin. Clipped or undecodable audio is "low quality", not "quiet".
3. Fusion: a YOLOX person seen within ±2 s lowers the bar slightly. A person alone never fires an audio alarm, and a missing person never blocks one. An opt-in "only with a person" switch is off by default.
4. Per-camera cooldown, default 60 s. Speech windows within a 10 s quiet gap merge into one event. The corpus uses the same 10 s gap to define ground-truth events.
5. Per-camera quiet hours, plus the global DND and kind filters.
6. When the user opts in an outdoor camera, the strict preset is preselected and a note explains why.
7. One sensitivity control per camera (3 presets). A "Not speech" tap on the alarm card raises `threshold_step` by one, up to 2 (table above).
8. No speech-versus-media classifier in v1. TV and radio speech is a known false-alarm source. It is measured and reported (AUD-17), the user is told in Settings, and nothing in the UI claims a TV/radio filter or a "suppressed as TV" state. The only suppression reasons that exist are cooldown, quiet hours, DND, the kind filter and the sweep hold.

The numbers in the rule are hypotheses (see "Hypotheses to confirm").

The meter in Settings shows one quantity: `speech_share`, the share of the last 3 s window that the VAD calls speech, 0-100%. Its marker is at 50 + 10 x `threshold_step` percent: 50% at step 0 (the 1.5 s evidence rule), 60% at step 1, 70% at step 2. The label reads "Needs N %" with N the marker value. The SNR condition is shown as text ("needs N dB over the floor", N set by the preset and measured in S2), not as a second bar. The marker follows `threshold_step` and is never a fixed 50%.

Stored: tuning values (the `[audio]` table) and the counters below. Never audio, never text.

Audio-free counters (local, plain integers and histograms, per camera per day; no waveform and no text; kept 30 days (hypothesis) in a file in the data directory, not in config and not in logs; exported only when the user asks):
- analysed camera-seconds, and gap seconds (stream off, decode errors, dropped packets). Camera-hours for every rate are the analysed seconds with a live decoded audio track;
- raw detections, alerts sent, and the number suppressed by each of cooldown, quiet hours, DND and sweep hold;
- "Not speech" taps, undo taps, and alerts opened from the toast within 30 s (a weak positive);
- `threshold_step` rises, falls and resets;
- a 10-bin histogram of `speech_share` and of SNR margin at alert time;
- for captions: jobs queued, dropped, expired, an RTF histogram, caption count by length bucket, model load time;
- for ducking: time-to-duck and time-to-restore per Windows build, and restore failures.

How taps are read: a tap is a lower bound on false alarms only. An alert with no tap is not a confirmed hit. Undone taps are excluded from labels and from the step.

Edge-state wording (all text is short and lives in the i18n catalogues; Vietnamese follows the meaning):
- **At the least sensitive step.** A "Not speech" tap when `threshold_step` is already 2 changes nothing. A Notice reads "Already at the least sensitive step" with the line "<camera> cannot alert any less often. If false alarms continue, use quiet hours or "Only with a person"." It has no Undo button, because nothing changed, and the tap is not counted as a step.
- **Empty notification centre.** When every count is 0 the centre shows "No notifications yet" and "New alerts will show up here."
- **Caption save fails.** If the write fails, a Notice with the warning style reads "Could not save the caption text" with "Peeper could not write to the place you chose. Pick another place or try again. The text is still in the temporary buffer." It has two buttons, "Choose another place" and "Retry". The path is added to the saved-path list only after a successful write.
- **Delete with no saved files.** When the saved-path list is empty, "Delete saved transcripts" is disabled and shows the reason "No saved transcripts". With files, the confirmation names the count ("Peeper deletes the files Peeper saved (3 files)... This cannot be undone."), and the focus starts on Cancel.
- **Lost files.** A path in the list whose file was moved, renamed or deleted is skipped without an error and removed from the list. A file that exists but cannot be deleted stays in the list, and the Notice says how many could not be deleted. Peeper never searches for moved files.
- **Small tiles.** A tile under 320 x 180 shows no caption overlay (Decision 5). The Captions button still works, and the text shows in the caption panel beside the tile.

Change my mind if: S4 still gives more than 1 false alarm per camera-hour on TV/radio audio. Then add a speech-vs-media classifier, with its own recall cost measured.

## Decision 5: captions and cloud

Captions are a second per-camera opt-in (`captions` in the `[audio]` table, default false), separate from the speech alert. A camera can have captions without speech alerts (Decision 1).

Display:
- In code the on-tile text is called "subtitle" (a `subtitle` module). `tile_caption.rs` already means the name scrim (UX-70). "Caption" stays in user-facing text only.
- It is drawn over the tile with the painter, and only when the tile is at least 320 x 180 logical pixels (hypothesis). Below that, the text is in the caption panel only; the Captions button still toggles and nothing else changes on the tile.
- Caption text is never put in `AlarmView.detail` (Decision 4).

Ring in RAM:
- Cap by lines: 200 lines per camera (hypothesis).
- Cap by line length: 160 characters; a longer line is split (hypothesis).
- Cap by bytes: 16 KiB of text per camera and 64 KiB in total; the oldest lines go first (hypothesis).
- The ring clears when:
  - captions are switched off for that camera;
  - the camera is removed or disabled;
  - the user presses "Clear";
  - Peeper exits;
  - the camera's session closes and the camera has no `keep_stream`;
  - 30 min pass after the last line (hypothesis).

What Peeper persists:
- Peeper writes no audio and no caption text automatically to disk, logs, config or MCP `recent_alarms`. This is a claim about app-managed persistence only.
- Peeper does persist metadata: the last transcript folder and the paths of transcripts the user saved (Decision 4 table), and the audio-free counters. The privacy text must say so.
- Process memory can appear in an OS crash dump, a hibernation file or the page file. Peeper does not control those. `PRIVACY.md` does not say this today (it only says there is no crash reporting, `:9-10`), so the required update adds it. Peeper writes no crash reports of its own; if that ever changes, the ring is excluded and a test proves it.

Save transcript (user action only):
- **Trigger.** A "Save transcript" button on the caption panel. Nothing is saved on its own.
- **Confirmation.** A dialog says the spoken words will be written to a file on this PC, and that it may contain other people's speech. The user confirms, then picks the file in the system Save dialog.
- **Location.** The user's chosen folder. The last folder is remembered. The file is plain UTF-8 text with the camera name and times.
- **Delete.** Peeper keeps a list of the paths it wrote (paths only, no text). Settings > Video and sound shows "Delete saved transcripts", with a confirmation, and removes those files. "Open folder" is next to it. The caption panel has a "Clear" button.

Cloud:
- Cloud STT is out of v1 (owner decision 3). If it is approved later, it gets its own ADR:
  - per camera, off by default, consent that names the provider, the data and the retention;
  - only VAD-gated segments are sent, a badge shows while it is on, and consent can be revoked;
  - it runs in a helper process, not with TLS in `peeper.exe`.
- Local captions are never silently replaced by cloud captions. A failed cloud call falls back to local and shows "offline captions".

## Decision 6: B3 ducking and duplex

Spike result (S1, one Windows 11 PC). A synthetic Communications-category render stream ducked other streams by a fixed -18 dB and restored within about 1 s after a stop or a kill; the Windows setting did not change that. With the capture stream (the real talk trigger) on that PC, no ducking appeared at any Sound > Communications policy, so option A may do nothing there. The result is for one PC and one audio driver. Do not rerun the spike without a new decision.

Options:
- **A. Windows communications ducking (try first, as an engineering decision).**
  - Windows owns the ducking, and removes it when the communications stream ends or the process dies.
  - It follows the user's Sound > Communications setting.
  - Restore after a crash is guaranteed by Windows only under the policies we test (below). It is not guaranteed whatever the policy: if the user chose "do nothing", there is no ducking to restore, and if a policy misbehaves on some build we cannot fix it.
  - A hung Peeper that keeps its stream open keeps other apps ducked until it exits. That is a known limit of A.
  - Settings shows a line saying "follows Windows communications settings", with a link.
- **B. Peeper-controlled per-session duck.**
  - `IAudioSessionManager2` enumerates sessions on an MTA thread, `ISimpleAudioVolume` sets them to the original × level (default 0.25), and `IAudioSessionNotification` covers apps opened during talk.
  - Peeper's own process and child PIDs are excluded.
  - Before any change, a journal (atomic write) stores the endpoint id, the session identifier, the original volume and the ducked volume.
  - On restore: only sessions still at our ducked value are restored, and never above the original. Restore runs at talk end, close, panic, and next start.
  - A journal alone is not crash-safe: if Peeper dies and is not restarted, apps stay quiet. An early draft put the journal-based duck first and called it crash-safe; that was wrong.
- **C. B plus a watchdog helper process that owns the transaction.** Real crash safety, under a single failure (the helper itself dying is a second failure).

Decision:
- **S1 is a platform spike until it passes.** It tries A (see S1 check below). Until the spike passes, nothing in B3 is called shipped.
- **Restore guaranteed whatever the Windows policy would mean B+C** (not chosen, owner decision 7), gated by kill/restore tests (kill Peeper, kill Peeper and the helper, power-cycle the endpoint). B+C also gives a Peeper-controlled level.
- B+C is built only if A fails the spike on every policy we support. The owner chose A (decision 7), so a failure comes back to the owner with the data instead of starting B+C.

S1 check (what the spike inspects and sets):
1. Inspect the real streams. Log, for the talk capture stream (`capture.rs`) and the talk playback stream: the endpoint role, the share mode, the stream flags, and the stream category from `IAudioClient2::GetClientProperties`. Today the capture stream sets no category and only picks the communications endpoint.
2. Set the trigger. Try `IAudioClient2::SetClientProperties` with `AudioCategory_Communications` before `Initialize`, on capture and on playback, alone and together. Keep the smallest change that ducks.
3. Policy matrix. For every Windows Sound > Communications setting, run on Windows 10 (22H2) and Windows 11 (latest), on a fresh install default and then each setting:
   - mute all other sounds;
   - reduce by 80% (the Windows default);
   - reduce by 50%;
   - do nothing (expected: no ducking; the Settings line explains this).
4. Own audio not ducked (AUD-04). The listen sink is a plain `eConsole` render stream that sets no ducking preference (`audio/sink.rs:82`; no `SetDuckingPreference` in `src/`). Measure first whether the camera listen audio is ducked during talk. If it is, opt that session out with `IAudioSessionControl2::SetDuckingPreference` and measure again. In full duplex the talking tile is the only output (`state/audio.rs:54-60`), so this is visible mainly in half duplex and with other tiles' audio.
5. Measure with a reference tone player and a WASAPI loopback capture, not by ear.
6. Crash cases for each policy: `taskkill /f` Peeper mid-talk (restore expected) and a hung Peeper (ducking expected to persist; recorded as the known limit).
7. Pass means every row in the matrix meets AUD-01 to AUD-04 for its policy, or the failure is recorded and owner decision 7 is raised again with the data.

Mic errors: a "mic busy" state is not added. Capture is shared mode, and `capture.rs:96-101` maps only `E_ACCESSDENIED` to `Denied`; everything else, including a device held in exclusive mode, becomes `TalkFailure::Failed` and shows the generic "microphone unavailable" text. A separate `Busy` variant needs a new mapping, a new string and a test; it is not worth it until the spike shows users hitting it.

Duplex:
- Full duplex stays the default (ADR-0054). `mute_live_while_talking` (`camdeck-config/src/model.rs:768`) stays as the half-duplex fallback. Headphones are recommended.
- AEC (S8): first measure the Windows communications-category processing on real hardware. If it is not good enough, spike the `webrtc-audio-processing` crate with a synchronized far-end reference. It is never on by default without a measured gain.

Providers:
- B3 covers LAN ONVIF talk only.
- EZVIZ talk: 7-12 engineer-days, after a consented capture of a real session from the owner's own device. That is 3-5 calendar weeks with hardware tests. It needs its own bridge design and ADR (S9, owner decision 4).
- Imou talk has no recon and no estimate. The mobile app is out of scope.

## Decision 7: slices (each one visible to the user)

Each slice can ship on its own. S1 can run in parallel with S2: it takes about 1 day, does not depend on B1, and gives a visible result.

- **S1 (platform spike):** the ducking policy matrix, the stream-category check and the listen-sink opt-out test (Decision 6). It becomes "B3 ducking" only when AUD-01 to AUD-04 pass. The Settings line and the mic-on indicator ship only with their own pass; the mic indicator does not wait for the ducking result.
- **S2:** B1 on active streams: analyzer subscriber, `[audio]` table and opt-ins, energy VAD, `Speech` kind and routing, cooldown, merge, `AnalyzerStatus`, counters. Off by default. The PRIVACY.md update and the counsel approval (owner decision 5) come before a release that contains the opt-in. Until the corpus minimum is met the opt-in is labelled "Experimental" (Decision 8).
- **S3:** B1 in the background: `keep_stream` and the Eco exemption for watched cameras. Owner decision 2 is yes; it needs a test of provider session limits and disconnects.
- **S4:** Silero on tract (only if S2 misses the target), the noise floor, YOLOX fusion, the sensitivity presets.
- **S5:** quiet hours, outdoor defaults, "Not speech" feedback on the alarm card with `threshold_step`. A "Not speech" button on the OS toast is a later slice (needs `<actions>`, Decision 4).
- **S6:** B2 STT bake-off and Windows link audit, then local captions, RAM ring, Save transcript.
- **S7:** cloud opt-in (not in v1: owner decision 3 = none; only with its own ADR).
- **S8:** AEC for full duplex.
- **S9:** EZVIZ talk (later, after S6: owner decision 4); Imou later.

## Decision 8: test corpus and metrics

The corpus is the evidence for every B1 and B2 number. Frame accuracy is not a gate: silence inflates it and it does not measure false alarms. It may be reported as a diagnostic.

Two layers, scored separately:
- **Detector.** The evidence rule (Decision 4, rules 1-3) with cooldown, merge, quiet hours and DND turned off. It gives event recall and false alarms.
- **Alert layer.** Cooldown, merge and the rest on top. It gives alerts per conversation and alerts per camera-day. Speech that continues after the cooldown fires again, so a long talk gives about one alert per cooldown period.

Definitions:
- **Detector false alarm:** a detection with no labelled speech within +-3 s.
- **Alert false alarm:** an alert that survived cooldown and merge, with no labelled speech within +-3 s.
- **Camera-hour:** an hour of live, decoded audio. Stream gaps and dropped audio are excluded.
- **Precision** is a corpus statistic (it depends on how many positives the corpus holds). The deployable numbers are false alarms per camera-hour and per camera-day.

Gate semantics:
- Targets marked (provisional) are **report-only until the minimum sizes below are met**: the report shows the value and its interval and claims no pass, no documentation or UI states an accuracy, and the opt-in carries an "Experimental" label.
- After the minimum sizes are met, the same targets are gates for removing the label.
- A hypothesis number never appears in a user-visible string until a benchmark row fills it.

Consent and storage:
- Every speaker gives written consent: voice used for testing, kept locally, deletable on request. No minors, no strangers, no neighbours.
- Clips come from the owner's own cameras and from consenting volunteers.
- The corpus, its manifest and the scoring tool live outside the public repo. The repo holds only synthetic unit tests. The corpus gate is a recorded release check.

Lock and split:
- The manifest lists every clip with a SHA-256, speaker id, session id, camera model, codec, placement and labels. It is frozen and version-tagged before any tuning.
- Tuning uses a dev split. The test split is scored once per release candidate. Using the test split to tune means a new corpus version.
- Speakers are kept apart from sessions: no speaker appears in both dev and test, and no session (one camera placement on one day) spans both splits.

Strata (each reported on its own):
- codec: G.711 (PCMU/PCMA, 8 kHz) and AAC (about 16 kHz);
- placement: indoor and outdoor;
- at least two camera models;
- speaker distance: near, mid, far.

Negative classes (each reported on its own):
- silence and room tone;
- fans and air conditioning;
- rain and wind;
- traffic;
- media speech (TV and radio);
- music;
- pets and baby cry;
- door and household clatter;
- PTZ motor during a sweep;
- the camera's own speaker playback (talk echo);
- clipped or undecodable audio.

Labelling rules:
- A speech event is at least 0.5 s of intelligible human speech from a live person in the room or yard. Events within the 10 s merge gap are one event.
- TV and radio speech is a negative (class "media speech"), not an event.
- Two labellers work independently. A third decides disagreements. Cohen's kappa is reported.
- Reference text for WER/CER comes from two transcribers, normalised the same way (see "What the minimum sizes can and cannot prove").

Intervals and cells:
- Events from a few speakers and sessions are not independent. Intervals come from a bootstrap that resamples by speaker or session. Wilson (recall, precision) and exact Poisson (rates) are shown beside them only as a lower-width reference.
- A cell with fewer than 30 events or 2 h of negatives is reported as a count only. No bound is claimed on it. The strata above multiply into more cells than the corpus fills; the report lists which cells carry a bound.

Reported for every run, with sample counts and 95% intervals:
- event recall (an alert within 3 s of the event start);
- detector false alarms per camera-hour, per negative class and per stratum, and alert-layer false alerts per camera-hour and per camera-day (pooled);
- precision (a corpus statistic only);
- WER and CER, per codec and overall;
- latency: p50 and p95, utterance end to toast, and utterance end to caption, under 1, 2 and 4 competing streams;
- counts: events, speakers, sessions and camera-hours per stratum.

Provisional targets (hypotheses until the first corpus run sets a baseline; they become gates only once the minimum sizes are met):
- Minimum size: 100 positive events per codec stratum, at least 8 test speakers, 24 camera-hours of negative audio and 8 h of media audio.
- Event recall at least 90% (lower bound of the interval at least 80%), on the detector layer.
- False alarms at most 0.5 per camera-hour for each non-speech class and at most 1 for media speech, on the detector layer.
- WER at most 15% on the 2 h caption set.
- User-level bar, alert layer: at most 1 false alert per camera-day.
- A larger set (100 camera-hours of negative audio) is required before any change to default-on. It is too heavy for a v1 gate on a feature that is off by default.

What the minimum sizes can and cannot prove (exact Poisson, upper limit of the two-sided 95% interval; with 0 events the limit is 3.69 events divided by the hours):

| Negative audio with 0 false alarms | Upper bound on the rate |
|---|---|
| 8 h | 0.46 per hour |
| 24 h | 0.15 per hour |
| 100 h | 0.037 per hour (0.9 per camera-day) |

- The 0.5 per hour target can be claimed only on the pooled 24 h set, and the 1 per hour target only on the 8 h media set. On the pooled set at most 5 events (upper limit 0.49 per hour) still meets 0.5. On the media set at most 2 events (upper limit 0.90 per hour) still meets 1; 3 events (1.10) does not. A single class with a few hours has no bound of its own. It is reported as a count (see "Intervals and cells").
- The user-level bar of 1 false alert per camera-day needs 100 camera-hours with 0 false alerts (0.037 per hour is 0.9 per day). That is the default-on bar. The v1 opt-in feature needs only the pooled bounds above, and carries the "Experimental" label until they are met.
- Whisper-style WER on Vietnamese: lowercase, Unicode NFC, diacritics kept, numbers written as words, punctuation removed. Report syllable WER and CER (Vietnamese words are space-separated syllables), each with the bootstrap-by-speaker interval.
- Per-token confidence is shown only if the S6 engine exposes it. Nothing in the plan depends on it.

## Hypotheses to confirm

Every number below is a starting guess, not a measurement. Each needs the named procedure before it becomes a gate. Every benchmark report records: CPU model, RAM, Windows build, audio device, camera model and codec, corpus version.

| Number | Where | Benchmark procedure |
|---|---|---|
| 6 dB P90-P10 spread for steady noise | D4 | Measure level spread in labelled steady-noise and speech windows; confirm separation on the locked corpus |
| 200 caption lines, 160 chars per line, 16/64 KiB | D5, AUD-32 | Run the corpus captions for 1 h on 1 and 4 cameras; check that the ring stays inside the byte cap and that nothing useful is lost at the line cap |
| 30 s segment cap | D2, threat model | Replay the longest corpus speech; check latency and expiry; confirm a hostile 10-minute stream stays bounded |
| 250 MB RAM for 1 camera | AUD-23 | Peak working set, 30 min of captions, STT model loaded, on a 4-core and an 8-core PC |
| 30-80 MB installer growth | D3, AUD-28 | Build the MSI with each STT candidate; report the size difference from the S6 link audit |
| 1.2 s duck, 1.5 s restore | AUD-01, AUD-02 | Loopback capture of a reference tone, 20 runs per policy on Windows 10 and 11; report p95 |
| 20 dB echo reduction | AUD-26 | Play a reference signal through speakers at 50% volume with the AEC on and off; measure echo return loss |
| 1.5 s speech in a 3 s window, 60 s cooldown, 10 s merge | D4 | Sweep on the dev split; pick the point that meets the provisional recall and false-alarm targets |
| Queue of 8 packets, 60 s noise floor | D1, D4 | Stall the worker for 30 s; check drops, recovery and that no packet blocks demux |
| Real-time factor 0.8, 3 and 8 pending jobs, 20 s expiry | D2, AUD-31 | 1, 2 and 4 cameras speaking at once on the corpus; record RTF, backlog and latency |
| Per-camera cost (0.5% / 1%, 1 MiB / 3 MiB, +15 MB, +1% core) | D1, AUD-11, AUD-14 | Process counters for 1 h per codec, with and without `keep_stream`, against the Eco baseline |
| Status publish 4 Hz, only while Settings shows the camera | D1 | Repaint and CPU cost with 1 and 16 cameras and the Settings page open; check that nothing publishes when it is closed |
| 10 s no-audio timeout | D1 | Cameras with a silent track versus no track; check the status flips once and does not flap |
| 320 x 180 px minimum tile for the caption overlay | D5 | Render captions at 100%, 125% and 150% scaling; the smallest size where two lines stay readable |
| `threshold_step` of 3 dB, cap 2, 7-day decay | D4, AUD-21 | Replay a corpus night with simulated taps; check recall stays above the target at the cap |
| Counters kept 30 days | D4 | Size of the counter file after 30 days with 16 cameras |

Rule for all rows: a number from this table does not appear in a user-visible string, the Settings text or the documentation until a benchmark row fills it.

## Privacy and threat model

This ADR makes no legal conclusion. It describes behaviour. For the legal basis:
- `DISCLAIMER.md` (lines 49-64) names Law 91/2025/QH15, Decree 356/2025/ND-CP and the GDPR, and warns that sound-recording rules vary.
- The consent and recording wording needs the counsel review (owner decision 5). Counsel confirms the citations and the consent text. That approval is a prerequisite for any release that contains a control which enables analysis. Until it is given, the wording is the `DISCLAIMER.md` wording and nothing stronger, and the controls are not released.

Placeholder wording (this is not approved text: counsel replaces it before the opt-in ships, owner decision 5):
- **Per-camera scope line**, shown under the switch: "Turn on for <camera>: Peeper analyses this camera's audio on this PC and does not save it by itself."
- **DISCLAIMER line**, shown once in the first-use dialog for captions: "Recording rules differ by place. See the warning in the Peeper DISCLAIMER."
- **Operating-system memory note**, shown with the caption button: "Audio is processed on this PC and dropped at once. The operating system may still keep data in memory (crash dumps, page files). Peeper only counts, with no content."

Three activities, kept apart, each with its own switch and its own `PRIVACY.md` paragraph:
- **Audio analysis:** audio is decoded and scored in RAM, then dropped. Per-camera opt-in.
- **Audio recording:** the existing recorder. Unchanged by this ADR.
- **Saving transcripts:** only when the user saves one (Decision 5).

Release gate: the `PRIVACY.md` "Audio analysis" update and the counsel approval (owner decision 5) both come before any release with a control that enables analysis. The S2 release checklist blocks on both. `PRIVACY.md` today says only that there is no telemetry and no crash reporting (`:9-10`); it has no audio, crash dump or page file text, so these are new statements, not corrections.

Defaults: everything off, local only, no audio and no transcript text kept automatically, nothing uploaded. Peeper does keep metadata: the last transcript folder, the paths of transcripts the user saved, and the audio-free counters (Decision 4). The privacy text says so. Cameras can pick up visitors and neighbours (`PRIVACY.md:131-134`, `DISCLAIMER.md`).

| Threat | Mitigation |
|---|---|
| Mic stays open after talk | One capture owner, closed at talk end, mic-on indicator |
| Transcript leaks (logs, MCP, config) | RAM ring with caps; logs hold counts only; MCP returns the kind only |
| Transcript in an OS crash dump, hibernation file or page file | Not controllable by Peeper. PRIVACY.md does not say this today; the required update adds it. Peeper writes no crash reports of its own; if that changes, the ring is excluded and a test proves it |
| Upload without consent | No cloud in v1; later only per camera, with consent, VAD-gated |
| Crafted audio from a hostile camera | Bounded queue, segment cap, bounded STT backlog with expiry, model output never runs as a command |
| Analysis switched on by an upgrade | Per-camera opt-in that defaults false; tests on fresh and upgraded files |
| Saved transcript forgotten on disk | Confirmation on save, tracked paths, "Delete saved transcripts" |
| Journal tampered or stale (option B only) | Per-user AppData, endpoint + session id validated, volume clamped 0-1, never raised above the original |
| Recording third parties | Consent and disclaimer text; counsel approval (owner decision 5) before a release can enable analysis |
| Audio-free counters or saved paths identify activity | Counters are integers and histograms only, local, 30 days, exported only on user action; saved paths are listed in the privacy text |

### Legal pre-check (pending counsel review)

A research pre-check was done on 2026-12-13. It is not legal advice, and counsel review (owner decision 5) is still required before the speech opt-in ships. The facts it recorded:
- **Legal basis.** Law on Personal Data Protection 91/2025/QH15 and Decree 356/2025/ND-CP, both in force from 1 January 2026. They replace Decree 13/2023/ND-CP as the reference.
- **Model licences.** whisper.cpp, OpenAI Whisper weights and Silero VAD are MIT; sherpa-onnx is Apache-2.0; PhoWhisper is BSD-3-Clause. These permit bundling in the installer.
- **THIRD_PARTY_NOTICES duty.** The installer and the repo carry the licence text for each MIT, BSD-3-Clause and Apache-2.0 component (with the copyright lines and any NOTICE file), and the source URL and SHA-256 of each model. Model provenance is recorded as in AUD-28.
- **No non-commercial or no-derivatives models.** Peeper never bundles, converts or test-ships a model under a non-commercial or no-derivatives licence, or anything derived from one. It never ships a model whose licence has not been checked.
- **Opt-in constraints for speech detection and captions.**
  - Off by default. It is turned on per camera with an explicit action: no pre-ticked box and no global switch.
  - The confirmation text says that it listens to everyone near the camera, and that the user must inform those people where the law requires it. The duty to inform stays with the user; Peeper cannot collect consent from passers-by.
  - A tile indicator shows whenever analysis runs.
  - Saving a transcript is a separate confirmation.
- **Open points for counsel.** Whether a household exemption applies, the position of the developer of local-only software, whether never-saved live captions fall under the Penal Code provision on listening to or recording conversations, whether speech-to-text without speaker identification is biometric data, and what applies to EU users. All of these are unresolved.

## Consequences

Good:
- B1 and B3 can ship without a new ML runtime.
- B3 may be crash-safe with almost no code, under the tested policies.
- Hidden and Eco alerting becomes an explicit, measurable choice instead of an implied promise.

Costs:
- Background watch keeps streams open.
- A THIRD_PARTY_NOTICES entry for every bundled model and runtime (see the legal pre-check above).
- Speech-to-text adds installer size (hypothesis 30-80 MB). It may add a second ML runtime. Whether ORT is static, a DLL, or a build-time download is decided by the S6 link audit, and then the ADR-0025 addendum is decided (Decision 3).
- A per-camera opt-in adds a new `[audio]` config table.

Risks:
- The best Vietnamese model's licence: the 30M zipformer is excluded, so accuracy rests on the permissive candidates.
- 8 kHz G.711 accuracy.
- Silero loading in tract.
- The Windows ducking spike (S1): policy, stream category, and the hung-process limit.
- The corpus costs consent work before any gate can pass.

New config fields: one `[audio]` table, defined in Decision 4 (the only definition). i18n catalogues are size-capped, so the strings stay short.

## Feature list

A number marked (provisional) is report-only until the Decision 8 minimum sizes are met. A number marked (hypothesis) needs a benchmark row first. Neither appears in a user-visible string before then.

| ID | Feature | Done means | Acceptance check | Slice |
|---|---|---|---|---|
| AUD-01 | Other apps quieter during talk | Music drops while talk is held, as the Windows policy says | Per policy, other-app output within: mute all at most 5%, reduce 80% at most 30%, reduce 50% at most 60% of the start level within 1.2 s (hypothesis); "do nothing" shows no drop. Windows 10 and 11 | S1 |
| AUD-02 | Restore after talk | Sound returns to normal | Per policy, within 1.5 s (hypothesis) of talk end, levels within 1% of before | S1 |
| AUD-03 | Restore after a crash | Killing Peeper mid-talk does not leave apps quiet, under the tested policies | Per policy (mute all, 80%, 50%, do nothing) on Windows 10 and 11, 10 runs each: after `taskkill /f`, levels within 1% of before within 2 s, without restarting Peeper. Not claimed for untested policies or a hung process. If restore must hold whatever the policy: B+C with kill/restore tests | S1 |
| AUD-04 | Own audio not ducked | Camera listen audio stays at its level | The listen sink's level is measured first. If it ducks, the `SetDuckingPreference` opt-out (Decision 6, step 4) is applied. Peeper session unchanged in 20 of 20 runs, in half duplex and with a second tile playing | S1 |
| AUD-05 | Ducking setting explained | Settings > Video and sound shows that it follows Windows | Line and link present in en and vi, in the Video and sound section (no Audio section exists); ships only after AUD-01 to AUD-03 pass | S1 |
| AUD-06 | Mic-on indicator | The user always sees a live mic | On within 200 ms of capture start, off within 200 ms of stop | S1 |
| AUD-07 | Speech alert on an open stream | Toast "Speech detected at <camera>" | On the locked corpus, indoor G.711 and AAC strata, tile muted: event recall at least 90% (provisional), latency to toast p95 reported; sample counts and intervals shown | S2 |
| AUD-08 | Off by default, also after an upgrade | A fresh or upgraded install analyses nothing | Fresh, v1, v2 and `off_kinds`-carrying config files all load with every camera `speech = false` and `captions = false`; 0 subscribers, 0 analysis threads, 0 `Speech` alarms | S2 |
| AUD-09 | Status when not analysing | Settings shows why a camera is not analysed, never "armed" when it is not | Each `AnalyzerStatus` state (Decision 1) is reached by a test: not streaming, no audio after the timeout, unsupported codec, model failed, reconnecting, degraded; correct status in 10 of 10 hide/Eco transitions. Busy microphone is not a state (it folds into `Failed`) | S2 |
| AUD-10 | Cooldown and merge | One conversation gives one toast per cooldown window | At most 1 toast per 60 s across a 10-minute talk. Speech continuing past the cooldown may fire again (about one per 60 s). Scored on the alert layer, not the detector | S2 |
| AUD-11 | Cost on an open stream | No visible slowdown | G.711: under 0.5% of one core and 1 MiB per camera. AAC: under 1% and 3 MiB per camera (hypotheses; separate pass criteria per codec) | S2 |
| AUD-12 | No audio or text stored by Peeper | Nothing automatic in app-managed files or logs, except a transcript the user saves, saved-path metadata and audio-free counters | grep of data dir and logs after 1 h: 0 audio files, 0 transcript strings; the counter file holds integers only; the privacy text names the metadata, and names OS crash dumps and page files as outside Peeper's control | S2 |
| AUD-13 | Background watch | Alert while hidden or Eco is on | Event recall at least 90% (provisional) on the corpus with tile hidden, window away, Eco on | S3 |
| AUD-14 | Background cost | Eco stays light | Under +15 MB WS and +1% of one core per watched camera (hypothesis) | S3 |
| AUD-15 | Silero VAD | Fewer false alerts than energy VAD at equal recall | On the locked corpus, detector layer, paired against the energy baseline: false alarms per camera-hour lower at the same event recall; loads in tract. Frame accuracy reported as a diagnostic only | S4 |
| AUD-16 | Noise-floor robustness | Fans, rain and traffic do not alert | Detector layer: at most 0.5 false alarms per camera-hour pooled over those classes, at least 24 camera-hours of negative audio, bootstrap intervals shown (provisional). A class with a small cell is reported as a count | S4 |
| AUD-17 | TV/radio: measured, not filtered | The false-alarm rate on TV and radio is known and told to the user. No classifier in v1 | Report only: detector false alarms per camera-hour on at least 8 h of media audio (target at most 1, provisional; 2 events in 8 h is the most that still bounds it at 1); event recall reported on the same run; Settings text says TV can trigger alerts. No UI claims a TV/radio filter | S4 |
| AUD-18 | Sensitivity presets | One control per camera | High: event recall at least 95%. Balanced (`normal`, the default): event recall at least 90% and at most 0.5 false alarms per camera-hour on the same corpus (provisional). Low: at most 0.25 false alarms per camera-hour on the same corpus (provisional); precision reported for each preset. Default-on needs 100 camera-hours with 0 alert-layer false alerts (upper limit 0.037 per hour, 0.9 per camera-day); not required for the v1 opt-in | S4 |
| AUD-19 | Quiet hours | No alert inside the window | 0 toasts inside the window in a 24 h run | S5 |
| AUD-20 | Outdoor defaults | Outdoor cameras start with a strict preset | Opting in a camera marked outdoor preselects the strict preset and shows the note; nothing is analysed before the opt-in | S5 |
| AUD-21 | "Not speech" feedback | One tap on the alarm card makes that camera less sensitive, and can be undone | `threshold_step` rises by one (3 dB, hypothesis) per tap up to 2; decays after 7 days (hypothesis); reset in Settings; the in-app Notice has one Undo button and an undone tap changes nothing and is not counted; no OS-toast button in v1 | S5 |
| AUD-22 | Local captions | Vietnamese text under the tile | On the locked caption set: WER at most 15% (provisional), CER reported, per codec. Latency from utterance end, in the under-3 s bucket: p95 within 2.5 s (hypothesis); longer utterances are reported in the 3-10 s and over-10 s buckets; a skipped job shows a marker | S6 |
| AUD-23 | Caption cost | The PC stays responsive | Aggregate RTF at or below 0.8; RAM under 250 MB for 1 camera (hypotheses) | S6 |
| AUD-24 | Save transcript on demand | Text is written only when asked | File appears only after the confirmation and the Save dialog; none otherwise; "Delete saved transcripts" removes exactly the files Peeper wrote, after a confirmation | S6 |
| AUD-25 | Cloud consent (later) | No audio leaves before consent | Packet capture shows 0 bytes to the provider before consent | S7 |
| AUD-26 | Echo control | Full duplex without echo on speakers | Echo reduced by at least 20 dB (hypothesis) at 50% speaker volume, no clipped near-end speech | S8 |
| AUD-27 | EZVIZ talk | Talk works on EZVIZ | Voice heard on the camera in 5 of 5 attempts | S9 |
| AUD-28 | Licences and privacy docs | Notices, `cargo deny` and PRIVACY.md updated | `cargo deny` clean; every model pinned by SHA-256 and listed; PRIVACY.md "Audio analysis" section merged, and counsel approval (owner decision 5) recorded, before a release that can enable the opt-in | S2, S6 |
| AUD-29 | Analyzer tap lifecycle | The analyzer works without the listen path and never blocks the demux | Subscriber sits between the recorder push and the listen gate (`pipeline/mod.rs:248-258`). Tests for muted, unmuted, hidden (with and without `keep_stream`), teardown, reconnect and no listen client pass; captions only: subscriber and VAD run and 0 `Speech` alarms; with a stalled worker, demux push p99 under 1 ms and drops counted; the analyzer opens no output device | S2 |
| AUD-30 | Speech routing | Speech is never shown as Sound or Person | Tests: own `as_str`, label and Settings row; mobile maps to `Other`; `sweep_cannot_cause(Speech)` is false while `Person` is true; no `Sound` or `Person` count or icon changes on a `Speech` alarm | S2 |
| AUD-31 | STT scheduler | Fair, bounded, cancellable | With 1, 2 and 4 cameras: round-robin shown by job order; backlog never above 3 per camera and 8 total; expired and dropped jobs leave a "skipped" marker; camera stop or cancel discards its queue and any late result; every caption line carries the right camera; p50 and p95 latency reported per camera count | S6 |
| AUD-32 | Caption ring bounds and clearing | Text is capped and cleared | Ring never above the line, length and byte caps in a 1 h soak; clears on each trigger listed in Decision 5; no caption text in `AlarmView.detail`, logs or MCP output; the privacy text names OS crash dumps, hibernation and page files as outside Peeper's control (Peeper writes no crash reports today) | S6 |
| AUD-33 | Stream category and flags verified | The spike shows what triggers Windows ducking | The S1 report lists the real category, flags and role for the capture and playback streams, and the smallest setting that ducks, on Windows 10 and 11 | S1 |
| AUD-34 | STT runtime link audit | The runtime linkage is a fact, not an assumption | The S6 report covers pinned revisions, link directives, DLL or not, build-time downloads, exe and MSI size, and notices, for each candidate; the ADR-0025 addendum decision follows from it | S6 |
| AUD-35 | Corpus and report | Every gate has evidence | Corpus locked with a manifest hash; speakers kept apart from sessions; strata and negative classes as in Decision 8; the report scores detector and alert layers separately and gives recall, false alarms per camera-hour by class and per camera-day, precision (corpus statistic), WER/CER, latency and sample counts with bootstrap intervals; cells under 30 events are counts only | S2, S4, S6 |
| AUD-36 | Hypotheses measured | No guess is shipped as a gate | Each row of "Hypotheses to confirm" has a measured value with its rig recorded, or is replaced by one; no hypothesis number appears in a user-visible string before then | S2, S6 |
| AUD-37 | Status channel to Settings | The UI shows live analyzer state without cost | `AnalyzerStatus`, `CaptionStatus`, `speech_share` and SNR margin reach Settings through a low-rate snapshot (4 Hz, hypothesis), only while Settings shows that camera; 0 publishes with Settings closed; the meter marker sits at 50 + 10 x `threshold_step` percent (labelled "Needs N %") | S2 |
| AUD-38 | Audio-free counters | Tuning evidence exists without storing audio | Counter file has integers and histograms only, no text and no waveform; per-camera per-day values for the list in Decision 4; 30-day expiry; export only on a user action; undone taps not counted | S2 |
| AUD-39 | Caption states and failures | A user sees why captions are missing | Tests reach `Loading`, `ModelFailed` (with Retry and the energy-VAD fallback for speech), `Busy` (second camera), `Empty(reason)`; an unsupported codec gives `UnsupportedCodec`, not silence; the overlay shows only on tiles of 320 x 180 px or more (hypothesis) | S6 |
| AUD-40 | Settings placement | Controls sit where Settings already puts them | Speech row and per-camera controls in Settings > Notifications; ducking line and transcript save/delete in Settings > Video and sound; no "Audio" section is added | S2, S6 |

## Owner decisions (2026-12-13)

All seven questions were answered with the recommended option A.

1. **Speech-to-text licence: A.** Test and ship only models with permissive licences, such as whisper.cpp. The non-commercial, no-derivatives Vietnamese model is not used.
2. **Background stream: A.** A watched camera may keep its stream open when its tile is hidden or Eco is on, per camera, with a bandwidth and CPU note in Settings. The `background` switch is enabled when S3 ships. The Eco cost limit in Decision 1 still applies.
3. **Cloud speech-to-text: A.** None in v1; local only. A later ADR if needed.
4. **EZVIZ talk: A.** Not now; revisit after S6.
5. **Counsel review: A.** Counsel approval of the consent and recording wording is required before the speech opt-in ships in a release. A legal pre-check is pending. The placeholder wording above stays a placeholder until then, and the S2 release checklist blocks on it and on the `PRIVACY.md` update.
6. **Captions model delivery: A.** The model is bundled in the installer when captions ship. Peeper still downloads nothing at run time.
7. **Crash restore: A.** Use the Windows ducking policy only. Its limits are shown in Settings. Peeper does not restore other apps' audio itself (no journal, no watchdog helper).

## Follow-ups outside this ADR

These are not part of this change and are tracked in `docs/STATUS.md`:
- `PRIVACY.md`: add the "Audio analysis" section (including OS crash dumps, hibernation and page files, the saved-path metadata and the audio-free counters) before any release with a control that enables analysis.
- ADR-0025: the addendum on the speech runtime, after the S6 link audit.
- Other ADRs that this ADR touches (the notification kinds list and the alarm routing) get their amendment notes when S2 starts.
