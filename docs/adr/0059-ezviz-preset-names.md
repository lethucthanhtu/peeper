# ADR-0059: Provider preset names are canonical

- Status: accepted
- Date: 2026-12-08
- Relates to: ADR-0056 (preset thumbnails and names), ADR-0008 (local config)

## Context

Peeper stores user-edited preset labels in `Config.preset_names`, while ONVIF and bridge providers also return names. Letting the local cache always win hides names configured in the EZVIZ app or on the camera. ONVIF `GetPresets` already parses each provider's `<Name>`; ONVIF has no safe rename-only operation because `SetPreset` can overwrite the saved position.

EZVIZ Studio's installed binaries statically identify the legacy `api/device/preset/list`, `set`, `update`, and `config` endpoints. The list response envelope, modern regional account compatibility, and write behavior have not been verified. Cloud calls are not authorized while owner question Q-13 is pending.

## Decision

- Display a non-empty provider preset name before a cached local name.
- Use the local name only when the provider name is blank. If a refresh fails, retain the last successfully loaded provider list, so its names remain visible; a local name remains fallback for provider entries without names.
- Keep the existing local rename cache and explanatory unsupported/failure message. A local-only rename is therefore not displayed over a non-empty provider name after refresh; this avoids presenting a divergent label as the camera's name.
- LAN: the approved read-only live check (2026-12-08, `docs/recon/ezviz-preset-names.md`) found that the owner's H8c returns ONVIF presets with numeric tokens and no names, and does not serve the ISAPI preset resource (HTTP 404). There is no LAN source of EZVIZ app names, so no LAN-side name logic was added; ONVIF names are still shown for cameras that return them.
- Cloud: the EZVIZ HTTP provider implements `api/device/preset/list` (names), `api/device/preset/update` (rename write-through) and `api/device/preset/config` (`GOTO_PRESET` to move to a listed preset, `CLE_PRESET` to remove one) as form POSTs with the fields recovered from Studio. All of it sits behind the opt-in gate `CAMDECK_EZVIZ_CLOUD_PRESETS=1`, off by default. With the gate off, no request is sent and every preset call returns `NotSupported`; with it on, PTZ cameras report the preset capability. Goto is included so a listed cloud preset is usable, not only visible.
- Saving a new position (`api/device/preset/set`) stays `NotSupported`: Studio's form carries no index and the reply shape that would return one is unknown.
- The gate stays off until Q-13 is approved and one live check confirms the method, the reply envelope and that current regional accounts accept these legacy v1 paths. Status: fixed in code, awaiting live check.

## Consequences

Names configured by a provider appear ahead of stale local overrides, and a local override remains useful when a provider gives no name. On the default build, EZVIZ cameras behave as before: no cloud preset calls, local names only. Turning the gate on (after approval) gives EZVIZ cloud cameras their EZVIZ app names, renames that reach the EZVIZ app, and goto/remove. Only wiremock tests with a hand-written fixture back these calls today.

Follow-up, not done: a LAN tile of an EZVIZ camera could borrow names from its cloud twin's list. That needs the cloud list verified first and evidence that ONVIF preset tokens match cloud preset indexes.

## Verification required

1. Done 2026-12-08: one approved LAN ONVIF `GetPresets` and one ISAPI GET against the H8c (no names over ONVIF; ISAPI 404).
2. After Q-13 approval: with the gate on, one cloud preset list against the owner's account, recording only the sanitized reply shape; then separate approval for a rename and a goto (cloud write and PTZ move).
