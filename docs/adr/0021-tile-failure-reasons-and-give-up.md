# ADR-0021: Tile failure reasons, giving up, and retry on network return

- Status: accepted
- Date: 2026-11-26

## Context

A cloud camera whose media helper exits about 2 s after each spawn showed "Đang kết nối lại"
forever. The tile never said why, retried on the normal backoff without end, and after the
network came back a waiting tile only retried at its next backoff tick (up to a minute).

## Decision outcome

- The tile machine (`camdeck_media::session`) names each failure with a `Reason`:
  `Offline` (offline, timeout), `Cloud` (vendor error, rate limit) or `Stream` (media, I/O,
  internal error, a stall or a `stream.ended`). Every failed attempt shows
  `Hint::Retrying(reason)`, so the tile says why within one attempt.
- The same reason three times in a row (`GIVE_UP_AFTER`) stops fast retries: the tile shows
  `Hint::Unreachable(reason)` ("Không kết nối được" with the reason and a Retry button) and
  retries in the background every `SLOW_RETRY` (60 s). A different reason restarts the
  count; a first frame, Retry and Resume clear it.
- The hidden shell window registers `NotifyUnicastIpAddressChange`. A new or newly usable
  IP address becomes `ShellEvent::NetworkChanged`, handled like resume from sleep
  (`Msg::Resumed`): waiting tiles retry at once, live tiles ignore it.
- The EZVIZ bridge ends a session when two helpers in a row exit within 5 s of their spawn
  with the same stderr reason, instead of waiting for the fourth exit, so the tile hears of
  the failure in about 5 s instead of about 10 s.
- A cloud device that matches a LAN camera has no tile of its own, so its video already
  stays on the LAN path; no extra fallback is needed.

## Consequences

- A dead camera costs one attempt a minute instead of one every few seconds.
- The bridge's `stream.ended` reason does not reach the tile yet (the host drops it), so a
  bridge-ended stream always reads as `Stream`; carrying it needs a `ProviderEvent` change.
- Any address change (VPN, virtual adapters) also triggers a retry of waiting tiles; that is
  cheap because live tiles ignore it.

## Amendment

ADR-0028 adds a wake grace: an offline stream end on a tile that never showed a frame is
exempt from the give-up for 45 s and shown as "Waking the camera". After the grace, the
rules above apply unchanged.
