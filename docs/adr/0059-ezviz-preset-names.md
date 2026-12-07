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
- Do not call EZVIZ cloud preset endpoints or enable EZVIZ cloud preset capability until Q-13 is approved and the response and write shapes are verified with fixtures and a live check.
- For LAN EZVIZ devices, use ONVIF `GetPresets` when supported. The code and sanitized fixture confirm parsing of the ONVIF `<Name>` element, but whether the owner's H8c returns the same names configured in the EZVIZ app still awaits the approved hardware check.

## Consequences

Names configured by a provider now appear ahead of stale local overrides. When a provider gives no name, the local override remains useful. EZVIZ cloud preset names are not yet fetched, and rename remains local-only there until the gated cloud investigation is completed.

## Verification required

1. One approved LAN ONVIF `GetPresets` read against the H8c, recording only sanitized response shape and whether returned names match the EZVIZ app.
2. After Q-13 approval, investigate EZVIZ cloud list with synthetic fixtures/wiremock first; obtain separate approval before any cloud request and before any cloud write.
