# Clip export and cloud recordings (v3.1 batch E)

Status: clip export ships for EZVIZ SD playback. Cloud recordings are **listed** on the
timeline for EZVIZ and Imou, in their own colour. Playing them is a follow-up: the media
helper has no HTTP/HLS source yet, so `playback.open` with `source: "cloud"` still answers
`NOT_SUPPORTED`. Everything was checked against wiremock and the fake bridges only; no
real cloud was contacted.

## Step 0: audit

| Piece | Existed | Gap built here |
|---|---|---|
| SD playback (list, open, seek, timeline) | yes, EZVIZ | none; untouched |
| Remux to MP4 | live recorder (ADR-0013), fragmented MP4, no re-encode | `Recorder::start_clip`: one file written as `<name>.part`, stops at a media-time limit or a parameter-set change, renamed on success, deleted on cancel or error |
| Export flow | none | `clip.rs` (range dialog: `HH:MM:SS`, at most 10 min, alarm ±15 s by default) and `composition/clip.rs` (waits for playback, records, reports progress, cancels, reports the outcome once; the media seams are traits so it is tested with fake media) |
| Export UI | none | `ui/clip_export.rs`: dialog, progress card with cancel, toast with "Open folder"; "Save clip" and "Save picture" in the playback toolbar |
| Folder | recordings dir in config | `recordings.clip_dir` remembers the last folder; default is the Windows Videos folder |
| Snapshot during playback | snapshot of live tiles (`ui/snapshot.rs`) | the same path, wired to the playback tile |
| Capability | `clipExport` flag in capabilities v2 | EZVIZ reports `clipExport: true` (SD playback exists); Imou keeps `false` |
| Cloud listing, EZVIZ | `playback.list` answered `NOT_SUPPORTED` for cloud | `GET /v3/clouds/videos/list`; the plan flag from the device list |
| Cloud listing, Imou | no playback at all | `openapi/queryCloudRecords`; `playback.list` for `source: "cloud"` only |
| Timeline | SD segments | cloud segments merged in their own theme colour; clicking cloud-only time says playback is not available yet |

## No new RPC

`playback.list` already takes `source` (`sd` or `cloud`) and returns segments, and
`PlaybackCaps.cloud` already exists. Cloud listing therefore needs no protocol change. Clip
export is host-side: it replays the SD range through the existing `playback.open` and
records the tile, so no RPC is needed for it either.

## EZVIZ

- List: `GET /v3/clouds/videos/list?deviceSerial=…&channelNo=1&videoType=2&limit=100`
  with the `sessionId` header. `videos[].startTime/stopTime` are read as unix
  milliseconds. **Unconfirmed:** the `videos` key and the ms unit come from reading the
  Studio client, not from a captured answer.
- Plan: the device list (`/v3/userdevices/v1/resources/pagelist`) carries
  `CLOUD[serial].status`; `1` means an active plan and is reported as `PlaybackCaps.cloud`.
  No entry, or any other status, means no plan, and `playback.list` for cloud answers
  `NOT_SUPPORTED`. **Unconfirmed:** the meaning of the status values other than 1.
- Errors: 2009 offline, 401 expired session, anything else is a vendor error.
- The list call has a 20 s timeout. Segments are clipped to the asked range. Serials are
  checked before any request. URLs, `streamUrl` and `checkSum` are never logged or kept.
- The device verification code (batch C key path) is not needed to list. It is needed
  only to decrypt cloud video, so it belongs to the playback follow-up and is not read here.

## Imou

- List: `POST openapi/queryCloudRecords` with `token`, `deviceId`, `channelId: "0"`,
  `beginTime`/`endTime` as `yyyy-MM-dd HH:mm:ss` and `queryRange: "1-100"`.
- **Unconfirmed time zone:** the docs do not say whether the times are UTC or camera-local.
  The request widens the range by 14 h on each side, the answer is read as UTC (or as unix
  s/ms when it is a number), and the bridge clips the result to the asked range. A camera
  on local time would show its segments shifted by its offset; the owner test with a real
  Imou camera will settle it.
- No plan: an empty or missing `records` is no recordings. DV1007 is offline.
- Plan detection is **ability-based** (`CloudStorage` in the device abilities), not a
  confirmed active plan; `getStorageStrategy` would confirm it (follow-up).
- Imou has no SD playback in the bridge, so `clipExport` stays `false`. Its device caps
  still report `sd: true`; that is an older gap and is left as it was.

## Follow-ups

- Cloud playback: an HTTP/HLS source in the media helper, then `playback.open` for cloud
  (EZVIZ also needs the verification code to decrypt).
- A folder picker for the clip folder (today the dialog takes a typed path, checked like
  the recordings folder).
- Confirm the EZVIZ `CLOUD.status` values and the list's time unit on a camera with a plan.
- Imou: `getStorageStrategy` for a confirmed plan, the time zone of `queryCloudRecords`,
  and SD playback (then fix `sd: true`).
