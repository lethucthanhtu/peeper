# Detection area (task E)

Status: built. EZVIZ and Imou can read and write the motion detection area; LAN/ONVIF cameras
can only read it. This is read-only research: no real account, camera or cloud endpoint was
called. Every test uses wiremock, the bridge fakes or synthetic SOAP.

Legend: **verified** means checked against code we have (EZVIZ Studio's own calls, published
API docs or the ONVIF specification) and covered by tests. **Confirmed by static analysis**
means read out of the vendor client's code, not seen on a live camera. **Assumed** means
inferred, not seen working against a real camera. The owner must confirm assumed items on real hardware (see the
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
| Reply: `data.{width, height, area}`, where `area` is `height` comma-separated decimal row masks (older cameras) or base64 of one 4-byte word per row (the owner's camera) | **confirmed.** The shape was seen in the owner's install log (2026-12-04): `{data:{area:string,height:int,width:int},resultCode:string,resultDes:string}` at HTTP 200 with a success result code. A second log with the stats line showed `grid:true`, `width:22`, `height:18`, `areaType:string`, `areaLen:96`, `areaChars:other`, `masks:null`. 96 base64 characters are 72 bytes, exactly 18 rows of one 4-byte word, which the layout below explains. A JSON-quoted `area` string is also accepted, but nothing shows the camera sends one. |
| Base64 `area`: one 4-byte word per row | **confirmed by static analysis of the vendor's desktop client** (see "How the packed layout was found" below). The `area` is base64 of exactly `height * 4` bytes; the vendor ignores it otherwise. Row `i` (0 = the top row) is bytes `4i..4i+4` read **big-endian**. Cell (row `i`, column `j`), `j = 0` being the leftmost column, is watched when `(word >> j) & 1` is 1, so the **left column is bit 0**. The encoder is the exact inverse (`word \|= 1 << j`). Peeper keeps the left column in bit `width - 1` of its row masks, so reading and writing reverse the low `width` bits of each word. The reader refuses a length other than `height * 4` (`area:maskCount`) and a word with a set bit at position `width` or above (`area:maskTooWide`); an empty area is fine. A write uses the form the camera answered in (packed or decimal), and the host reads the area back and restores the old one when it does not match. Packed reads and writes are always full confidence: the bridge no longer guesses a layout, keeps one per camera or answers `unverified`. |
| Unreadable reply | The bridge answers −32050 with `vendorCode` `area:<check>` (bridge protocol §8.1) and the app names the reason. The bridge log (`logs/bridge-ezviz.log`) gets an info `motion area reply` line for every reply, with the HTTP status, the result code, the shape and counts only: `width`, `height`, `areaType`, `areaLen`, `areaChars` (`digits`, `digitsAndSeparators`, `base64`, `hex` or `other`), `masks` and `maxMaskBits`. A base64 area adds `packedBytes`, which must be `height * 4`. A refused reply also gets a warn `unreadable cloud response` with `issue`. A cloud refusal gets `cloud call refused`. No line holds a value. |
| Write: `POST /api/device/configMotionDetectArea`, form `subSerial`, `channelNo=1`, `area` | verified (Studio) |
| The left column is the most significant bit of each decimal row mask | assumed (it matches Imou and the ONVIF bit order); the packed form is the opposite, left column in bit 0, and is converted on read and write |
| Typical grid is 22 x 18 | **assumed** (seen in Studio's UI; not confirmed by a real reply) |
| Offered when `supportExt` key 61 (sensitivity) is present | assumed (no separate area key has been found) |
| Error 2009 means the device is offline | verified (same code as the other legacy calls) |

### How the packed layout was found

The layout comes from static analysis of the vendor's desktop client (EZVIZ Studio): reading its
code without running it, calling any cloud or touching any camera. Four routines hold all of it:

- **The slot that takes the cloud reply.** It decodes the base64 `area` and checks that the byte
  count equals `height * 4`; on any other length the area is dropped. This is why a wrong length
  is `area:maskCount` here and not a guess.
- **The decoder.** For each row it reads four bytes as one big-endian 32-bit word, then loops over
  32 bits with `push(word & 1); word >>= 1`. The first value pushed is bit 0, and it is the first
  cell of the row, so cell `j` is `(word >> j) & 1`. The result is a row of cells, one row per word.
- **The painter.** It draws cell `j` of a row at `x = cellWidth * j` and row `i` at the matching
  `y`. Column 0 is therefore the left edge and row 0 is the top, which fixes the meaning of the bit
  order on screen.
- **The encoder.** It walks the same grid and does `word |= 1 << j` for each watched cell, then
  writes the word big-endian. It is the exact inverse of the decoder.

Together they give the layout in the table above. The 22 x 18 grid of the owner's camera fits:
22 columns use bits 0 to 21 of a 32-bit word, and 18 rows make 72 bytes.

This replaces an earlier approach that tried four layouts (little- or big-endian, left column at
bit `width - 1` or at bit 31) and refused or marked `unverified` any reply it could not settle.
The tests cover the owner's shape (a 22 x 18 area, 72 bytes, word `0x003FFC00` per row, columns 10
to 21), a single left and a single right column, a hand-built vector (cells 0, 2 and 21 give the
bytes `00 20 00 05`), round trips at widths 1, 22 and 32, and the error cases.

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
   follow them.
2. **Imou:** the same steps in the Imou Life app.
3. **ONVIF LAN camera with no cloud twin:** the overlay shows (if the firmware has a cell
   motion rule) and the menu says the area is read only.
4. **LAN camera that is also in a cloud account:** the menu offers **Edit**, and the change
   shows up in the vendor app.
5. **Overlay alignment:** zoom and pan a tile, then open it in fullscreen. The cells stay on
   the same part of the picture.
6. **Failure:** save while the camera is offline (unplug it). The editor shows the error,
   keeps the draft, and the vendor app still shows the old area.
