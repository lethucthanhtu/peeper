# Detection area (task E)

Status: built. EZVIZ and Imou can read and write the motion detection area; LAN/ONVIF cameras
can only read it. This is read-only research: no real account, camera or cloud endpoint was
called. Every test uses wiremock, the bridge fakes or synthetic SOAP.

Legend: **verified** means checked against code we have (EZVIZ Studio's own calls, published
API docs or the ONVIF specification) and covered by tests. **Assumed** means inferred, not seen
working against a real camera. The owner must confirm assumed items on real hardware (see the
end of this note).

## Model

`camdeck_core::area::DetectionArea` is a brand-neutral grid: a zone kind (`Motion` or
`Human`), `rows` x `cols` (each 1..=32) and one bit per cell, row-major, `1` = watched. The
bridge protocol 1.3 carries it as the `detectionArea` setting (`settings.get` / `settings.set`,
value `{ kind, rows, cols, cells }`, where `cells` is a `0`/`1` string). The `detectionArea`
control flag advertises it. See `docs/bridge-protocol.md` §8.1 and conformance check 17.

Writes always send the **whole** area. There is no per-cell write, so a write is never
partial on our side.

## EZVIZ

| Item | Status |
|---|---|
| Read: `POST /api/device/queryMotionDetectArea`, form `subSerial`, `channelNo=1` | taken from EZVIZ Studio's legacy call; **not confirmed against a real reply** (shape log shows only key names and JSON types) |
| Reply: `data.{width, height, area}`, where `area` holds `height` comma-separated decimal row masks | **not confirmed.** The shape log records `{data:{area:string,height:int,width:int},resultCode:string,resultDes:string}` at HTTP 200, code 200. The parser now handles this exact wrapper shape, `resultCode`/`resultDes` siblings, and double-encoded JSON strings in `area`. Still refuses any area that is not exactly `height` masks that fit in `width` bits. The double-encoding hypothesis cannot be confirmed from the log (both normal and double-encoded strings appear as `string`). |
| Unreadable reply | The bridge log (`logs/bridge-ezviz.log`) gets a warn `unreadable cloud response` (call `motion area`) or `cloud call refused`, with the HTTP status, the vendor code and the key names and JSON types of the reply (never a value). Use that line to teach the parser the real shape. |
| Write: `POST /api/device/configMotionDetectArea`, form `subSerial`, `channelNo=1`, `area` | verified (Studio) |
| The left column is the most significant bit of each row mask | assumed (it matches Imou and the ONVIF bit order) |
| Typical grid is 22 x 18 | **assumed** (seen in Studio's UI; not confirmed by a real reply) |
| Offered when `supportExt` key 61 (sensitivity) is present | assumed (no separate area key has been found) |
| Error 2009 means the device is offline | verified (same code as the other legacy calls) |

## Imou / Dahua

| Item | Status |
|---|---|
| Read: `openapi/getDeviceAlarmParam` (`deviceId`, `channelId=0`) gives `row`, `column`, `region` | verified (Imou Open Platform docs) |
| Write: `openapi/setDeviceAlarmRegion` (`deviceId`, `channelId=0`, `region`) | verified (Imou Open Platform docs) |
| `region` is `row` comma-separated decimal masks, left column in the high bit | assumed (the docs give the format but no worked example) |
| Offered when the ability list has `AlarmMD` or `MotionDetect` | assumed |

## LAN / ONVIF (read only)

| Item | Status |
|---|---|
| Grid from the `tt:CellMotionEngine` analytics module (`CellLayout Rows/Columns`) | verified (ONVIF Analytics spec) |
| Watched cells from the `tt:CellMotionDetector` rule, `ActiveCells` = base64 of PackBits, one bit per cell, MSB first | verified (ONVIF Analytics spec; unit tests use the spec's examples) |
| The analytics configuration token comes from the profile (Media1 `VideoAnalyticsConfiguration`, Media2 `Configurations/Analytics`) | verified (spec) |
| EZVIZ and Imou cameras expose a cell motion rule over ONVIF | assumed; many firmwares do not |

**Why read only.** `ModifyRules` replaces the whole rule, including vendor parameters we do
not model (`MinCount`, `AlarmOnDelay` and others). Many cameras also keep their own motion
area apart from the ONVIF rule, so a write may change nothing that the camera actually uses
for alerts. Writing the area through ONVIF is therefore left out until it is tested on real
hardware. A LAN tile instead borrows the editable area of its cloud twin (the same camera in
an EZVIZ or Imou account, matched by serial) when there is one.

## Safety

- **Strict parsing.** A reply whose mask count, mask width or grid size does not match is
  refused as a protocol error. Peeper never shows or writes an area it misread.
- **Size must match.** A write is accepted only when its size equals the camera's current
  size, so a stale draft cannot reshape the grid.
- **Read back and restore.** Both bridges read the area back after a write. If it differs,
  they write the original back and report an error, so the camera keeps its previous area.
- **Host checks.** The host refuses malformed areas before they reach a bridge, and treats a
  malformed reply as a protocol error.
- **The app** sends a write only for an editable offer. On failure the editor keeps the
  draft and shows "Couldn't save … The camera keeps its previous area."
- **No secrets.** Serials stay out of logs and errors; logs carry the error kind only.

## Owner test list

1. **EZVIZ:** open **More → Show detection area** and compare the overlay with the EZVIZ
   app. Edit a few cells, save, then check the EZVIZ app shows the same cells and that alerts
   follow them. Confirm the bit order: mark only the top-left cell and check where it appears.
2. **Imou:** the same steps in the Imou Life app.
3. **ONVIF LAN camera with no cloud twin:** the overlay shows (if the firmware has a cell
   motion rule) and the menu says the area is read only.
4. **LAN camera that is also in a cloud account:** the menu offers **Edit**, and the change
   shows up in the vendor app.
5. **Overlay alignment:** zoom and pan a tile, then open it in fullscreen. The cells stay on
   the same part of the picture.
6. **Failure:** save while the camera is offline (unplug it). The editor shows the error,
   keeps the draft, and the vendor app still shows the old area.
