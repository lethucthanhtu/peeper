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
| Read: `POST /api/device/queryMotionDetectArea`, form `subSerial`, `channelNo=1` | taken from EZVIZ Studio's legacy call; the owner's camera answers it with success (2026-12-04 log, HTTP 200, logged `code=200`) |
| Reply: `data.{width, height, area}`, where `area` is `height` comma-separated decimal row masks (older cameras) or base64 of one 4-byte word per row (the owner's camera) | **shape confirmed, values not.** On 2026-12-04 the owner's install logged the reply shape `{data:{area:string,height:int,width:int},resultCode:string,resultDes:string}` at HTTP 200 with a success result code (logged as `code=200`). The parser finds that shape (a test uses it). The read still failed, so the parser refused the values. The log has no values, so the check that failed is unknown: a grid size outside 1-32, an area that is not decimal masks (for example hex), a mask count other than `height`, or a mask wider than `width` (for example a left-aligned 32-bit mask). A JSON-quoted `area` string is also accepted, but nothing shows the camera sends one. A second log of the owner's install (build with the stats line) showed `grid:true`, `width:22`, `height:18`, `areaType:string`, `areaLen:96`, `areaChars:other`, `masks:null` and the refusal `area:notMasks`. 96 characters of base64 decode to 72 bytes, which is exactly 18 rows of one 4-byte word (22 columns fit in 32 bits). That is the working explanation, and the parser now reads that form. |
| Base64 `area`: one 4-byte word per row | **size confirmed, byte and bit order not.** Four layouts are possible: little- or big-endian, with the left column at bit `width - 1` (right-aligned) or at bit 31 (left-aligned). No camera value is known, so the reader tries all four and accepts the one whose words all fit the grid (no cell outside `width`). A reply that two layouts read into different rows is refused as `area:notMasks`, never guessed; one that no layout fits is `area:maskTooWide`. An area every layout reads the same (an empty one) is taken as little-endian, right-aligned, the most likely layout. A write uses the layout the read found, and the host reads the area back and restores the old one when it does not match, so a wrong guess cannot stay on the camera. The read-back decodes with the same guess, so it cannot prove the layout: only a non-empty area that exactly one layout fits **confirms** it. The bridge keeps the confirmed layout per camera in memory and uses it for later empty reads. While none is confirmed it still writes, logs a warn `writing the detection area` with `packing: unconfirmed` (layout name, rows and columns only), and answers `settings.set` with `unverified: true` (bridge protocol §8.1). A later read that confirms another layout than the one written is logged and replaces the cached one. Static analysis of EZVIZ Studio found only the call names, not the packing. |
| Unreadable reply | The bridge answers −32050 with `vendorCode` `area:<check>` (bridge protocol §8.1) and the app names the reason. The bridge log (`logs/bridge-ezviz.log`) gets an info `motion area reply` line for every reply, with the HTTP status, the result code, the shape and counts only: `width`, `height`, `areaType`, `areaLen`, `areaChars` (`digits`, `digitsAndSeparators`, `base64`, `hex` or `other`), `masks` and `maxMaskBits`. A base64 area adds `packedBytes` and `packing`, the names of the layouts that fit (`le-right`, `be-right`, `be-left`, `le-left`). A refused reply also gets a warn `unreadable cloud response` with `issue`. A cloud refusal gets `cloud call refused`. No line holds a value. |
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
