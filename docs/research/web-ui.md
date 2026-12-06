# Research: Background Mode and Web UI for Peeper

Status: research (2026-12-05). No code changed.

> Superseded for MCP by ADR-0047: agents now connect over the in-process HTTP server (`docs/mcp.md`).

## 1. Problem

Today Peeper is a desktop window (`peeper.exe`). When closed, scheduled PTZ presets (`ADR-0029`), local object detection (`ADR-0025`), and MCP access (`ADR-0038`) all stop. The owner wants to explore running Peeper in the background (Windows system tray or service) and serving a web UI so cameras can be viewed and controlled from any browser on the LAN—while staying lightweight (**< 200 MB RAM with 2 cameras**).

## 2. Current State in This Repo

- **Desktop process (`src/camdeck-app/src/main.rs`, `src/camdeck-app/src/app.rs`):** Single Windows GUI binary (`#![windows_subsystem = "windows"]`) using `eframe::run_native` (Glow renderer). **No system tray icon and no headless/service mode exist today.** Closing the window exits the process.
- **Background logic & Eco mode (`docs/adr/0034-eco-mode.md`, `src/camdeck-app/src/ui/grid.rs`):** `CamDeckApp::logic` already runs while the window is minimized/hidden; in Eco mode, `grid::background` pauses non-detection streams after 10 s and feeds detection streams without GL texture uploads.
- **Autostart (`src/camdeck-app/src/autostart.rs`):** Uses `HKCU\...\Run` only (user-session logon, not a Windows Service).
- **Measured RAM (`docs/adr/0005-decode-render-path.md`, `docs/architecture.md` §4.6):** Idle `eframe/glow` is ~31 MB; full desktop app with 2 live 2K hardware streams measures **121.6–123.7 MB** private working set (G1 gate: 125 MB).
- **Existing local RPC (`src/camdeck-app/src/mcp.rs`, `src/camdeck-mcp-proto/src/lib.rs`, `src/peeper-mcp/`, `docs/mcp.md`, `docs/adr/0038-mcp.md`):** `peeper-mcp` talks JSON-lines over a same-user Windows named pipe (`\\.\pipe\peeper-mcp-<hash16>`). It exposes 13 tools (`app_status`, `list_cameras`, `snapshot`, `recent_alarms`, `focus_camera`, `set_layout`, `recording`, `get/set_eco_mode`, `set_detection`, `ptz_move`, `ptz_goto_preset`, `update_status`) with opaque `cam-<10hex>` IDs. It has **no live video streaming, no event push, no playback, no area/schedule/camera CRUD**, and routes every call through `CamDeckApp` on the UI thread.
- **Headless engine precedent (`src/camdeck-mobile/`, `docs/adr/0042-mobile-architecture.md`):** `camdeck-media::live` already emits Annex B H.264/H.265 access units without FFmpeg or GL. ADR-0042 explicitly noted that extracting a shared `camdeck-engine` out of `camdeck-app` was deferred.
- **MediaMTX (`tests/support/mediamtx.rs`):** Used only as a test fixture today (`tools/mediamtx/mediamtx.exe`, RTSP-only). `src/camdeck-bridge/src/proto/methods.rs` already reserves `StreamKind::{Rtsp, Hls, WebrtcWhep}`.
- **TLS boundary (`docs/architecture.md` §2.3, `docs/adr/0012-tls-in-ezviz-bridge.md`):** `cargo deny` bans TLS crates inside `camdeck-app`; only cloud bridges and `camdeck-mobile` link `rustls`.

## 3. UI & Architecture Options Compared

| Dimension | A. `egui` on WASM (`eframe` web) | B. Separate Web SPA + HTTP/WS API in Peeper | C. Separate `peeper-web` sidecar reusing `peeper-mcp` pipe | D. Extracted headless `peeper-daemon` + Web SPA (and optional desktop UI) |
|---|---|---|---|---|
| **Code reuse** | High for widgets, **zero** for I/O (`retina`, FFmpeg, keyring, bridges cannot compile to WASM; still needs a server API) | Reuses Rust backend/config/providers; thin HTML/JS/CSS frontend (~50–150 KB) | Reuses `camdeck-mcp-proto` + pipe, zero `camdeck-app` TLS impact | Maximum long-term reuse (desktop, web, mobile share `camdeck-engine`) |
| **Video in browser** | Awkward: `<video>` cannot render inside egui `<canvas>`; requires CSS DOM overlay synced every frame via `web-sys` ([eframe web docs](https://docs.rs/eframe/)) | Native `<video>` tags (WebRTC/MSE/HLS), crisp overlays, mobile-friendly touch & accessibility | Same native `<video>` tags, but pipe has no video/event stream (must add side-channel or MediaMTX) | Native `<video>` tags; cleanest zero-GL headless server |
| **Bundle & mobile UX** | 2–6 MB WASM (1.5+ MB gzipped with `wasm-opt`), poor mobile text/scroll/a11y ([ADR-0042](../adr/0042-mobile-architecture.md)) | < 150 KB gzipped, instant load, responsive on phone & desktop browsers | < 150 KB gzipped | < 150 KB gzipped |
| **Desktop tray RAM** | Still needs backend + browser (~150+ MB) | Tray-hidden Peeper + HTTP/WS + MediaMTX (~105–135 MB) | Peeper + `peeper-web` (~10 MB) + MediaMTX (~115–145 MB) | Headless daemon + MediaMTX (**~60–90 MB**, no GL/eframe!) |
| **ADR-0012 TLS policy** | Needs backend HTTP/HTTPS | Adding HTTPS directly to `camdeck-app` would break TLS-free rule unless sidecar/reverse-proxy | Keeps `camdeck-app` 100% TLS-free (`peeper-web` can link `rustls`) | Daemon/web-bridge owns TLS cleanly |
| **Effort** | High (WASM split + DOM video hack + backend API anyway) | Medium | Low–Medium for MVP (viewer + PTZ), hits ceiling on full Settings/CRUD | High upfront refactor (`camdeck-engine` extraction) |

## 4. Live Video in the Browser

Browsers cannot play raw RTSP. Peeper must bridge RTSP to a browser protocol **without transcoding** (transcoding 2x 2K streams on CPU would blow CPU and RAM):

| Protocol | Latency | H.264 | H.265 / HEVC (EZVIZ H8c Main) | Server RAM (2 streams) | Notes |
|---|---|---|---|---|---|
| **WebRTC (WHEP) via MediaMTX** | ~200–500 ms | All browsers | Chrome 136+, Edge, Safari with GPU HW decode; **unsupported in Firefox** ([MediaMTX](https://github.com/bluenviron/mediamtx)) | ~25–45 MB (Go binary, pass-through) | Best UX for live + PTZ; UDP/ICE needs LAN port or ICE-TCP (`webrtcAdditionalHosts`). |
| **LL-HLS via MediaMTX** | ~1.5–4 s | All browsers | Safari + Chromium w/ OS HEVC | ~30–50 MB (segment buffers) | Works through simple HTTP/HTTPS proxies; too laggy for interactive PTZ. |
| **WebSocket fMP4 / MSE (in-process Rust)** | ~0.5–1.5 s | All (except iOS Safari quirks) | Edge/Chrome w/ Windows HEVC ext, Safari | **~5–10 MB** (reuses `camdeck-media::live` AUs!) | Zero external MediaMTX binary; tiny RAM; needs small fMP4 muxer (already using `avformat` for fMP4 in ADR-0013!). |

**Practical codec strategy:** Default browser multi-tile grid to the camera's **H.264 sub stream** (universal across Chrome, Edge, Firefox, Safari—same rule as `docs/architecture.md` §4.4). Switch to Main (H.265) only in 1x1/fullscreen when browser WebRTC/MSE advertises HEVC capability, otherwise keep Sub or show a clear codec hint. Never CPU-transcode by default.

## 5. Background Execution, Auth & LAN-Only Exposure

### Tray vs Windows Service
- **System tray (`tray-icon` or Win32 `Shell_NotifyIconW`, recommended for v1):** Runs in the user's interactive session, so **Windows Credential Manager (`KeyringSecretStore`)**, Windows toasts, and `HKCU\Run` autostart work unchanged. Closing the window hides to tray (destroying/pausing GL decode); clicking tray icon reopens or opens Web UI.
- **Windows Service (deferred):** Runs in Session 0 under `LocalService`/`NETWORK SERVICE`, which **cannot** read the interactive user's Credential Manager entries (`ADR-0007`) and cannot show desktop toasts or GPU-accelerated WinML without complex credential migration.

### Security & LAN-Only Exposure
- **Off by default, loopback first:** Web UI starts disabled. Enabling binds `127.0.0.1:<port>` by default; an explicit `"Allow LAN access"` toggle binds selected LAN interface(s) and rejects non-RFC1918/non-ULA peers at the socket/middleware layer. Never bind `0.0.0.0` silently.
- **Authentication (mandatory for LAN):** User sets a Web UI password/PIN (or generated high-entropy token) stored in `SecretStore` (hashed with Argon2id/PBKDF2-SHA256 in memory). Login issues a random 256-bit `HttpOnly; SameSite=Strict` session cookie (with rate-limiting/lockout on brute force). MediaMTX WHEP/HLS endpoints must verify the same session/short-lived token (`authHTTPAddress` callback to Peeper or reverse-proxied through Peeper) so RTSP credentials are **never** exposed to browsers.
- **Origin & CSRF protection:** Enforce `Origin`/`Host` allow-list on mutating HTTP requests and WebSocket upgrades; reuse `camdeck-mcp-proto`'s opaque `cam-<10hex>` IDs so serials/IPs never leak to the browser.
- **HTTPS caveat:** WebRTC playback (`RTCPeerConnection`) works over plain HTTP on LAN, so v1 can ship HTTP-only on trusted LANs (keeping `camdeck-app` TLS-free per ADR-0012). Push-to-talk microphone access (`getUserMedia`) and PWA install require HTTPS; if needed later, terminate TLS in a separate `peeper-web` sidecar (which may link `rustls`) or user reverse proxy (Caddy/Tailscale).

## 6. Memory Budget Analysis (Target: < 200 MB with 2 Cameras)

| Mode (2 cameras live in browser) | Peeper core + bridges | Media relay (MediaMTX / MSE) | Desktop GL + decode | **Total Server RAM** | Under 200 MB? |
|---|---|---|---|---|---|
| **1. Tray-only (window hidden/not created) + MediaMTX WHEP** | ~30–40 MB (app + 1–2 bridges) | ~30–45 MB | 0 MB | **~60–85 MB** | **Yes (large margin)** |
| **2. Tray-minimized (eframe window created, Eco pauses decode) + MediaMTX** | ~30–40 MB | ~30–45 MB | ~35–45 MB (idle Glow + fonts) | **~95–130 MB** | **Yes** |
| **3. Desktop window open (2x 2K live) + MediaMTX + Web UI** | ~124 MB (measured G1) | ~30–45 MB | (included in 124 MB) | **~155–175 MB** | **Yes (tight)** |
| **4. Tray-only + in-process WS-fMP4/MSE (no MediaMTX)** | ~30–40 MB | ~8–15 MB | 0 MB | **~40–55 MB** | **Yes (lowest)** |

*Note:* Browser tab RAM (~150–250 MB) belongs to the client device viewing the page; if opened on the *same* PC as Peeper, the browser itself uses more RAM than native `peeper.exe` (124 MB). Web UI shines when viewing from *another* PC, tablet, or phone on the LAN.

## 7. Recommendation

Choose **Option C evolving toward B/D**:
1. Add **minimize/close-to-tray** and `--background` startup flag to `camdeck-app` (destroying or pausing decode when hidden so Peeper stays at ~40–70 MB in the tray while presets, detection, alarms, and MCP keep running).
2. Build a small **`peeper-web` sidecar** (or optional `axum` server) that serves a static lightweight SPA (< 150 KB, vanilla/Preact + TypeScript) and talks to Peeper over an extended version of the local named-pipe protocol (`camdeck-mcp-proto` v2 with event push + camera settings), keeping `camdeck-app` TLS-free (ADR-0012) and isolating web crashes.
3. For browser video, use **MediaMTX (WHEP)** as an opt-in managed sidecar in v1 (zero custom WebRTC code, proven in `tests/support/mediamtx.rs`, ~35 MB RAM, sub-stream H.264 default for universal browser support), with an option to later replace MediaMTX with in-process fMP4/MSE over `camdeck-media::live` if we want zero external binaries and < 60 MB RAM.
4. Reject `eframe`/WASM: it cannot run `retina`/FFmpeg/keyring in the browser, forces awkward DOM `<video>` overlays, ships multi-MB bundles, and still requires building the exact same backend API.

## 8. Risks

- **Two-process auth & MediaMTX credential handling:** MediaMTX pulls RTSP from cameras; credentials must be passed via MediaMTX's transient in-memory/control API (never written to plaintext `mediamtx.yml` on disk!).
- **Windows Firewall & ICE on LAN:** WebRTC UDP candidates can fail behind strict Windows Firewall profiles; must configure MediaMTX ICE-TCP fallback and document the one-time private-network firewall allow.
- **Unauthenticated LAN exposure:** A misconfigured router/port-forward exposing plain HTTP Web UI would leak live home cameras. Enforce mandatory auth when LAN access is enabled and warn clearly in UI.
- **Packaging size & licensing:** Shipping `mediamtx.exe` (MIT, ~25 MB) increases installer size unless downloaded/managed optionally; verify `THIRD_PARTY_NOTICES.md`.

## 9. Open Questions for the Owner

1. Is the primary goal **viewing from other LAN devices** (phone/laptop/TV browser) or **running Peeper 24/7 in the background** on Windows (even without opening the desktop window)?
2. Are you okay with bundling or downloading **MediaMTX (~25 MB Go binary, MIT)** for instant WebRTC, or do you strongly prefer a zero-external-binary Rust-only MSE/fMP4 path?
3. Do you need **full camera administration** (add/edit cameras, bridge login, area editor) in the Web UI, or is **live view + PTZ + presets + alarms + Eco/recording** enough for v1?
4. Do you plan to access the Web UI only on home LAN, or remotely via Tailscale/WireGuard (which handles HTTPS/auth for you)?

## 10. Phased Plan & Effort Estimate

| Phase | Scope | Effort |
|---|---|---|
| **P1: Tray & Background Mode** | Win32 tray icon (show/hide/quit/Eco status), close-to-tray setting, `--background` flag, ensure `App::logic` + schedules + detection + MCP run cleanly with hidden window; measure RAM. | 3–4 days |
| **P2: Control API + Read/PTZ Web UI** | Extend `camdeck-mcp-proto` (event stream, preset list, stream token handoff); build `peeper-web` (`axum` HTTP/WS + auth cookie + LAN guard) + minimal SPA (camera grid snapshots, PTZ pad, presets, alarms). | 5–7 days |
| **P3: Live Video via MediaMTX WHEP** | Managed MediaMTX sidecar with dynamic path API (no secrets on disk), auth callback to `peeper-web`, H.264 sub-stream default + H.265 main capability check; measure 2-camera total RAM < 200 MB. | 4–6 days |
| **P4: Parity & Optional HTTPS** | Detection area overlay, preset schedule editor, playback clips, optional `rustls` self-signed/mkcert HTTPS in `peeper-web` for `getUserMedia` talk/PWA. | 5–8 days |

**Total effort:** ~12–17 engineering days for a solid v1 (P1–P3); +5–8 days for P4 parity.
