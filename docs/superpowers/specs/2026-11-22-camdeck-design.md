# CamDeck: design (v1)

- Date: 2026-11-22
- Status: approved for implementation planning; revised 2026-11-22 after the antigravity and opencode design reviews (disposition in §13)
- Inputs: `docs/recon/*.md` (merged recon), the owner brief and AGENTS.md
- Companions: `docs/architecture.md`, `docs/bridge-protocol.md`, `docs/adr/0001…0011`

Citation style: `[file §n]` refers to `docs/recon/<file>.md`.

## 1. Intent

The goal is a small, fast Windows viewer for the owner's IP cameras (EZVIZ H8c today, Imou/Dahua next) that replaces EZVIZ Studio for daily LAN viewing. Studio uses 752 MB on disk, and about 70 % of that has nothing to do with RTSP. It also ships 32-bit CEF, three media stacks, TRACE logs by default and a packet-capture driver ([ezviz-studio-inspection §3, §5]). The H8c already speaks RTSP, ONVIF PTZ and sub streams locally ([ezviz-studio-inspection §0], [ezviz-protocols §1, §2]), so a viewer built only on open standards can do everything the owner uses Studio for.

## 2. Goals (v1, measurable)

| # | Goal | Measure |
|---|---|---|
| G1 | Low memory | Private working set under 120 MB with 2 live 2K streams after 60 s (raised from 80 MB on 2026-11-23 after S1, ADR-0005 addendum) |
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
- Changing camera settings, such as enabling RTSP. CamDeck never changes camera settings or asks the owner to disable encryption; camera encryption stays ON and the user enters the verification code (see `2026-11-24-ezviz-account-design.md` §2).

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
   - **EZVIZ onboarding hint**: enable RTSP in LAN Live View, keep Image Encryption ON, and enter the 6-character verification code as the password/decryption key (updated per owner decision in `2026-11-24-ezviz-account-design.md` §2).
2. **Live grid**
   - 1, 4, 9 or 16 tiles.
   - Main or sub stream picked by tile size, switched make-before-break.
   - Reconnect with backoff, 1 s up to 30 s, driven by one tile state machine that also handles bridge `expiresAt` refresh and bridge restarts (architecture §4.9).
   - Double-click a tile to show it fullscreen.
3. **PTZ**
   - On-screen pad and zoom using ONVIF ContinuousMove/Stop (repeated while held, with a timeout as the safety net).
   - Presets list and goto, shown only if probed as supported ([imou-protocols §2]: presets can be unreliable).
4. **Snapshot** of the latest decoded frame at full stream resolution (not the tile-sized display buffer), encoded to JPEG with FFmpeg and saved to the snapshot folder. A device-side snapshot is used when probed.
5. **Config**
   - `config.toml` and `layout.toml` in `<DataDir>`.
   - One-time EZVIZ Studio importer for names, layout and the photo path, read from Studio's INI/XML settings. IPs come from matching serial numbers against WS-Discovery and ONVIF GetDeviceInformation; unmatched cameras get a manual IP field. It never reads the LocalDB and never imports secrets ([ezviz-studio-inspection §4], architecture §6.3).
6. **Logging** with `tracing`: INFO by default, daily rotation, 7 files kept, secrets redacted.
7. **Bridge platform**
   - The `camdeck-bridge` crate (wire types plus the supervisor in module `host`).
   - The `camdeck-bridge-testkit` crate: the `camdeck-bridge-fake` reference bridge and the 12-check `camdeck-bridge-conformance` tool, run in CI (ADR-0011).
   - No vendor bridge ships.

UI language is Vietnamese. Code, logs and docs are in English (AGENTS.md).

## 7. Architecture summary

See `docs/architecture.md`. It covers the crates (`camdeck-core`, `-media`, `-lan`, `-bridge`, `-config`, `-app`, `-bridge-testkit`, plus the `camdeck-tests` integration crate in `tests/`), the capability traits, the media pipeline and render path, GPU device loss, the tile state machine, the bridge host, config, secrets, errors, logging and tests. Decisions are recorded in ADR-0001 to ADR-0011.

## 8. Installation and runtime layout

- **Build machine** (owner rule: all software on E:)
  - Rust: `E:\Applications\Rust`.
  - LLVM: `E:\Applications\LLVM`.
  - MSVC Build Tools: on E:.
  - FFmpeg (LGPL shared, BtbN) and MediaMTX: the repo's git-ignored `tools/` folder.
  - Details: architecture §9 and ADR-0001.
- **App**: a portable folder or an installer, at a path the user chooses. The default suits an E: drive, for example `E:\Applications\CamDeck`. The folder holds `camdeck.exe`, the FFmpeg LGPL DLLs (kept replaceable) and an optional `bridges\` subfolder. In the default portable layout it also holds the `data\` folder (see Runtime data).
- **Runtime data**: `<DataDir>` = `CAMDECK_HOME` if set, else `<install dir>\data` (default `E:\Applications\CamDeck\data`). Owner decision 2026-11-22: nothing CamDeck writes goes on C:; no `%APPDATA%`/`%LOCALAPPDATA%`; if `<DataDir>` is not writable CamDeck shows the path and exits. It holds config, layout, the import marker, `logs\` and `bridges\<id>\`. Secrets are kept only in Windows Credential Manager.

## 9. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| H8c firmware lacks ONVIF (needs ≥ V5.3.8) or has RTSP off | No PTZ or discovery; no video | Manual add with preset URLs; onboarding hint; owner runs the device checklist ([ezviz-protocols §1.1, §7]) |
| Image Encryption kept ON by owner | Encrypted stream payload | Owner keeps encryption ON and enters the 6-character verification code (`2026-11-24-ezviz-account-design.md` §2); detect undecodable payload on LAN RTSP → hint, and decrypt with the verification code on the EZVIZ stream path |
| Non-standard EZVIZ SDP/timestamps break retina | No video on H8c | Quirk flags as data; avformat fallback if needed (ADR-0004, [ezviz-protocols §1.3]) |
| glow has no zero-copy D3D11 path | RAM/CPU over budget | Tile-sized readback by default, CPU decode fallback, optional `WGL_NV_DX_interop2` only if S1 shows readback CPU > 10 %. Never wgpu (idle cost alone breaks G1). A native D3D11 surface is the owner-gated escalation (ADR-0005) |
| RAM target not met | G1 fails | S1 is task 1 with a go/no-go table: ≤ 65 MB go, 65–80 MB apply the knobs in order (queue depth, `extra_hw_frames`, sub streams, allocator), > 80 MB after knobs stop and ask the owner (architecture §4.6) |
| GPU device loss (TDR, driver update, sleep, hybrid GPU switch) | Frozen or black tiles | `DeviceManager` detects loss, recreates the device and reopens hw tiles; after repeated failures tiles drop to the CPU path. Fault-injection tests (architecture §4.8, ADR-0009) |
| No D3D11VA (WARP, missing HEVC profile, CI) | No video | Runtime path selection per stream with CPU fallback; CI runs the CPU path (ADR-0005, ADR-0009) |
| Credential Manager unavailable or locked | No authenticated streams | `SecretStoreUnavailable` tile state with 60 s retry; session-only password entry; never a file fallback (ADR-0007) |
| ONVIF presets/RelativeMove unreliable on Imou | Broken controls | Probe and hide; continuous-only PTZ path is the baseline ([imou-protocols §2]) |
| keyring concurrent write bug | Lost secret | Serialize writes (ADR-0007, [rust-stack "Secrets"]) |
| Studio stores IPs only in its LocalDB | Import without IPs | Do not read the LocalDB. Match serials via WS-Discovery/ONVIF; manual IP for the rest ([ezviz-studio-inspection "Open items"], architecture §6.3) |
| LGPL compliance | Licence breach | Dynamic DLLs only, notices shipped, cargo-deny gate ([rust-stack "License notes"]) |

## 10. Left to builders (decide during implementation, within the architecture)

- Exact egui widget layout, icons, the Vietnamese strings, and the keyboard shortcuts.
- Internal module structure inside each crate, and the names of private types.
- Exact retina session options for each quirk flag, chosen after the on-device check.
- Nothing in the JSON Schema: it is generated from the Rust types with `schemars` (ADR-0011); the types must match `docs/bridge-protocol.md`.
- Installer technology (MSI or zip) and update mechanism. v1 can ship as a portable zip.
- Knob tuning within the S1 go/no-go table (architecture §4.6). Leaving the table's bounds goes to the owner (§12).

## 11. Implementation order

1. **Owner action (before any code):** run the H8c on-device checklist ([ezviz-protocols §7]: firmware version, enable RTSP while keeping camera encryption ON and using the verification code, ONVIF reachable, sub-stream codec) and the GPU/driver characterisation: GPU model, driver version and date and WDDM version from `dxdiag`; whether the PC has a hybrid (integrated + discrete) GPU; supported D3D11VA decoder profiles (H.264, HEVC Main and Main10) from DXVAChecker or `ffmpeg -hide_banner -init_hw_device d3d11va -hwaccels`.
2. **Task 1: spike S1.** retina → D3D11VA → VideoProcessor → readback → egui with two 2K tiles on the owner's PC, on both decode paths. Go/no-go per architecture §4.6 and ADR-0005. Nothing else starts until S1 says GO.
3. Then the rest, each step with its tests from architecture §8: core and secret store, config, lan, media hardening (path selection, device loss, tile state machine), bridge and testkit, app.

## 12. Owner decisions

These items need the owner. None of them blocks v1, except item 7 if S1 triggers it.

1. **Cloud bridges (EZVIZ/Imou Open Platform).** ToS and cost: EZVIZ costs $599.99/yr after a 120-day trial, and Imou needs your own appKey ([ezviz-protocols §5.3], [imou-protocols §4], [prior-art-and-bridge-protocol §4]). Deferred until after v1.
2. **DHDiscover / SADP after v1.** Whether to add these vendor discovery protocols as opt-in (ADR-0006).
3. **Third-party bridge distribution.** Which licences are allowed for bridges shipped in `bridges\`, and whether unsigned bridges may run.
4. **Code signing.** A certificate costs money. Without one, SmartScreen warns on first run.
5. **CamDeck's own licence.** Needed before any public release; it must be compatible with the LGPL FFmpeg DLLs.
6. **Runtime data location: DECIDED 2026-11-22.** The owner chose E: (C: is low on storage): `<DataDir>`, default `E:\Applications\CamDeck\data`.
7. **Only if S1 exceeds 80 MB after all knobs:** raise G1, or approve a native D3D11 video surface (ADR-0005 option 5), which changes the UI architecture.

go2rtc-style reverse-engineered sources are not listed: AGENTS.md already excludes them. The on-device and GPU checklist is an owner action (§11 step 1), not a decision.

## 13. Review disposition

Blockers and majors from both reviews are applied in architecture §4.2–§4.9, §5, §6.1–§6.3, §8, `docs/bridge-protocol.md` and ADR-0005, 0007–0011. The table lists each finding and its decision.

| Finding | Decision | Reason |
|---|---|---|
| SecretStore lives in config; media/lan cannot reach it without a config dependency | Applied: trait, `RtspAuth`, `AuthSecret` in core; `InMemorySecretStore` test double (ADR-0007) | Keeps the dependency graph acyclic and testable |
| RTSP source has no username; auth shapes differ between architecture and protocol | Applied: `{username?, credentialRef}` or `{username?, secret}` in both docs | Digest auth needs a username; one shape everywhere |
| Credential Manager unavailable is undefined | Applied: `SecretStoreUnavailable`, 60 s retry, Ephemeral session password, no file fallback | Defined failure mode without weakening G5 |
| Credential size limit, keyring write races | Applied: 2560-byte `TooLarge`, write mutex, target `camdeck/<credentialRef>` | Credential Manager limits and the keyring bug |
| Media depends on egui/glow for upload | Applied: core `DecodedFrame`/`FrameSlot`; app owns GL upload | Media is testable headless |
| No CPU fallback, no runtime path selection | Applied: CPU swscale path; selection order config/env → WARP → device → `CheckVideoDecoderFormat` → first frame | Every machine and CI can show video |
| GPU device loss not handled | Applied: `DeviceManager` with generation counter, recreate, reopen, CPU fallback, `fault-injection` tests (architecture §4.8) | TDR, sleep and driver updates are common |
| RAM table too optimistic; wgpu named as fallback while over budget | Applied: table redone (~68 MB central, < 80 MB external, 60–65 MB internal); wgpu rejected; S1 is task 1 with go/no-go | Contradiction removed; measurable gate |
| Separate reconnect, `expiresAt` and restart logic; replay contradicts "rtsp keeps playing" | Applied: one tile state machine (architecture §4.9); restart replays accounts only, never streams (ADR-0010) | One owner of tile lifecycle; no double opens |
| Conformance check 9 not implementable | Applied: `$/fake.ptzState` with `moving:false` within 1500 ms | Observable from the testkit |
| No initialize timeout | Applied: 10 s, counts as a crash | Hung bridges otherwise block forever |
| Pings kill long `login.*` calls | Applied: any traffic resets misses; none counted during `login.*`; concurrent `$/ping` required | Logins can wait on user QR scans |
| −32601 meaning and DeviceId prefix inconsistent | Applied: −32601 → NotSupported; wire prefix = bridge id, core form `bridge:<wireId>` | One rule in both docs |
| Too many crates (proto/host, fake/conformance) | Applied: `camdeck-bridge`, `camdeck-bridge-testkit` (ADR-0011) | Pairs always change together |
| `Events` trait with no implementor | Applied: removed (ADR-0011) | YAGNI |
| Hand-written JSON Schema | Applied: generated by `schemars` with staleness test | Cannot drift from the types |
| `rusqlite` for the Studio LocalDB | Applied: removed; serial matching via WS-Discovery | LocalDB is not needed and may hold secrets |
| HTTPS ONVIF / TLS stack | Applied: deferred, no TLS features | No target camera needs it |
| Missing deps (sha1, base64, rand, socket2, ffmpeg-sys-next) | Applied (architecture §2) | Required by WS-Security, multicast, FFI |
| GPU/driver unknown before S1 | Applied: characterisation added to the owner checklist (§11) | S1 results depend on it |
| Snapshot resolution unspecified | Applied: full-resolution decoded frame (§6) | Snapshot is for evidence, not display |
| GetStreamUri may embed userinfo | Applied: userinfo stripped, `RtspUrl` rejects it (architecture §3 rule 5) | Secret hygiene |
| PTZ Stop vs repeated moves | Applied: Stop supersedes queued moves | Safety |
| Single-instance mutex | Applied with change: `Local\CamDeck-<sha256 16 hex>` (architecture §6.1) instead of the proposed `Global\` | One instance per user session and per `CAMDECK_HOME`; `Global\` would block other signed-in users |
| Corrupt config, version migration | Applied: `.bak-<timestamp>` (keep 3), migration chain (ADR-0008) | No silent data loss |
| Edit camera, account metadata in config | Applied (architecture §6.1, §8) | Needed for the add/edit flow and replay |
| FFmpeg DELAYLOAD, cold-start target, DLL size 30–40 MB | Applied (architecture §4.7, ADR-0001) | G2 and corrected numbers |
| WS-Discovery NIC choice left open | Applied: all up, non-loopback IPv4 NICs; removed from §10 | Decided |
| Hidden tiles keep decoding; sleep does not reset backoff | Applied: tiles hidden > 10 s pause; resume from sleep resets backoff (architecture §4.3, §4.9) | Anti-goal "no work while invisible" |
| Spawner args, pipe transport ownership | Applied: fixed args; pipe reserved, created by the core, passed as `pipeName` | Bridges never pick their own IPC |
| MJPEG descriptors | Applied: NotSupported in v1 | One media stack |
| Check 6 ambiguity; no tests for invalid JSON and stdin EOF | Applied: check 6 descriptor-only; checks 11 (−32700) and 12 (stdin EOF → exit ≤ 3 s) | Total 12 checks |
| Supervisor tests for timeouts and stderr flood | Applied: init timeout, slow ping in login, blocked stdin, stderr caps (ADR-0009, ADR-0010) | Covers the new rules |
| Defer login/account calls to v1.1 (antigravity) | Declined | The fake bridge exercises them in conformance, so the seam is tested now; no vendor bridge ships |
| Builder questions 1–14 (antigravity) | Answered in architecture and bridge-protocol as listed above | No open builder question remains |
