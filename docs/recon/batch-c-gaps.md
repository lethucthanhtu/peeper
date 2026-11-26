# Batch C audit: alarm thumbnails & defence mode

Owner approved batches A → B → C → F → D → E. A and B are merged. This file records the gaps between what already works and what batch C requires.

## 1. Current notification picture plumbing (works)
- `events.picture` RPC exists in bridge protocol (bp §8).
- `EventCaps::kinds` advertises alarm kinds.
- `WireAlarm::has_picture` flag on each alarm.
- EZVIZ HTTP `alarm_picture_impl` fetches ≤ 2 MB JPEG/PNG via authenticated GET; decrypt of the `hikencodepicture` envelope (md5 hash check + AES-128-CBC) with the device verification code.
- Imou `AlarmRecord::pic_url` stores the cloud thumbnail URL from the alarm list.
- Windows toast XML already supports `<image src="file:///...">` (`notify_toast.rs`).
- Notification centre panel exists (`ui/notifications.rs`), shows alarms with a camera icon when `has_picture`, click opens a picture viewer modal (prev/next not implemented).
- Picture viewer modal is already there but only shows the current image (no prev/next, no "Xem lại" link to playback).

## 2. Missing for alarm thumbnails (EZVIZ-app quality)

| Gap | Where to add |
|-----|--------------|
| Lazy-load thumbnails in notification centre list (not only on click) | `ui/notifications.rs` + state LRU |
| In-memory LRU cache with byte cap for decoded thumbnails (no disk cache unless encrypted at rest) | New `PictureCache` in `camdeck-app` |
| Toast thumbnail: write decoded bytes to temp file, reference via `file://` in toast XML (existing toast supports it) | `notify_toast.rs` + composition |
| Picture viewer: prev/next arrows, "Xem lại" (Playback at that time) when device has `playback` capability | `ui/notifications.rs` picture viewer section |
| EZVIZ encrypted pictures: decrypt in bridge with verification code (`hikencodepicture` envelope, AES-128-CBC), never log bytes/URLs | Implemented in `alarm_picture_impl`: non-image replies are decrypted with the device verification code carried on `events.picture`'s `key` param |
| Imou: use `pic_url` from alarm list directly (no extra decrypt) | Already stored in `AlarmRecord` |

## 3. Defence mode (arm/disarm)

| Item | EZVIZ (confirmed from pyEzvizApi) | Imou |
|------|-----------------------------------|------|
| Global Home/Away/Sleep | `POST /v3/userdevices/v1/group/switchDefenceMode` body `{"groupId": <int>, "mode": <int>}` where mode: 0=disarmed, 1=armed (Away), 2=armed-silent (Sleep/Home) | **Not verified**. Open Platform has no `switchDefenceMode`; only legacy `modifyDeviceAlarmStatus` (motion on/off per channel). Flag `defence_mode: false` for Imou. |
| Per-device alarm on/off | Same call targets a group that contains the camera; also per-device alarm switch via `set_switch` (switch type varies) | Same: only motion detection switch (`modifyDeviceAlarmStatus`), no defence mode. |
| Schedule read | `GET /api/device/defence/plan2` returns JSON schedule | No equivalent. |

Capability flag: `ControlCaps::defence_mode` (already in `caps.rs`).
Protocol: `SettingKey::DefenceMode` (already in `methods.rs`, `value_type = Mode` with wire values like `home`, `away`, `sleep`, `off`).
UI: Small global control in header (one tap Away/Home) + per-camera state in More menu. Show current mode clearly.

## 4. Defence schedule (EZVIZ)

- Read: `GET /api/device/defence/plan2` (pyEzvizApi `API_ENDPOINT_SET_DEFENCE_SCHEDULE` — confusing name, it's the read endpoint too).
- Edit: Only if pyEzvizApi shows exact request shape; otherwise read-only with follow-up note.
- UI: Show schedule in More menu or Settings; editing gated by confirmed shape.

## 5. Tests required (wiremock)

- EZVIZ `alarms` paging + cursor, success + error
- EZVIZ `alarm_picture` fetch + 2 MB cap + envelope decrypt vectors (fake key)
- EZVIZ `switchDefenceMode` POST `{groupId, mode}` success + 2009 (device offline)
- EZVIZ `defence/plan2` GET success + error
- Imou `alarms` list + `pic_url` presence
- Imou `modifyDeviceAlarmStatus` (motion on/off) — only for `defence_mode: false` path
- Thumbnail cache byte cap & eviction LRU
- Capability gating (`defence_mode` flag)
- SDK + host round-trip for both bridges
- Conformance 16/16 for ezviz and imou (existing conformance test)

## 6. Owner test on real H8c (batch C acceptance)

1. Trigger motion → toast shows thumbnail, notification centre shows thumbnail.
2. Click alarm → picture viewer opens, prev/next works, "Xem lại" opens playback at that timestamp.
3. Switch defence Home ↔ Away in header → EZVIZ app agrees.
4. Schedule read shows the plan; editing only if request shape confirmed.
5. Imou verified only against mocks.

---

**Next step**: implement the missing pieces following the existing patterns (QuickControls/CameraSettings seams, More-menu controls, modal.rs for popups).