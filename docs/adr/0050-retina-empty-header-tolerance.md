# ADR-0050: Vendored retina that accepts empty RTSP header values

- Status: Accepted
- Date: 2026-12-07
- Relates to: ADR-0017 (push-to-talk over the ONVIF backchannel), `docs/research/device-bugs-2026-12.md` (Item 3), `third_party/retina/CAMDECK-PATCH.md`

## Context

Talk (push-to-talk) did not work on the owner's EZVIZ H8c. The research note found one primary cause: the camera answers the backchannel `PLAY` with an empty header, `RTP-Info: `. The log shows the camera's reply, and an offline reproduction with a fake server gives the same error text.

- RFC 2326 section 4.2 defines `message-header = field-name ":" [ field-value ] CRLF`, so the value is optional and the empty header is legal.
- retina 0.4.22 rejects any empty header value, so the whole `PLAY` reply fails to parse. The talk session then ends with an RTSP framing error. 14 of the 20 failed talk attempts in one day's log were this error.
- retina 0.4.21 has the same check, so a downgrade does not help.
- ADR-0017 tests did not catch it, because its fake server answered `PLAY` with no `RTP-Info` at all.

The camera still offers a usable track: the probe log shows `PCMU/8000` and `MPEG4-GENERIC/16000` as `a=sendonly`, and CamDeck picks PCMU.

## Decision

Vendor retina 0.4.22 in `third_party/retina` with a minimal patch, and point the workspace at it with `[patch.crates-io] retina = { path = "third_party/retina" }` in the root `Cargo.toml`.

- Every change is marked `// camdeck patch:`, with three tests. Empty header values now parse, and an empty `RTP-Info` entry is skipped. An empty session id is still refused. Two read-only accessors on retina's `Error` let CamDeck classify a failure without parsing its text, which names peer addresses. `third_party/retina/CAMDECK-PATCH.md` lists every change.
- No upstream pull request is sent. That is an outward-facing action, so it is the owner's call.
- The same change makes talk sessions end cleanly and fail with a specific message. These parts are not about the vendored crate, but they belong to the same fix:
  - Talk sessions join a retina `SessionGroup` with `TeardownPolicy::Always`, and the next talk waits up to about 500 ms for the TEARDOWN of the previous one. The failed sessions that were never torn down probably filled the camera's session limit and caused the `os error 10054` resets seen in bursts (inferred, not confirmed).
  - After a failed talk, the same tile waits about 1.5 s before it accepts a new press.
  - The backchannel probe does not run while a talk session is alive.
  - Two new banners replace the generic "Can't talk to the camera" where the cause is known: "The camera answered in an unexpected way." and "The camera closed the connection. Try again in a moment."
  - The RTSP stage (`describe`, `setup`, `play`, `sending`) is logged at debug level.

## Options considered

- **A. Vendored, patched retina.** Chosen. It is the smallest change, it was proven offline with the camera's exact reply, and it fixes the same latent bug for live view on other cameras.
- **B. Our own minimal RTSP talk client** (DESCRIBE, SETUP, PLAY, interleaved RTP, Digest and Basic auth). Rejected: about 400 lines and a second RTSP stack for a one-header bug.
- **C. A loopback shim** that removes the bare `RTP-Info: ` line from the `PLAY` reply before retina sees it. Rejected: about 80 lines of protocol-rewriting code to maintain, and retina would see `127.0.0.1` as the base URL.

## Consequences

- **Maintenance cost.** We carry a copy of a third-party crate. It does not get upstream fixes by itself. When retina is upgraded, check whether upstream accepts empty header values: if it does, delete `third_party/retina` and the `[patch.crates-io]` entry; if not, re-vendor the new version and re-apply the marked lines.
- **Licence.** retina is MIT OR Apache-2.0. Both licence texts are in `third_party/retina/`, and `THIRD_PARTY_NOTICES.md` names the crate as modified. `deny.toml` needs no change: a path patch is not an unknown registry or git source, and the licence is already allowed.
- **Tooling.**
  - The crate is in `workspace.exclude`, so the workspace fmt, clippy and test steps skip it. Its own tests run from a scratch copy, as described in `CAMDECK-PATCH.md`.
  - `_typos.toml` excludes `third_party/`.
  - `.gitattributes` marks `third_party/retina/src/**/testdata/**` as `-text`, so the test data stays byte-exact.
- **Still not verified.** Whether the H8c plays the audio after `PLAY` succeeds. That was never reachable before, because `PLAY` failed first. The owner does a live test after the merge. Until then, the statement "Talk works" in ADR-0017 holds for the protocol and the fake server only, not for the H8c. If the camera stays silent after the fix, the research note lists the next candidates (interleaved channel pair, RTCP on the backchannel, SETUP of the video track, 16 kHz AAC instead of PCMU).
- **Cloud tiles.** Cloud-only tiles still cannot talk. That needs the vendor TTS path in `docs/recon/ezviz-talk-tts.md` and is not part of this decision.

## Tests

- Vendored crate: `rtsp::parse::tests::parse_response_with_empty_header_value` and `client::parse::tests::rtp_info_empty_is_ignored`. retina's own suite passes with the patch.
- `camdeck-media` (`talk/session.rs`): a fake RTSP server answers `PLAY` with the camera's empty `RTP-Info` and talk still reaches the sending state.
