# Web API (peeper-web)

Decided by ADR-0045. This is the contract between the SPA (`web/`), `peeper-web.exe`
(`src/peeper-web`) and the app (`camdeck-app/src/web_api/`). Each group carries the phase
that builds it:

| Phase | Scope |
|-------|-------|
| W1 | Skeleton, session, auth, system info, event stream |
| W2 | Cameras (read), live video, snapshot, PTZ, quick controls, recording |
| W3 | Settings, cameras admin, accounts (bridges), updates |
| W4 | Presets, preset schedule, detection settings, detection area |
| W5 | Alarms/notifications, playback, clips |
| W6 | Talk (optional) |

## 1. Conventions

- Base path `/api`. JSON bodies, UTF-8, `camelCase` keys. Times are Unix seconds (`i64`)
  unless the field name ends in `Ms`. Local wall-clock times are `"HH:MM"`.
- Camera ids are the opaque `cam-xxxxxxxxxx` from `camdeck_mcp_proto::camera_id`. The app
  maps them back to `DeviceId`. Internal device ids, serials, hosts and URLs are never
  returned. (The Cameras admin page is the one exception for `host`/`rtspPort`/`username`,
  see 5.2; passwords are never returned.)
- Every mutating request needs: the session cookie, `Origin` in the allow-list,
  `X-CSRF-Token`, and `Content-Type: application/json`. "Auth" in the tables below:
  - `none`: no session needed.
  - `session`: a valid session.
  - `step-up`: a valid session and a password entered in the last 10 min
    (`POST /api/auth/reauth`).
- Mutations that only start an action (PTZ, account login, update download) return
  `202 Accepted` with `{ "accepted": true }` and report the result on the event stream.
  Mutations that change config return `200` with the new state.
- List endpoints return `{ "items": [...] }` so fields can be added later.
- The SPA never retries a mutation by itself. GETs may be retried.

## 2. Error model

Every error is JSON with the matching HTTP status:

```json
{ "error": { "code": "not_found", "message": "Camera not found.", "field": null } }
```

| `code` | HTTP | Source |
|--------|------|--------|
| `unauthenticated` | 401 | no or expired session |
| `step_up_required` | 401 | step-up route without a recent password |
| `forbidden_origin` | 403 | bad `Origin`, bad or missing `X-CSRF-Token` |
| `forbidden` | 403 | desktop-only setting, or proto `Forbidden` |
| `not_found` | 404 | proto `NotFound`, unknown route |
| `conflict` | 409 | proto `Conflict` (e.g. preset name taken, login already running) |
| `invalid` | 422 | proto `Invalid`, JSON shape or value errors; `field` names the field |
| `locked` | 423 | login locked for this IP or globally; `retryAfter` (s) added |
| `too_many_requests` | 429 | general rate limit; `Retry-After` header |
| `unsupported` | 501 | proto `Unsupported` (camera lacks the capability) |
| `unavailable` | 503 | proto `Unavailable` or `Disabled`, app pipe down, MediaMTX absent |
| `busy` | 503 | proto `Busy` (too many calls in flight) |
| `timeout` | 504 | proto `Timeout` (20 s app call timeout) |
| `internal` | 500 | proto `Internal`, anything else |

`421 Misdirected Request` (bad `Host`) has an empty body. Messages are short, English,
safe to show, and never contain secrets, URLs, IPs or serials. The SPA translates by
`code` and shows `message` only as a fallback.

General limits: 60 mutating requests per session per minute, 600 GETs per session per
minute, request body 1 MiB (area and schedule bodies are far smaller).

## 3. Event stream (W1, used by all phases)

`GET /api/events` - auth `session` - `text/event-stream`.

- Each event: `id: <u64 sequence>`, `event: <type>`, `data: <json>`.
- On reconnect the browser sends `Last-Event-ID`; `peeper-web` keeps the last 256 events and
  replays newer ones. If the id is too old it sends `event: resync`, and the SPA reloads its
  state with GETs.
- Heartbeat comment `: ping` every 25 s. The stream closes when the session ends
  (`event: signedOut` first).

| `event` | `data` | Phase |
|---------|--------|-------|
| `resync` | `{}` | W1 |
| `signedOut` | `{ "reason": "expired" \| "passwordChanged" \| "signedOutEverywhere" }` | W1 |
| `appStatus` | `AppStatus` (see 4.3) | W1 |
| `camera` | `Camera` (full object after any change) | W2 |
| `cameraRemoved` | `{ "id": "cam-..." }` | W3 |
| `ptzDone` | `{ "camera": "cam-...", "ok": true, "error": null }` | W2 |
| `recording` | `{ "camera": "cam-...", "on": true }` | W2 |
| `settings` | `Settings` (full object) | W3 |
| `account` | `Account` (full object) | W3 |
| `loginStep` | `LoginStep` (see 5.4) | W3 |
| `update` | `UpdateState` (see 5.5) | W3 |
| `presets` | `{ "camera": "cam-...", "items": [Preset] }` | W4 |
| `schedule` | `{ "camera": "cam-...", "schedule": Schedule }` | W4 |
| `scheduleFired` | `{ "camera": "cam-...", "preset": 2, "ok": true, "at": 1764900000 }` | W4 |
| `alarm` | `Alarm` | W5 |
| `alarmsRead` | `{ "ids": ["..."] }` or `{ "all": true }` | W5 |
| `verifyCode` | `{ "camera": "cam-..." }` (the camera needs a verification code) | W5 |

## 4. W1: skeleton, session and auth

### 4.1 Session and login

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/session` | none | - | `200 Session` | none (peeper-web only) |
| POST | `/api/auth/login` | none (Origin checked, no CSRF token yet) | `{ "password": "..." }` | `200 Session`, sets cookie | password hash from `WebEvent::AuthChanged` |
| POST | `/api/auth/logout` | session | `{}` | `204` | none |
| POST | `/api/auth/reauth` | session | `{ "password": "..." }` | `200 Session` | none |

```json
// Session
{
  "authenticated": true,
  "csrfToken": "base64url-32-bytes",
  "stepUpUntil": 1764900600,
  "expiresAt": 1765500000,
  "locale": "en",
  "version": "0.4.1",
  "protocol": 2
}
```

Unauthenticated `GET /api/session` returns `{ "authenticated": false, "version": "0.4.1",
"protocol": 2 }` and nothing else. Login failures return `401 unauthenticated` with the same
message for every reason, or `423 locked`. Login is rate limited as in ADR-0045 section 3.

### 4.2 Static SPA

| Method | Path | Auth | Response |
|--------|------|------|----------|
| GET | `/`, `/index.html`, any path not under `/api` | none | `index.html` (SPA fallback) |
| GET | `/assets/*` | none | hashed asset, immutable cache |
| GET | `/healthz` | none | `200 "ok"` on loopback listeners only, else `404` |

### 4.3 System

| Method | Path | Auth | Response | App mapping |
|--------|------|------|----------|-------------|
| GET | `/api/system` | session | `System` | `WebCall::AppStatus` (wraps MCP `AppStatus`) + local stats |

```json
// System
{
  "app": { "version": "0.4.1", "cameras": 2, "live": 2, "eco": false, "detection": true },
  "web": { "rssBytes": 12582912, "sessions": 1, "mediamtx": "stopped" },
  "link": "connected"
}
```

`AppStatus` in events is the `app` object above.

## 5. W2: cameras (read), live, snapshot, PTZ, quick controls

### 5.1 Camera list

| Method | Path | Auth | Response | App mapping |
|--------|------|------|----------|-------------|
| GET | `/api/cameras` | session | `{ items: [Camera] }` | `WebCall::ListCameras` (superset of MCP `CameraInfo`) |
| GET | `/api/cameras/{id}` | session | `Camera` | same, filtered |
| GET | `/api/cameras/{id}/snapshot` | session | `image/jpeg` bytes | `WebCall::Snapshot` (same path as MCP `Snapshot`) |

```json
// Camera
{
  "id": "cam-1a2b3c4d5e",
  "name": "Front door",
  "group": "Outside",
  "provider": "ezviz",
  "state": "live",              // "connecting" | "live" | "offline" | "error" | "needsCode"
  "recording": false,
  "audio": { "available": true, "on": false, "volume": 0.8 },
  "liveQuality": "sub",         // "sub" | "main"
  "ptz": { "pan": true, "tilt": true, "zoom": false, "point": true, "presets": true },
  "quick": [ { "control": "privacy", "on": false }, { "control": "siren", "on": null } ],
  "talk": false,
  "detection": { "mode": "motion", "person": true, "vehicle": false, "animal": false },
  "hasArea": true,
  "playback": { "local": true, "sd": true, "cloud": false },
  "page": 0,
  "slot": 1
}
```

`quick[].control` is the `QuickControl` name in camelCase: `privacy`, `tracking`, `siren`,
`alarmLight`, `imageFlip`, `statusLed`. `on: null` means a momentary control (siren).

### 5.2 Live video

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| POST | `/api/live/{id}/whep?quality=sub\|main` | session | SDP offer (`application/sdp`) | `201` SDP answer, `Location: /api/live/{id}/whep/{session}` | `WebCall::StreamSource{camera,quality}` then MediaMTX API add path, then proxy WHEP |
| PATCH | `/api/live/{id}/whep/{session}` | session | `application/trickle-ice-sdpfrag` | `204` | proxy |
| DELETE | `/api/live/{id}/whep/{session}` | session | - | `204` | proxy; path removed 60 s after last reader |
| GET | `/api/live/{id}/hls/index.m3u8?quality=` | session | - | playlist | `StreamSource` + MediaMTX HLS, proxied |
| GET | `/api/live/{id}/hls/{file}` | session | - | segment / part | proxy (file name validated `[A-Za-z0-9_.-]+`) |
| PUT | `/api/cameras/{id}/live-quality` | session | `{ "quality": "main" }` | `200 Camera` | `Msg::SetLiveQuality` |

The WHEP `POST` and `PATCH` are mutations: Origin and `X-CSRF-Token` are required even
though the body is not JSON. MediaMTX `Location` and `Link` headers are rewritten to the
`/api/live/` form; `Link` ICE servers are dropped (no STUN/TURN; LAN and Tailscale are
reachable directly).

`WebCall::StreamSource` returns `{ url, codec, kind }` to `peeper-web` only. `kind` is
`rtsp` for ONVIF cameras or `bridge` for bridge streams; for bridge streams the app opens the
stream and gives `peeper-web` a loopback RTSP URL the app re-serves (decided in W2: if the
bridge supports `StreamKind::Rtsp` use it, else `Unsupported` and the SPA falls back to
snapshot refresh).

### 5.3 PTZ, quick controls, recording, audio

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| POST | `/api/cameras/{id}/ptz/move` | session | `{ "pan": -0.5, "tilt": 0, "zoom": 0, "durationMs": 400 }` | `202` | `Msg::Ptz(id, PtzCmd::Move)` + scheduled `Stop` (same generation logic as MCP `PtzMove`, `durationMs` 50..=5000) |
| POST | `/api/cameras/{id}/ptz/stop` | session | `{}` | `202` | `Msg::Ptz(id, PtzCmd::Stop)` |
| POST | `/api/cameras/{id}/ptz/point` | session | `{ "x": 0.42, "y": 0.6 }` | `202` | `Msg::Ptz(id, PtzCmd::Point)` |
| POST | `/api/cameras/{id}/ptz/goto` | session | `{ "preset": 2 }` | `202` | `Msg::Ptz(id, PtzCmd::Goto)` |
| PUT | `/api/cameras/{id}/quick/{control}` | session | `{ "on": true }` | `202` | `Msg::Quick(QuickMsg::Set...)` |
| PUT | `/api/cameras/{id}/recording` | session | `{ "on": true }` | `200 Camera` | `Msg::ToggleRecord` when state differs (same as MCP `Recording`) |
| PUT | `/api/cameras/{id}/audio` | session | `{ "on": true, "volume": 0.8 }` | `200 Camera` | `Msg::ToggleAudio`, `Msg::SetVolume` (desktop audio; browser audio plays from WebRTC) |
| POST | `/api/cameras/{id}/retry` | session | `{}` | `202` | `Msg::Retry` |
| POST | `/api/cameras/{id}/snapshot/save` | session | `{}` | `202` | `Msg::Snapshot` (saves on the PC, like the desktop button) |

PTZ while held: the SPA sends `move` with `durationMs: 400` every 300 ms while a pad button
is pressed and `stop` on release; the app's generation counter keeps only the latest move.

## 6. W3: settings, cameras admin, accounts, updates

### 6.1 Settings

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/settings` | session | - | `Settings` | `WebCall::GetSettings` (reads `Config`) |
| PATCH | `/api/settings` | session | partial `Settings` (only browser-writable fields) | `200 Settings` | one `Msg` per changed field (below) |

```json
// Settings
{
  "ui": { "language": "en", "theme": "dark", "accent": "teal", "systemTitleBar": false, "popupsOnTop": true },
  "startup": { "runOnStartup": true },
  "updates": { "autoCheck": true, "autoDownload": false },
  "performance": { "eco": false, "decode": "auto" },
  "storage": { "snapshotDir": "D:\\Peeper\\Snapshots", "recordDir": "D:\\Peeper\\Recordings" },
  "logLevel": "info",
  "mcp": { "allow": false, "control": false },          // read-only from the web
  "web": {                                               // read-only from the web
    "enabled": true, "interfaces": ["loopback", "tailscale"], "port": 8443,
    "https": "self-signed", "tailscaleName": "pc.tailnet.ts.net",
    "certFingerprint": "SHA256:AB:CD:...", "live": "webrtc"
  }
}
```

| Field | Msg |
|-------|-----|
| `ui.language` | `SetLanguage` |
| `ui.theme` | `SetTheme` |
| `ui.accent` | `SetAccent` |
| `ui.systemTitleBar` | `SetSystemTitleBar` |
| `ui.popupsOnTop` | `SetPopupsOnTop` |
| `startup.runOnStartup` | `SetRunOnStartup` |
| `updates.autoCheck` | `SetAutoUpdates` |
| `updates.autoDownload` | `SetAutoDownload` |
| `performance.eco` | `SetEco` |
| `performance.decode` | `SetDecodeMode` |
| `storage.snapshotDir` | `SetSnapshotDir` (step-up; must be an existing absolute directory) |
| `storage.recordDir` | `SetRecordDir` (step-up; same check) |
| `logLevel` | `SetLogLevel` |
| `mcp.*`, `web.*` | `403 forbidden` |

The PATCH is applied field by field in the order above; on the first invalid field nothing
is applied (the app validates all fields before sending any `Msg`).

### 6.2 Cameras admin

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/admin/cameras` | session | - | `{ items: [CameraConfigView] }` | `WebCall::ListCameraConfigs` |
| POST | `/api/admin/cameras` | step-up | `CameraConfigInput` | `201 CameraConfigView` | `Msg::AddCamera` (+ secret to `SecretStore` in the app) |
| PUT | `/api/admin/cameras/{id}` | session (step-up if `password` set) | `CameraConfigInput` | `200 CameraConfigView` | `Msg::EditCamera` |
| DELETE | `/api/admin/cameras/{id}` | step-up | - | `204` | `Msg::RemoveCamera` |
| PUT | `/api/admin/cameras/{id}/group` | session | `{ "group": "Outside" }` | `200` | `Msg::SetCameraGroup` |
| PUT | `/api/layout` | session | `{ "grid": "2x2", "page": 0 }` | `200 Layout` | `Msg::SetGrid` (+ page) |
| PUT | `/api/layout/tiles` | session | `{ "page": 0, "slot": 1, "camera": "cam-..." \| null }` | `200 Layout` | `Msg::AssignTile` |
| GET | `/api/layout` | session | - | `Layout` | `WebCall::GetLayout` |
| POST | `/api/cameras/{id}/verify-code` | session | `{ "code": "ABCDEF" }` | `202` | `Msg::SubmitVerificationCode` (W5 UI, route here) |

```json
// CameraConfigView (never contains a password)
{ "id": "cam-...", "name": "Front door", "provider": "onvif", "preset": "generic",
  "host": "192.168.1.20", "rtspPort": 554, "onvifPort": 80, "username": "admin",
  "mainPath": "/Streaming/Channels/101", "subPath": "/Streaming/Channels/102",
  "hasPassword": true, "group": "Outside", "bridge": null }
// CameraConfigInput: same fields without id/hasPassword, plus optional "password"
```

`host`, `username` and paths are shown only on this admin page (the owner's own config) and
are excluded from logs. The password is write-only. Bridge cameras (`bridge != null`) are
read-only here; they are managed by their account.

Camera import (`Msg::ImportCameras`) reads a local file and stays desktop-only in this plan.

### 6.3 Accounts (bridges)

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/accounts` | session | - | `{ items: [Account] }` | `WebCall::ListBridges` |
| PUT | `/api/accounts/{bridge}/enabled` | step-up | `{ "enabled": true }` | `200 Account` | `Msg::BridgeEnable` |
| POST | `/api/accounts/{bridge}/login` | step-up | `{}` | `202` then `loginStep` events | `Msg::BridgeLoginStart` |
| POST | `/api/accounts/{bridge}/login/submit` | step-up | `{ "fields": { "user": "...", "password": "...", "code": "..." } }` | `202` | `Msg::BridgeLoginSubmit` (values wrapped in `SecretString` at the pipe edge) |
| POST | `/api/accounts/{bridge}/login/cancel` | session | `{}` | `204` | `Msg::BridgeLoginCancel` |
| POST | `/api/accounts/{bridge}/{account}/{op}` | step-up | `{}` (`op` = `connect` \| `disconnect` \| `logout`) | `202` | `Msg::BridgeAccount(.., AccountOp)` |
| POST | `/api/accounts/{bridge}/retry` | session | `{}` | `202` | `Msg::BridgeRetry` |

```json
// Account
{ "bridge": "ezviz", "label": "EZVIZ", "enabled": true, "state": "connected",
  "accounts": [ { "id": "acc-3f2e1d0c9b", "label": "o***@g***.com", "state": "connected", "cameras": 3 } ] }
// LoginStep (event)
{ "bridge": "ezviz", "step": "form", "fields": [
    { "name": "user", "label": "Email or phone", "kind": "text" },
    { "name": "password", "label": "Password", "kind": "password" } ],
  "message": null }
// step: "form" | "waiting" | "done" | "failed" | "cancelled"; kind: "text" | "password" | "code"
```

Account ids are opaque hashes; labels are masked by the app. CAPTCHA images, if a bridge
sends one, come as a `"kind": "image"` field with a `data:` URL in `value`, valid only for
that step and never logged.

### 6.4 Updates

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/updates` | session | - | `UpdateState` | `WebCall::UpdateStatus` (MCP `UpdateStatus` reply) |
| POST | `/api/updates/check` | session | `{}` | `202` | `Msg::CheckForUpdates` |
| POST | `/api/updates/download` | session | `{}` | `202` | `Msg::DownloadUpdate` |
| POST | `/api/updates/install` | step-up | `{}` | `202` | `Msg::InstallUpdate` (the web session ends when peeper restarts) |
| POST | `/api/updates/skip` | session | `{ "version": "0.5.0" }` | `200 UpdateState` | `Msg::SkipUpdate` |

```json
// UpdateState
{ "current": "0.4.1", "latest": "0.5.0", "state": "available", "progress": null, "notes": "..." }
// state: "idle" | "checking" | "available" | "downloading" | "ready" | "failed" | "upToDate"
```

### 6.5 Maintenance

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/cameras/{id}/storage` | session | - | `{ "cards": [ { "state": "ok", "totalBytes": 0, "freeBytes": 0 } ] }` | `Msg::Maint(MaintMsg::Read)` via `WebCall` |
| POST | `/api/cameras/{id}/restart` | step-up | `{}` | `202` | `Msg::Maint(MaintMsg::Restart)` |
| PUT | `/api/cameras/{id}/night-vision` | session | `{ "mode": "auto" }` | `202` | `Msg::CamSettings(..)` |

## 7. W4: presets, schedule, detection, area

### 7.1 Presets

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/cameras/{id}/presets` | session | - | `{ items: [Preset] }` | `WebCall::ListPresets` |
| POST | `/api/cameras/{id}/presets` | session | `{ "name": "Gate" }` | `202` then `presets` event | `Msg::SavePreset{device,name}` |
| PUT | `/api/cameras/{id}/presets/{preset}` | session | `{ "name": "Garden" }` | `200 { items }` | `Msg::RenamePreset` |
| DELETE | `/api/cameras/{id}/presets/{preset}` | session | - | `202` | `Msg::DeletePreset` |

```json
// Preset
{ "number": 2, "name": "Gate" }
```

### 7.2 Preset schedule (ADR-0029)

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/cameras/{id}/schedule` | session | - | `Schedule` | reads `config.preset_schedules` |
| PUT | `/api/cameras/{id}/schedule` | session | `Schedule` | `200 Schedule` | `Msg::SavePresetSchedule{device,schedule}` |

```json
// Schedule (= CameraPresetSchedule)
{ "enabled": true, "entries": [
  { "time": "07:00", "days": ["mon","tue","wed","thu","fri"], "preset": 1, "enabled": true },
  { "time": "22:30", "days": ["mon","tue","wed","thu","fri","sat","sun"], "preset": 2, "enabled": true } ] }
```

Validation (app side, same as the desktop editor): `time` strict `HH:MM`; `days` non-empty,
unique; `preset` must exist on the camera; at most 32 entries; two enabled entries with the
same time and an overlapping day give `422 invalid` with `field: "entries[1].time"`.

### 7.3 Detection settings

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/detection` | session | - | `Detection` | reads `config.detection` |
| PATCH | `/api/detection` | session | partial `Detection` (global fields) | `200 Detection` | `Msg::SetDetectionConfig` |
| PUT | `/api/cameras/{id}/detection` | session | `CameraDetection` | `200 Camera` | `Msg::SetCameraDetection` |
| PUT | `/api/detection/cameras` | session | `{ "cameras": ["cam-..."], "detection": CameraDetection }` | `200 Detection` | `Msg::SetCamerasDetection` |

```json
// Detection
{ "enabled": true, "device": "auto", "maxCameras": 4, "fps": 5, "budgetFps": 20,
  "motionSensitivity": 0.5, "highlightBorder": true, "notify": true,
  "cameras": { "cam-1a2b3c4d5e": { "mode": "objects", "person": true, "vehicle": false, "animal": false } } }
// CameraDetection: { "mode": "off" | "motion" | "objects", "person": bool, "vehicle": bool, "animal": bool }
```

### 7.4 Detection area (ADR-0027)

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/cameras/{id}/area` | session | - | `Area` | `AreaMsg::Read` via `WebCall::ReadArea` (async; reply when `AreaMsg` result arrives, 20 s timeout) |
| PUT | `/api/cameras/{id}/area` | session | `Area` | `200 Area` | `WebCall::SaveArea` -> `AreaMsg::Edit` + `Paint`/`Fill` + `Save`; reply on `Saved` |
| PUT | `/api/cameras/{id}/area/enabled` | session | `{ "enabled": true }` | `202` | `AreaMsg::Toggle` |

```json
// Area (= DetectionArea)
{ "enabled": true, "zone": "motion", "rows": 18, "cols": 22,
  "cells": "0000000000000000000000\n0000111111000000000000\n..." }
// zone: "motion" | "human"; rows, cols 1..=64; cells: rows lines of cols "0"/"1"
```

The browser edits the grid locally over a live snapshot and sends the whole grid once. The
app performs it as a single save; it does not replay individual paint strokes. The desktop
area editor, if open for the same camera, gets `409 conflict`.

## 8. W5: alarms, notifications, playback

### 8.1 Alarms

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/alarms?camera=&kind=&unread=&before=&limit=` | session | - | `{ items: [Alarm], next: "cursor" \| null }` | `WebCall::ListAlarms` (superset of MCP `RecentAlarms`) |
| GET | `/api/alarms/{alarm}/picture` | session | - | `image/jpeg` | `Msg::FetchAlarmPicture` then bytes over the pipe |
| POST | `/api/alarms/{alarm}/read` | session | `{}` | `204` | `Msg::MarkAlarmRead` |
| POST | `/api/alarms/read-all` | session | `{}` | `204` | `Msg::MarkAllAlarmsRead` |

```json
// Alarm
{ "id": "al-9f8e7d6c5b", "camera": "cam-...", "cameraName": "Front door",
  "kind": "person", "at": 1764900000, "hasPicture": true, "read": false }
```

Picture URLs from the vendor never leave the app; the app fetches and returns bytes.

### 8.2 Notification settings

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/notifications` | session | - | `Notifications` | reads `config.notifications` |
| PUT | `/api/notifications` | session | `Notifications` | `200 Notifications` | `Msg::SetNotificationConfig` |

```json
// Notifications (= NotificationConfig)
{ "enabled": true, "cameras": ["cam-..."], "kinds": ["person", "motion"], "offKinds": ["sound"],
  "dnd": { "start": "22:00", "end": "07:00" } }
// dnd: null when off. Browser notifications use the Notification API while the tab is open;
// Web Push is out of scope.
```

### 8.3 Playback

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET | `/api/cameras/{id}/playback/days?month=2026-12` | session | - | `{ "days": ["2026-12-01", ...] }` | `WebCall::PlaybackDays` |
| GET | `/api/cameras/{id}/playback/segments?day=2026-12-05&source=local\|sd\|cloud` | session | - | `{ items: [Segment] }` | `Msg::OpenPlayback` / `PlaybackSelectDay` -> `Playback::list`, reply on `PlaybackSegmentsLoaded` |
| GET | `/api/cameras/{id}/playback/events?day=` | session | - | `{ items: [Alarm] }` | `DayEventsLoaded` |
| POST | `/api/cameras/{id}/playback/sessions` | session | `{ "source": "sd", "from": 1764900000, "to": 1764903600 }` | `201 { "session": "pb-...", "whep": "/api/live/pb-.../whep", "hls": "/api/live/pb-.../hls/index.m3u8" }` | `Msg::PlaybackPlay` -> `Playback::open` -> `StreamSource` |
| DELETE | `/api/playback/sessions/{session}` | session | - | `204` | `Playback::close` |
| GET | `/api/clips/{clip}` | session | - | `video/mp4`, `Accept-Ranges: bytes` | `WebCall::ClipPath` (opaque id -> path; checked under the recordings root) |
| POST | `/api/cameras/{id}/playback/snapshot` | session | `{ "at": 1764900123 }` | `202` | `Msg::PlaybackSnapshot` |

```json
// Segment
{ "start": 1764900000, "end": 1764900600, "source": "local", "kind": "continuous" | "event",
  "clip": "clip-7a6b5c4d3e" }   // clip only for source "local"
```

Local clips play with `<video src="/api/clips/...">`; SD and cloud sessions play like live.
At most 2 playback sessions per browser session; a third gives `409 conflict`.

## 9. W6: talk (optional)

| Method | Path | Auth | Request | Response | App mapping |
|--------|------|------|---------|----------|-------------|
| GET (upgrade) | `/api/cameras/{id}/talk` | session + Origin | WebSocket; first text frame `{ "csrfToken": "...", "codec": "pcmu" \| "pcma" }` | text `{ "state": "open" \| "busy" \| "error" }`, then binary frames in | `Msg::TalkHold(Some(id))`, then `WebCall::TalkFrames{camera, frames}`; close -> `TalkHold(None)` |

Binary frames: exactly 160 bytes (20 ms G.711 at 8 kHz). More than 50 frames per second or a
frame of another size closes the socket with code 1008. Only one talker per camera; the
desktop push-to-talk wins over the browser.

## 10. Proto additions (`camdeck-mcp-proto::web`)

All new; the MCP `Call` enum is unchanged. `PROTOCOL = 2`.

```rust
#[serde(tag = "call", content = "args", rename_all = "snake_case")]
pub enum WebCall {
    Hello { token: String, subscribe: bool, protocol: u32 },
    AppStatus, ListCameras, Snapshot { camera: String },
    StreamSource { camera: String, quality: Quality },
    Ptz { camera: String, cmd: PtzWire },          // move/stop/point/goto
    Quick { camera: String, control: String, on: Option<bool> },
    Recording { camera: String, on: bool }, Audio { camera: String, on: Option<bool>, volume: Option<f32> },
    Retry { camera: String }, SaveSnapshot { camera: String }, SetLiveQuality { camera: String, quality: Quality },
    GetSettings, PatchSettings { patch: serde_json::Value },
    ListCameraConfigs, AddCamera { input: CameraInput }, EditCamera { camera: String, input: CameraInput },
    RemoveCamera { camera: String }, SetGroup { camera: String, group: Option<String> },
    GetLayout, SetLayout { grid: String, page: u32 }, AssignTile { page: u32, slot: u32, camera: Option<String> },
    ListBridges, BridgeEnable { bridge: String, on: bool }, BridgeLoginStart { bridge: String },
    BridgeLoginSubmit { bridge: String, fields: BTreeMap<String, String> }, BridgeLoginCancel { bridge: String },
    BridgeAccount { bridge: String, account: String, op: AccountOpWire }, BridgeRetry { bridge: String },
    UpdateStatus, UpdateCheck, UpdateDownload, UpdateInstall, UpdateSkip { version: String },
    Storage { camera: String }, Restart { camera: String }, NightVision { camera: String, mode: String },
    ListPresets { camera: String }, SavePreset { camera: String, name: String },
    RenamePreset { camera: String, preset: u16, name: String }, DeletePreset { camera: String, preset: u16 },
    GetSchedule { camera: String }, SaveSchedule { camera: String, schedule: ScheduleWire },
    GetDetection, PatchDetection { patch: serde_json::Value },
    SetCameraDetection { camera: String, detection: CameraDetectionWire },
    SetCamerasDetection { cameras: Vec<String>, detection: CameraDetectionWire },
    ReadArea { camera: String }, SaveArea { camera: String, area: AreaWire }, ToggleArea { camera: String, on: bool },
    ListAlarms { query: AlarmQuery }, AlarmPicture { alarm: String },
    MarkAlarmRead { alarm: String }, MarkAllAlarmsRead,
    GetNotifications, SetNotifications { config: NotificationsWire },
    PlaybackDays { camera: String, month: String },
    PlaybackSegments { camera: String, day: String, source: SourceWire },
    PlaybackEvents { camera: String, day: String },
    PlaybackOpen { camera: String, source: SourceWire, from: i64, to: i64 }, PlaybackClose { session: String },
    PlaybackSnapshot { camera: String, at: i64 }, ClipPath { clip: String },
    VerifyCode { camera: String, code: String },
    TalkStart { camera: String, codec: String }, TalkFrames { camera: String, frames: Vec<String> }, TalkStop { camera: String },
    StoreTls { cert_pem: String, key_pem: String },
}
```

- Replies: `WebReply` tagged by `kind`, one variant per response shape above (`Cameras`,
  `Camera`, `Image`, `Settings`, `Layout`, `Accounts`, `Update`, `Presets`, `Schedule`,
  `Detection`, `Area`, `Alarms`, `Notifications`, `Days`, `Segments`, `PlaybackSession`,
  `Path`, `StreamSource`, `Accepted`, `Done`). The JSON shapes in sections 4-9 are exactly
  the `WebReply` payloads, so `peeper-web` passes most of them through without remapping.
- `WebEvent` tagged by `event`, one variant per row in section 3, plus
  `AuthChanged { hash: Option<String> }`, `TlsMaterial { cert_pem, key_pem }` and
  `WebConfig { .. }` which `peeper-web` keeps and never forwards to browsers.
- Fields carrying secrets (`BridgeLoginSubmit.fields`, `AddCamera.input.password`,
  `VerifyCode.code`, `StoreTls.key_pem`, `AuthChanged.hash`, `StreamSource` reply `url`) are
  `SecretString` on the Rust side with a redacting `Debug`; a unit test checks `{:?}` never
  shows them.
