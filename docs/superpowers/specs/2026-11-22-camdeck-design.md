# CamDeck: design (v1)

- Date: 2026-11-22
- Status: approved for implementation planning
- Inputs: `docs/recon/*.md` (merged recon), the owner brief and AGENTS.md
- Companions: `docs/architecture.md`, `docs/bridge-protocol.md`, `docs/adr/0001…0010`

Citation style: `[file §n]` refers to `docs/recon/<file>.md`.

## 1. Intent

The goal is a small, fast Windows viewer for the owner's IP cameras (EZVIZ H8c today, Imou/Dahua next) that replaces EZVIZ Studio for daily LAN viewing. Studio uses 752 MB on disk, and about 70 % of that has nothing to do with RTSP. It also ships 32-bit CEF, three media stacks, TRACE logs by default and a packet-capture driver ([ezviz-studio-inspection §3, §5]). The H8c already speaks RTSP, ONVIF PTZ and sub streams locally ([ezviz-studio-inspection §0], [ezviz-protocols §1, §2]), so a viewer built only on open standards can do everything the owner uses Studio for.

## 2. Goals (v1, measurable)

| # | Goal | Measure |
|---|---|---|
| G1 | Low memory | Private working set under 80 MB with 2 live 2K streams after 60 s |
| G2 | Fast start | Under 1 s from process start to the first presented window |
| G3 | Isolation | A bridge that crashes, hangs or floods its output never takes down `camdeck.exe` (supervisor tests) |
| G4 | Standard protocols | Live view, PTZ and discovery work on the H8c and on Imou/Dahua using only RTSP, ONVIF and WS-Discovery |
| G5 | No secret leaks | The sentinel-secret test finds no secret in any log, config or data dir |

## 3. Non-goals (v1)

- Recording, playback, cloud playback, motion events UI, two-way audio, audio playback.
- Cloud or P2P access (EZVIZ/Imou Open Platform), and any vendor bridge.
- DHDiscover and SADP.
- go2rtc or any embedded restreamer ([prior-art-and-bridge-protocol §1.4]).
- macOS, Linux, 32-bit Windows, mobile.
- Changing camera settings, such as enabling RTSP or turning off encryption. CamDeck only guides the user to do this in the vendor app ([ezviz-protocols §6]).

## 4. Anti-goals (things CamDeck must never become)

These are derived from what makes Studio heavy ([ezviz-studio-inspection §3]):

- No embedded browser engine, and no web UI inside the app.
- No helper processes per stream (Studio's PlayCtrlProcess). Bridges are the only child processes, and v1 ships none.
- No more than one media stack.
- No TRACE logging by default and no unbounded log folders.
- No kernel drivers, services or packet capture.
- No polling loops that run while nothing is visible.
- No reverse-engineered vendor protocols, and no redistributed vendor DLLs (AGENTS.md).
- No secrets on disk outside Windows Credential Manager.

## 5. Approaches considered

| | A: LAN monolith | B: everything as plug-ins | **C: hybrid (chosen)** |
|---|---|---|---|
| Shape | RTSP/ONVIF code inside the app; no plug-in seam | Every protocol, including LAN, is an out-of-process plug-in | In-process `lan` provider plus out-of-process bridges over camdeck-bridge/1; one core media pipeline |
| v1 effort | lowest | highest | medium |
| RAM | best | worst (one process per brand, IPC) | same as A for LAN cameras |
| Vendor/cloud later | requires core changes | natural | natural; bridges only negotiate, and the core plays the media |
| Crash isolation | n/a | good | good where it matters (third-party code) |

**C is chosen** (ADR-0002). LAN cameras get A's footprint, and vendor support gets B's isolation. This matches prior art: standard protocols in the core and vendor plug-ins outside it ([prior-art-and-bridge-protocol §1.3]). The protocol is defined now, so the seam is tested from day one by the fake bridge and the conformance suite ([prior-art-and-bridge-protocol §2.10]).

## 6. v1 scope

1. **Add a camera**
   - **Manually**: host, RTSP and ONVIF ports, user and secret. The secret goes to Credential Manager.
   - **From WS-Discovery** (ADR-0006).
   - **Presets**: `ezviz-h8c` and `dahua-imou`, plus `generic` ([ezviz-protocols §1.2], [imou-protocols §1]).
   - After adding, the camera is probed through ONVIF (GetCapabilities/GetProfiles/GetStreamUri). If ONVIF does not answer, the preset URL is used ([imou-protocols §6]).
   - **EZVIZ onboarding hint**: enable RTSP in LAN Live View, turn off Image Encryption, and use the 6-character verification code as the password ([ezviz-protocols §1.1, §6]).
2. **Live grid**
   - 1, 4, 9 or 16 tiles.
   - Main or sub stream picked by tile size, switched make-before-break.
   - Reconnect with backoff, 1 s up to 30 s.
   - Double-click a tile to show it fullscreen.
3. **PTZ**
   - On-screen pad and zoom using ONVIF ContinuousMove/Stop (repeated while held, with a timeout as the safety net).
   - Presets list and goto, shown only if probed as supported ([imou-protocols §2]: presets can be unreliable).
4. **Snapshot** of the displayed frame, encoded to JPEG with FFmpeg and saved to the snapshot folder. A device-side snapshot is used when probed.
5. **Config**
   - `config.toml` and `layout.toml` in `%APPDATA%\CamDeck`.
   - One-time EZVIZ Studio importer for names, IPs, layout and the photo path. It never imports secrets ([ezviz-studio-inspection §4]).
6. **Logging** with `tracing`: INFO by default, daily rotation, 7 files kept, secrets redacted.
7. **Bridge platform**
   - The `camdeck-bridge-proto` crate, the supervisor and the `camdeck-bridge-fake` reference bridge.
   - The conformance tool, run in CI.
   - No vendor bridge ships.

UI language is Vietnamese. Code, logs and docs are in English (AGENTS.md).

## 7. Architecture summary

See `docs/architecture.md`. It covers the crates (`camdeck-core`, `-media`, `-lan`, `-bridge-proto`, `-bridge-host`, `-config`, `-app`, `-bridge-fake`, `-bridge-conformance`, plus `tests/`), the capability traits, the media pipeline, the bridge host, config, errors, logging and tests. Decisions are recorded in ADR-0001 to ADR-0010.

## 8. Installation and runtime layout

- **Build machine** (owner rule: all software on E:)
  - Rust: `E:\Applications\Rust`.
  - LLVM: `E:\Applications\LLVM`.
  - MSVC Build Tools: on E:.
  - FFmpeg (LGPL shared, BtbN) and MediaMTX: the repo's git-ignored `tools/` folder.
  - Details: architecture §9 and ADR-0001.
- **App**: a portable folder or an installer, at a path the user chooses. The default suits an E: drive, for example `E:\Applications\CamDeck`. The folder holds `camdeck.exe`, the FFmpeg LGPL DLLs (kept replaceable) and an optional `bridges\` subfolder. It holds no state.
- **Runtime data**: `%APPDATA%\CamDeck`, which holds config, layout, the import marker, `logs\` and `bridges\<id>\`. Secrets are kept only in Windows Credential Manager.

## 9. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| H8c firmware lacks ONVIF (needs ≥ V5.3.8) or has RTSP off | No PTZ or discovery; no video | Manual add with preset URLs; onboarding hint; owner runs the device checklist ([ezviz-protocols §1.1, §7]) |
| Image Encryption on → RTSP payload unreadable | Black tiles | Detect decode failure on a valid session → specific error text ([ezviz-protocols §1.1]) |
| Non-standard EZVIZ SDP/timestamps break retina | No video on H8c | Quirk flags as data; avformat fallback if needed (ADR-0004, [ezviz-protocols §1.3]) |
| glow + D3D11 interop unavailable on the GPU | RAM/CPU over budget | Readback at tile size; spike gate S1 → wgpu (ADR-0005, [rust-stack "What to measure first"]) |
| RAM target not met even after S1 | G1 fails | Queue depth, `extra_hw_frames`, sub streams by default; report to owner before cutting scope |
| ONVIF presets/RelativeMove unreliable on Imou | Broken controls | Probe and hide; continuous-only PTZ path is the baseline ([imou-protocols §2]) |
| keyring concurrent write bug | Lost secret | Serialize writes (ADR-0007, [rust-stack "Secrets"]) |
| Studio LocalDB location unknown | Import without IPs | Candidate paths + file picker; import still brings names/layout ([ezviz-studio-inspection "Open items"]) |
| LGPL compliance | Licence breach | Dynamic DLLs only, notices shipped, cargo-deny gate ([rust-stack "License notes"]) |

## 10. Left to builders (decide during implementation, within the architecture)

- Exact egui widget layout, icons, the Vietnamese strings, and the keyboard shortcuts.
- Internal module structure inside each crate, and the names of private types.
- Picking WS-Discovery multicast interfaces on multi-NIC machines.
- Exact retina session options for each quirk flag, chosen after the on-device check.
- The JSON Schema text (it must match `docs/bridge-protocol.md`).
- Installer technology (MSI or zip) and update mechanism. v1 can ship as a portable zip.
- Spike S1 results and any knob tuning within the documented fallbacks.

## 11. Owner decisions

These items need the owner. None of them blocks v1.

1. **Cloud bridges (EZVIZ/Imou Open Platform).** These are ToS and cost questions. EZVIZ costs $599.99/yr after a 120-day trial, and Imou needs your own appKey ([ezviz-protocols §5.3], [imou-protocols §4], [prior-art-and-bridge-protocol §4]). This is deferred until after v1.
2. **DHDiscover / SADP after v1.** These are vendor discovery protocols, and the question is whether to add them as opt-in (ADR-0006).
3. **go2rtc-style reverse-engineered sources.** These stay excluded unless you revisit the no-RE rule ([prior-art-and-bridge-protocol §1.4]).
4. **Third-party bridge distribution.** Which licences are allowed for bridges shipped in `bridges\`, and whether unsigned bridges may run.
5. **Code signing.** A certificate costs money. Without one, SmartScreen warns on first run.
6. **Logs and caches location.** Per your rule they live in `%APPDATA%\CamDeck`, which is a roaming folder. Moving them to `%LOCALAPPDATA%\CamDeck` would keep them out of roaming profiles; it needs your approval.
7. **Owner action, not a decision.** Run the H8c on-device checklist before implementation starts ([ezviz-protocols §7]): firmware version, enable RTSP, encryption off, ONVIF reachable, sub-stream codec.
