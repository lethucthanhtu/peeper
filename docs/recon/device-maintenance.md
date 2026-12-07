# Device maintenance: reboot, storage, status LED, device info (v3.1 batch F)

Status: built for EZVIZ and Imou. EZVIZ shapes follow pyEzvizApi (Apache-2.0); Imou shapes
follow the Imou Open Platform docs and pyimouapi (MIT). Every test uses wiremock or the bridge
fakes; no real camera or account was touched.

## Step 0: audit (before this batch)

| Piece | Existed | Gap built here |
|---|---|---|
| Device info panel | no; model / firmware / serial only in `devices.list` | per-camera "Device" sheet (`ui/device_sheet.rs`) via `ui/modal.rs` |
| Wi-Fi signal | no | `wifiSignal` on the wire device and `DeviceInfo.wifi_signal` |
| Reboot | no | `device.reboot` RPC, core `Maintenance::reboot`, confirm step, "Restarting…" tile |
| Storage status | no | `device.storage` RPC, core `Maintenance::storage`, read-only list |
| Status LED | no (EZVIZ switch 3 unused) | `SettingKey::StatusLed` + `QuickControl::StatusLed` |
| Capability flag | `deviceSettings` reserved in the protocol table only | `DeviceSettingsCaps { reboot, storage, status_led }` filled by both bridges |
| SD format | no | not built (follow-up, below) |

## Protocol choices

- **Status LED** is an on/off value, so it is a `settings.get/set` key (`statusLed`) and goes
  through the batch A quick-control path (optimistic toggle, rollback on error).
- **Reboot** is an action with no value to read back, and **storage** is a list of records;
  neither fits one typed value per key, so each is a method (`device.reboot`,
  `device.storage`, bridge-protocol §8.2). Both are gated on `deviceSettings`.

## EZVIZ

| Feature | Call | Notes |
|---|---|---|
| Reboot | `POST /api/device/v2/sysOper/{serial}`, form `oper=1&deviceSerial=…&delay=1` | serial validated before any request |
| Storage | `POST /api/device/queryStorageStatus`, form `subSerial=…` | `storageStatus`: an array, an object, or a string-encoded JSON array or object; `status` 0 normal, 1 error, 2 unformatted, 3 formatting, -1 unsupported; `capacity` / `freeSpace`. An absent list means unknown, an explicit empty list means no card; the shape is logged as key names and types only. **The H8c reply is an object, not a list**: `storageStatus:{formatingRate, result, storageList:[{capacity, firstRecordTime, hdStatus, healthLevel, index, status, type}]}`; the cards are in `storageList` (read first, before the map form). `hdStatus`, `healthLevel`, `type` and `formatingRate` are not interpreted: their meanings and the unit of `capacity` (MiB assumed) are UNCONFIRMED. Each good read also logs `storage cards` with the integer `status`, `hdStatus`, `type` and `healthLevel` of every card, so the live log can settle the mapping. A reply that cannot be read is an RPC error ("Couldn't read storage"), never an empty list |
| Status LED | switch type 3 (existing switch path) | flag only when the device lists switch 3 |
| Wi-Fi | `WIFI.{serial}.signal` in the pagelist response | clamped to 0–100 |

Errors: `2009` → device offline, `401` → session expired, other codes → vendor error.
**Unverified:** `capacity` / `freeSpace` are read as MiB (pyEzvizApi does not state the unit).
Check against the EZVIZ app on the real H8c.

## Imou

| Feature | Call | Notes |
|---|---|---|
| Reboot | `restartDevice { deviceId }` | |
| Storage | `deviceSdcardStatus { deviceId }`, then `deviceStorage` only when `normal` | `empty` → absent, `abnormal` → error, `recovering` → formatting; free = total − used. `empty` also sets `playback.sdCard` false (ADR-0049) |
| Status LED | read `getDeviceCameraStatus { enableType: "breathingLight" }`, set `modifyBreathingLight { status: "on"/"off" }` | flag from the `BreathingLight` ability |
| Wi-Fi | not reported by the device list | shown as unknown |

Errors: `DV1007`, `DV1014`, `DV1030` → device offline. Imou has no "unformatted" state;
an Imou device always returns one card entry (`absent` when there is no card).
Verified against mocks only.

## App

- `maintenance.rs`: pure state machine. After a reboot the tile shows "Restarting…", waits 45 s,
  then retries the reconnect at 15, 30, 60 and 120 s and gives up after that (no hammering).
  It is tested with a fake clock.
- The serial is masked except its last four characters (`mask_serial`) and is never logged.
- A LAN tile reaches maintenance through its cloud twin.

## Follow-ups

- SD format: it erases recordings. It needs a strong two-step confirm and progress polling
  (EZVIZ `formatStorage`, Imou `deviceSdcardFormat`, both unconfirmed). Build it only if the
  owner asks.
- Confirm the EZVIZ storage unit (MiB) on hardware.
