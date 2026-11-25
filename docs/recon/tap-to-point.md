# Tap-to-point PTZ and digital zoom (v3.1 batch D)

Status: built for EZVIZ (tap-to-point), gated off on Imou (no verified screen-coordinate API),
and app-side digital zoom for every camera. EZVIZ request shapes follow pyEzvizApi (Apache-2.0);
Imou analysis follows the Imou Open Platform docs and pyimouapi / imouapi (MIT). Every test uses
wiremock or the bridge fakes; no real camera or account was touched.

## Step 0: audit (before this batch)

| Piece | Existed | Gap built here |
|---|---|---|
| Core `PtzCaps` | `tap_to_point: bool` already existed (`camdeck-core/src/caps.rs`) | kept as-is (task calls it `ptz_point`; wire flag is `ptz.tapToPoint` in v1.2) |
| Core `Ptz` trait | `continuous_move`, `stop`, presets only | defaulted `Ptz::point(&self, x: f32, y: f32)` returning `NotSupported` |
| Bridge protocol | `ptz.tapToPoint` flag in §5.2; no method | `ptz.point` RPC (`{ deviceId, x, y }` -> `null`), schema regenerated |
| Bridge host (`BridgeDevice`) | `continuous_move`, `stop`, presets | `Ptz::point` gated on `ptz.tap_to_point` and finite `[0, 1]` coordinates |
| EZVIZ bridge | `ptzControl` continuous move only | `PUT /v3/iot-feature/action/{SERIAL}/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition`, `tapToPoint` flag |
| Imou bridge | `controlMovePTZ` + collections only; `tap_to_point: false` | kept `tap_to_point: false`; explicit `ptz.point` -> `-32010` (`NOT_SUPPORTED`) |
| LAN ONVIF | `ContinuousMove`, `Stop`, presets | kept `tap_to_point: false` (no ONVIF image-frame 3D position); LAN tile borrows cloud twin's `tap_to_point` |
| PTZ routing (`ptz_routing.rs`, `tiles.rs`) | routes continuous move/stop to LAN or cloud fallback | `point_device()` routes tap-to-point to own device or matching cloud twin even when LAN ONVIF arrows are active |
| Tile digital zoom | none (`tile::fit` drew UV `[0,1]x[0,1]` always) | `ui/zoom.rs`: pure render-side UV zoom/pan, wheel/pinch, drag pan, double-click reset, zoom pill |
| Tile tap-to-point UI | none (pad, keyboard, presets only) | PTZ tap-to-point mode toggle, zoom-aware letterbox/pillarbox mapping, 500 ms rate limit, fading click marker |

## Protocol choice

Tap-to-point is a dedicated RPC method `ptz.point` (`{ deviceId, x, y }` -> `null`) rather than
a variant on `ptz.move`:

1. `ptz.move` carries continuous velocities in `[-1, 1]` and arms a mandatory safety auto-stop
   timer (`timeoutMs`, conformance check 9), always paired with `ptz.stop` on release.
2. Tap-to-point is a one-shot action using normalized image coordinates `x, y in [0, 1]`
   (`(0, 0)` top-left, `(1, 1)` bottom-right) with no continuous motion timer and no follow-up
   `ptz.stop`.
3. Separate discrete methods match the existing protocol style (`ptz.presets.goto`,
   `device.reboot`) and keep `ptz.move` wire-compatible with 1.0/1.1 bridges.

Host capability gating refuses `Ptz::point` with `Error::NotSupported` when `ptz.tap_to_point`
is false before sending any RPC. Bridges also enforce `tapToPoint` (`-32010`) and finite
`[0, 1]` bounds (`-32602`).

## Vendor findings

### EZVIZ (`camdeck-bridge-ezviz`)

Verified from `RenierM26/pyEzvizApi` (`pyezvizapi/cloud/operations/intercom.py`,
`pyezvizapi/cloud/operations/controls.py`, `pyezvizapi/cloud/endpoints.py`):

- Method & path: `PUT /v3/iot-feature/action/{SERIAL_UPPER}/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition`
- Headers: standard EZVIZ headers (`sessionId`, `featureCode`, common headers) + `Content-Type: application/json`
- Body:
  ```json
  {
    "positionCtrlType": "point",
    "zoomType": "zoomIn",
    "positionPoint": { "x": 0.5, "y": 0.5 },
    "positionRect": { "height": 1.0, "width": 1.0, "x": 0.0, "y": 0.0 }
  }
  ```
- Coordinate system: normalized image coordinates `x in [0, 1]` (left to right), `y in [0, 1]`
  (top to bottom). Serial is validated before any request and uppercased in the path.
- Capability flag: reported as `ptz.tapToPoint: true` on EZVIZ PTZ cameras (`supportExt` keys
  `154`, `30`, `31`). Note: `pyEzvizApi` does not gate `ptz_control_coordinates` on a separate
  `supportExt` key (`SupportPtzManualCtrl = 586` is unconfirmed on the base H8c), so gating on
  PTZ avoids hiding the feature on H8c; if a specific model rejects the IoT action, the cloud
  returns a vendor error which is logged without breaking continuous PTZ.
- Errors: `2009` -> `DeviceOffline`, `401`/`403` -> `SessionExpired` (auto-refreshed once),
  other vendor codes -> `Vendor { code }`.

### Imou (`camdeck-bridge-imou`)

Verified from Imou Open Platform docs (`open.imoulife.com`) and `user2684/imouapi` (`imouapi/api.py`):

- Imou exposes `controlMovePTZ` (directional move `0..=10` + `duration`) and
  `controlLocationPTZ(deviceId, channelId, h, v, z)` where `h in [-1, 1]`, `v in [-1, 1]`,
  `z in [0, 1]`.
- `controlLocationPTZ` takes **absolute physical motor coordinates** (pan/tilt/zoom angles),
  not normalized image-frame click coordinates. Mapping a video click `(x, y)` to absolute motor
  angles is impossible without the camera's current motor orientation and horizontal/vertical FOV.
- No verified screen-coordinate / 3D-position endpoint exists on the Imou Open Platform.
- Therefore `ptz.tapToPoint` stays `false` on both bridge capabilities and every Imou device,
  and `ptz.point` returns `-32010` (`NOT_SUPPORTED`).

### LAN ONVIF (`camdeck-lan`)

- Standard ONVIF PTZ defines `ContinuousMove`, `RelativeMove`, and `AbsoluteMove` in motor
  space, not image-frame click-to-center coordinates; consumer cameras (H8c, Imou) commonly
  reject `RelativeMove`/`AbsoluteMove`.
- `LanDevice` keeps `tap_to_point: false` and inherits the default `Ptz::point` (`NotSupported`).
- In `camdeck-app`, `Tiles::point_device` and `Tiles::capabilities` let a LAN tile borrow
  `tap_to_point` from its serial-matched cloud twin (just like `quick_controls` and
  `maintenance`), so an H8c viewed over LAN RTSP/ONVIF still gets tap-to-point via its EZVIZ
  cloud twin without affecting LAN ONVIF arrow/preset PTZ.

## App gesture rules (digital zoom + tap-to-point)

1. **Digital zoom** (all cameras, pure render-side UV crop, aspect-kept, works in grid and
   fullscreen):
   - Scale range: `1.0x..=8.0x`, stored in normalized video space `(scale, center)` so entering
     or leaving fullscreen preserves the zoom region and aspect ratio.
   - **Mouse wheel / trackpad pinch** over a tile with a video frame zooms around the cursor.
   - **Primary drag** when zoomed (`scale > 1.0`) pans the viewport, clamped so the UV rect stays
     within `[0, 1] x [0, 1]`.
   - **Double-click** when zoomed resets zoom to `1.0x` (does not toggle fullscreen or fire
     tap-to-point). Double-click when unzoomed (`1.0x`) toggles fullscreen as before.
   - **Zoom indicator**: a compact clickable pill (`2.5x`) in the top-right below the title bar
     resets to `1.0x` on click.
2. **Tap-to-point** (only on cameras with `ptz.tap_to_point`):
   - Toggled per tile via a compact target pill next to the PTZ speed pill.
   - Single primary click (not a drag, not a double-click, no open dialog/popup/state card)
     while tap-to-point mode is ON maps the click from the displayed letterboxed/pillarboxed
     `video_rect` through the active digital zoom UV transform to normalized video coordinates
     `(x, y) in [0, 1]`.
   - Clicks outside `video_rect` (on letterbox/pillarbox bars) are ignored.
   - Rate-limited to at most one command per `500 ms` per tile to prevent flooding.
   - Draws a brief (`800 ms`) fading accent ring + crosshair marker at the clicked point.

## Follow-ups

- Verify `CtrlPTZ3DPosition` coordinate orientation (especially Y top-to-bottom) and response
  on the owner's real H8c.
- If a future H8c firmware exposes a dedicated `supportExt` bit (such as `586`) reliably across
  models, narrow `tap_to_point` detection accordingly.
