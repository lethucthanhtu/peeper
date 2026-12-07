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

An approved read-only H8c `GetPresets` request is still required to confirm returned names
and their correspondence to names in the EZVIZ app. No LAN call was made for this change.

## EZVIZ cloud

Static reverse engineering recorded in
[`ezviz-live-quality-light-presets.md`](ezviz-live-quality-light-presets.md) found legacy
endpoints `api/device/preset/list`, `set`, `update`, and `config` in the installed Studio
client. The list item model includes an index, channel, device serial, name, and picture URL.
The HTTP method, modern response envelope, and compatibility with current regional accounts
remain unverified.

Owner question Q-13 is pending for cloud calls. The CamDeck EZVIZ HTTP provider continues to
return `NotSupported` without sending a request; cloud preset names and writes are not enabled.
Wiremock/fake tests are not evidence that the vendor API accepts these requests.

## Current behavior

Provider-reported names take precedence over locally cached rename labels. A local label is a
fallback only when the provider supplies no name. An unsupported rename remains cached locally
and is reported as local-only, but cannot override a non-empty provider name after refresh.
See [ADR-0059](../adr/0059-ezviz-preset-names.md).
