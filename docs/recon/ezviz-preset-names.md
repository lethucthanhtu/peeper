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

Owner question Q-13 is pending for cloud calls. The CamDeck EZVIZ HTTP provider implements
the list (`list`), rename (`update`), goto and clear (`config` with `GOTO_PRESET` /
`CLE_PRESET`) calls as form POSTs with the field names recovered from Studio, behind the opt-in
gate `CAMDECK_EZVIZ_CLOUD_PRESETS=1` (off by default). With the gate off, nothing is sent and
every preset call returns `NotSupported`, as before. Saving a new position (`set`) stays
`NotSupported`: its reply carries no documented preset index. The reply is read tolerantly:
the preset array may sit under `presetList`, `presets` or `data`, at the top level or inside
`data`. Wiremock tests with a hand-written fixture
(`src/camdeck-bridge-ezviz/fixtures/preset-list.json`) cover the request shape; they are not
evidence that the vendor API accepts these requests. Status: fixed in code, awaiting live check.

## Current behavior

Provider-reported names take precedence over locally cached rename labels. A local label is a
fallback only when the provider supplies no name. An unsupported rename remains cached locally
and is reported as local-only, but cannot override a non-empty provider name after refresh.
With the cloud gate on, EZVIZ cloud cameras list cloud names and send renames to the cloud.
A LAN tile of an EZVIZ camera does not yet borrow names from its cloud twin; ONVIF tokens and
cloud indexes have not been shown to correspond.
See [ADR-0059](../adr/0059-ezviz-preset-names.md).
