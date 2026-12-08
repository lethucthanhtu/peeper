# EZVIZ preset names

Research is offline unless a section explicitly says a live check was made. No secrets,
camera identifiers, addresses, or raw account responses belong in this document.

## LAN

The CamDeck ONVIF provider issues `GetPresets` and parses each `Preset` token, optional
`Name`, and optional PTZ position. A sanitized fixture at
`tests/fixtures/onvif/presets.xml` covers named, escaped, and unnamed presets. This confirms
the standard-protocol path for EZVIZ cameras that expose ONVIF presets; it does not establish
that the owner's H8c returns names configured in the EZVIZ app.

ONVIF `SetPreset` accepts a name when creating a preset. There is no rename-only operation;
using `SetPreset` with an existing token risks replacing its saved position. Rename therefore
remains unsupported over ONVIF.

### Live check (2026-12-08, approved, read-only)

One ONVIF `GetProfiles` + `GetPresets` against one of the owner's H8c cameras on the LAN, and one
ISAPI `GET /ISAPI/PTZCtrl/channels/1/presets` on port 80. No PTZ move, goto, set or remove; no
imaging; no cloud. Only the sanitized shape is recorded here.

- ONVIF `GetPresets`: 4 presets, numeric tokens. Every `Name` is empty or absent and no
  `PTZPosition` is returned. The parser is namespace-agnostic, so this is not a parsing gap.
  Whether the owner had named these presets in the EZVIZ app was not confirmed during the check;
  either way, the H8c does not expose EZVIZ app names over ONVIF.
- ISAPI: the camera answers HTTP 404 (`text/html`) without an authentication challenge; the
  Hikvision-style preset resource is not served on this model.

Conclusion: there is no LAN path to EZVIZ preset names on the H8c. LAN/ONVIF preset lists keep
showing the local fallback name (or "Position N"); the EZVIZ cloud list below is the only source
of the names set in the EZVIZ app.

## EZVIZ cloud

Static reverse engineering recorded in
[`ezviz-live-quality-light-presets.md`](ezviz-live-quality-light-presets.md) found legacy
endpoints `api/device/preset/list`, `set`, `update`, and `config` in the installed Studio
client. The list item model includes an index, channel, device serial, name, and picture URL.
The HTTP method, modern response envelope, and compatibility with current regional accounts
remain unverified.

The CamDeck EZVIZ HTTP provider implements
the list (`list`), rename (`update`), goto and clear (`config` with `GOTO_PRESET` /
`CLE_PRESET`) calls as form POSTs with the field names recovered from Studio. Q-13 was answered on
2026-12-08: the read-only list is on by default (verified below). Rename, goto and clear stay
behind the opt-in gate `CAMDECK_EZVIZ_CLOUD_PRESETS=1` (off by default); with the gate off, no
write is sent and those calls return `NotSupported`. Saving a new position (`set`) stays
`NotSupported`: its reply carries no documented preset index. The reply is read tolerantly:
the preset array may sit under `presetList`, `presets` or `data`, at the top level or inside
`data`. Wiremock tests with a hand-written fixture
(`src/camdeck-bridge-ezviz/fixtures/preset-list.json`) cover the request shape; they are not
evidence that the vendor API accepts these requests. The live check below verified the list
only.

### Live check (2026-12-08, approved under Q-13, read-only)

Run from a throwaway probe outside the repository that reused the app's stored session through
the bridge's own `HttpApi`; nothing was saved, and only the sanitized shape below was printed.
Calls made, in total: 3 device-list reads (`pagelist`) and 2 preset-list reads, spaced out, on
two of the owner's online PTZ cameras. No rename, set, goto, clear, PTZ move or settings call
was sent. No auth error, captcha or rate limit was seen.

- Request: `POST {apiDomain}/api/device/preset/list`, form fields `sessionId`, `channelNo=1`,
  `subSerial=<serial>`, `clientType=3`, `clientVersion=""`, with the usual `sessionId` and
  `featureCode` headers. The legacy v1 path is accepted by the current regional account.
- Reply: HTTP 200, JSON envelope `{"resultCode": "0", "resultDes": "...", "data": [...]}`. The
  array sits directly under `data` (no `presetList` wrapper). Each item has `channelNo`,
  `index` (number), `name` (string, the name set in the EZVIZ app, Unicode allowed), `picUrl`
  and `subSerial`. Only `index` and `name` are kept; `picUrl` (a signed picture URL) and
  `subSerial` are dropped by the parser and never logged.
- Camera A returned 8 presets, camera B 4 presets with indexes 1-4. Names were 3-15
  characters; one held non-ASCII (Vietnamese) letters; none held control characters.
- Camera B's cloud indexes 1-4 equal the 4 numeric ONVIF tokens of the LAN check above. That
  makes token = index plausible, but it was not proven that each token stores the same
  position as the cloud index of the same number.
- The bridge's existing tolerant parser read the real reply unchanged (checked through the
  gated `HttpApi::presets`).
- What failed: the first attempt never reached the vendor; the probe shell rewrote the path
  argument into a local file path (Git Bash path conversion), so the request was refused
  locally. Not a vendor error.

Limits: the list is per camera and per channel (channel 1 only is asked). Paging was not
seen and not needed at these sizes. Rename (`update`), goto/clear (`config`) and save (`set`)
remain unverified and were not called.

## Current behavior

Provider-reported names take precedence over locally cached rename labels. A local label is a
fallback only when the provider supplies no name. An unsupported rename remains cached locally
and is reported as local-only, but cannot override a non-empty provider name after refresh.
The cloud preset list is read by default as a read-only capability (`presetNames`, Q-13): a LAN
tile of an EZVIZ camera fills its blank ONVIF names with the cloud name of the same index,
taken from its linked cloud twin. The list is cached per camera for 10 minutes, also after an
error, and is not read when every name is already set. Rename, goto, clear and the cloud tile's
own preset list stay behind `CAMDECK_EZVIZ_CLOUD_PRESETS=1`. Token = index is assumed from the
check above; that each index stores the same position is still an owner live check.
See [ADR-0059](../adr/0059-ezviz-preset-names.md).
