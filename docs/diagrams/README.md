# CamDeck Architecture Diagrams

Standalone, self-contained Archify HTML diagrams (inline SVG, dark/light themes, no external assets) verified against committed repository sources at `dedb3c5` using the Archify `showcase` quality gate (`validate`, `deliver`, `check`, and real-browser `browser-check`).

Open any `.html` file directly in a browser to pan, zoom, toggle theme, inspect verified source citations, or export PNG/SVG.

| # | Diagram | Type | Scope & Key Sources |
|---|---|---|---|
| 1 | [01-system-architecture.html](01-system-architecture.html) | `architecture` | Process & trust boundaries: `camdeck.exe` (`camdeck-app`, `wiring`/`camdeck-core`, `camdeck-media`, `camdeck-lan`, `camdeck-bridge::host`, `camdeck-config`), FFmpeg delay-loaded DLLs + D3D11, Windows Credential Manager + `<DataDir>`, IP cameras / MediaMTX test harness, Job-Object-isolated `camdeck-bridge-ezviz`, `helpers/ezviz-cas`, and EZVIZ Cloud. |
| 2 | [02-ezviz-login-sequence.html](02-ezviz-login-sequence.html) | `sequence` | End-to-end `camdeck-bridge/1` login flow: `login.start` → `login.submit` → EZVIZ MFA (`6002` + `smsCode`) → `complete` → `SecretStore` + `account.connect` → `account.state` → `devices.list` → 2-minute `devices.changed` poll → `watch_cloud` → Bridges UI & tile grid. |
| 3 | [03-ptz-routing-sequence.html](03-ptz-routing-sequence.html) | `sequence` | Serial merge & PTZ routing: ONVIF probe + `serials_match` (exact or ≥8-char suffix tail) + `hidden_bridge_cameras`, `ptz_route` choosing ONVIF `LanDevice` (`PtzQueue`) vs EZVIZ cloud fallback (`PtzController` safety timer), and move/stop pinning (`pin_ptz`). |
| 4 | [04-tile-session-lifecycle.html](04-tile-session-lifecycle.html) | `lifecycle` | Pure tile session state machine (`src/camdeck-media/src/session.rs` + `runner.rs`): all 10 `State` variants (`Opening`, `Live`, `Refreshing`, `Paused`, `Reconnecting`, `DeviceLost`, `SecretStoreUnavailable`, `AuthFailed`, `ProviderUnavailable`, `Closed`) and all 6 `Hint` variants including `Hint::LiveNotSupported` and `Hint::FfmpegMissing`. |
| 5 | [05-remote-live-dataflow.html](05-remote-live-dataflow.html) | `dataflow` | Planned remote live pipeline distinguishing implemented components (`helpers/ezviz-cas` cloud bootstrap, VTM TCP client, IMKH/MPEG-PS/RTP demux, in-band AES-128-ECB decrypt, `AuSink` §7.3 framing, `FrameSlot`/GL tile UI) from planned integration (`stream.open` pipe ACL creation, `camdeck-bridge-ezviz` wiring, `camdeck-media` pipe reader). |
| 6 | [06-playback-sequence.html](06-playback-sequence.html) | `sequence` | End-to-end SD-card playback, seek, LAN guard, and wrong/missing encryption key recovery (`00c0389`): toolbar/tile "Xem lại" → `state::update` / `wiring::apply` → `BridgeDevice::list` (`playback.list`, 60 s) → `ezviz-cas search` → 24h timeline → click/seek → `playback.open` (named pipe, 15 s) → `ezviz-cas playback` + AES-128-ECB → §7.3 pipe records → `TileRunner`/`FrameSlot`, plus `stream.ended(auth)` → `"Nhập mã xác minh"` prompt & `SecretStore`. |

## Graph & Validation Notes

- Codebase orientation used the existing AST knowledge graph (`E:/lethu/LETU/projects/camdeck/graphify-out/graph.json`) via `graphify query`. The optional LLM semantic docs layer was skipped (no Gemini API key set, shared graph lives outside this worktree, and disk is tight).
- Every diagram passed Archify `finalize --quality showcase` (9/9 showcase validation checks, zero warnings, verified source line ranges at commit `dedb3c5`, and real-browser layout/theme checks).
