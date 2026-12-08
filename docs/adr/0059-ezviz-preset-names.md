# ADR-0059: Provider preset names are canonical

- Status: accepted
- Date: 2026-12-08
- Relates to: ADR-0056 (preset thumbnails and names), ADR-0008 (local config)

## Context

Peeper stores user-edited preset labels in `Config.preset_names`, while ONVIF and bridge providers also return names. Letting the local cache always win hides names configured in the EZVIZ app or on the camera. ONVIF `GetPresets` already parses each provider's `<Name>`; ONVIF has no safe rename-only operation because `SetPreset` can overwrite the saved position.

EZVIZ Studio's installed binaries statically identify the legacy `api/device/preset/list`, `set`, `update`, and `config` endpoints. The list response envelope, modern regional account compatibility, and write behavior have not been verified. Cloud calls are not authorized while owner question Q-13 is pending.

## Decision

- Display a non-empty provider preset name before a cached local name.
- Use the local name only when the provider name is blank. Names come from the provider list the app last received; this decision does not change how a failed list refresh is handled.
- Keep the existing local rename cache and explanatory unsupported/failure message. A local-only rename is therefore not displayed over a non-empty provider name after refresh; this avoids presenting a divergent label as the camera's name.
- LAN: the approved read-only live check (2026-12-08, `docs/recon/ezviz-preset-names.md`) found that the owner's H8c returns ONVIF presets with numeric tokens and no names, and does not serve the ISAPI preset resource (HTTP 404). There is no LAN source of EZVIZ app names, so no LAN-side name logic was added; ONVIF names are still shown for cameras that return them.
- Cloud: the EZVIZ HTTP provider implements `api/device/preset/list` (names), `api/device/preset/update` (rename write-through) and `api/device/preset/config` (`GOTO_PRESET` to move to a listed preset, `CLE_PRESET` to remove one) as form POSTs with the fields recovered from Studio. All of it sits behind the opt-in gate `CAMDECK_EZVIZ_CLOUD_PRESETS=1`, off by default. With the gate off, no request is sent and every preset call returns `NotSupported`; with it on, PTZ cameras report the preset capability. Goto is included so a listed cloud preset is usable, not only visible.
- Saving a new position (`api/device/preset/set`) stays `NotSupported`: Studio's form carries no index and the reply shape that would return one is unknown.
- The gate stays off until Q-13 is approved and one live check confirms the method, the reply envelope and that current regional accounts accept these legacy v1 paths. Status: fixed in code, awaiting live check.

## Consequences

Names configured by a provider appear ahead of stale local overrides, and a local override remains useful when a provider gives no name. On the default build, EZVIZ cameras behave as before: no cloud preset calls, local names only. Turning the gate on (after approval) gives EZVIZ cloud cameras their EZVIZ app names, renames that reach the EZVIZ app, and goto/remove. Only wiremock tests with a hand-written fixture back these calls today.

Follow-up, done in the addendum below: a LAN tile of an EZVIZ camera borrows names from its cloud twin's list.

## Addendum (2026-12-08): read-only cloud names for LAN tiles

Q-13 allowed reading the EZVIZ cloud preset list. One live check (`docs/recon/ezviz-preset-names.md`) confirmed the reply envelope, that the regional account accepts the legacy path, and that one camera's cloud indexes 1-4 match its four ONVIF tokens.

- The bridge reports a new read-only PTZ capability `presetNames` for every EZVIZ PTZ camera. It allows only `ptz.presets.list`; it is on by default. The `presets` capability and every write (rename, goto, clear) stay behind `CAMDECK_EZVIZ_CLOUD_PRESETS=1`. Names are cleaned of control and bidi characters and capped in length.
- A LAN tile borrows names only when its camera is linked to a cloud twin by serial (the existing twin link) and its presets come from the camera itself. Each blank ONVIF name takes the non-blank cloud name with the same number (token = index). A name the camera reports still wins; a token missing from the cloud list stays blank, then falls back to the local name and **Position N** (the order above).
- The cloud list is read when the preset list is fetched (probe, refresh, save, delete, rename), never per frame. It is cached per twin for 10 minutes; a failed read is cached too, logged at debug level with the error kind only, and the local names stay. The cloud is not asked when every name is already set.
- The PTZ menu, preset schedule picker, detection area list and MCP `ptz_goto_preset` read the same preset list, so they all show the borrowed names.

Still open: that each index stores the same position as the ONVIF token with that number (owner live check), and the gated writes.

## Verification required

1. Done 2026-12-08: one approved LAN ONVIF `GetPresets` and one ISAPI GET against the H8c (no names over ONVIF; ISAPI 404).
2. Done 2026-12-08 under Q-13: one cloud preset list on two cameras, sanitized reply shape recorded. Still needs separate approval: a rename and a goto (cloud write and PTZ move).
3. Owner live check: the preset names of an EZVIZ LAN tile match the EZVIZ app.
