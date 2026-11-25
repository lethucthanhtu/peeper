# EZVIZ quick controls

Quick controls are the one-tap camera settings that sit in a tile's More menu: privacy, auto-tracking, the alarm light, image flip and the siren. Request shapes follow pyezvizapi. None of the calls below was sent to a real camera; the tests run against wiremock and the in-process fake cloud.

## Calls

| Control | Read | Write |
|---|---|---|
| Privacy | `SWITCH` row type `7` (lens cover) or `21` (sleep) | PUT `/v3/devices/{serial}/0/{enable}/{type}/switchStatus`, no body, `enable` 1 or 0 |
| Auto-tracking | `SWITCH` row type `650`, or `25` on some firmwares | same as privacy |
| Alarm light | `SWITCH` row type `303` | same as privacy |
| Siren | none (latched in memory) | PUT `/v3/devices/{serial}/0/sendAlarm`, form `enable=2` (start) or `enable=1` (stop) |
| Image flip | none (latched in memory) | PUT `/v3/basics/v1/devices/{serial}/1/CENTER/mirror`, no body; it toggles 180° from the current picture |

`SWITCH` rows come from the device list: GET `/v3/userdevices/v1/resources/pagelist` with `SWITCH` added to `filter`. Each row is `{type, enable, channelNo?}`. On the device calls, vendor code `2009` means the camera is not reachable.

## Capability gating

A control is offered only when the device reports it:

- A switch control needs its `SWITCH` row.
- The siren needs `supportExt` key `7` (SupportAlarmVoice) or `214` (SupportSiren).
- The alarm light needs `supportExt` key `113` (SupportAlarmLight).
- Image flip needs `supportExt` key `37` (SupportMirrorCenter).

The host refuses a control that is not flagged with `NotSupported` before it reaches the bridge.

## App behaviour

- Opening the More menu reads every offered control.
- A change shows at once and rolls back with an error banner if the call fails.
- When a stream fails, the tile reads privacy once. If privacy is on, the tile shows a calm "Privacy on" card instead of the error. Turning privacy off restarts the stream.
- The siren asks for confirmation before it starts. While it is on, the tile shows a red pill that stops it.
- A LAN tile borrows the controls of its cloud twin, matched by serial.

## Open points

- Siren auto-stop (Batch B): the bridge now expires the latched siren state after the 60 s EZVIZ alarm duration (and the app UI clears the red siren pill on the same timer), while `imageFlip` reads back the real IoT `VideoAdjustment.ImageFlip` state when reported in `FEATURE_INFO` (falling back to the legacy toggle latch otherwise).
- Switch type `25` versus `650` for tracking, and `7` versus `21` for privacy, needs confirming on the owner's H8c.
- See [detection-and-night-vision.md](detection-and-night-vision.md) for Batch B (sensitivity, human/vehicle detection, night vision).
