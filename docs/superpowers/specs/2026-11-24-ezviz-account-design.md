# EZVIZ account, cloud PTZ and remote video — design

- Date: 2026-11-24
- Status: approved by the owner ("Duyệt đề xuất", 2026-11-24)
- Supersedes for this scope: design spec 2026-11-22 §3 non-goal "cloud or P2P access, any vendor bridge"

## 1. Intent

The owner wants CamDeck to do what the EZVIZ PC app does once an EZVIZ account is signed in:
control PTZ and watch playback, also from a laptop outside the home network, for cameras on
several networks that have nothing but cameras (no VPN node). Priority set by the owner:
**account login → PTZ → playback / remote live**. Later: Imou and other brands, alarms,
settings, all EZVIZ mobile-app features ("Beeper for cameras").

## 2. Owner decisions that bind this design

- Private, unofficial vendor cloud APIs are allowed; the app stays private (2026-11-23, option B).
- Camera encryption stays ON; the user types the verification code like in the EZVIZ app.
- A separate CamDeck process may LOAD the DLLs already installed in `E:\Applications\Ezviz Studio`
  (2026-11-24). Never modify, copy or redistribute them, never run EzvizStudio.exe, its updater or
  installer, and never let those DLLs write into that folder.
- Password-less LAN cameras allowed; G1 RAM budget 125 MB for the main process.

## 3. Goals

**Step 1 (build now): EZVIZ account bridge `camdeck-bridge-ezviz`.**
1. Sign in with an EZVIZ account (email/phone + password + region), including the MFA/SMS code
   step, through the existing `login.*` `user_input` flow (bridge-protocol §6.1). Multiple accounts.
2. Keep the session alive: token refresh via `account.credentialsUpdated`; `BAD_CREDENTIALS`
   when the password changed; re-login prompt instead of silent failure.
3. List the account's cameras (`devices.list`, `devices.changed`) with name, serial, online
   state, model and PTZ capability.
4. Cloud PTZ: `ptz.move` / `ptz.stop` mapped to the cloud PTZ command (direction + speed),
   presets list/goto when the cloud API offers them. Works from any network. The bridge's
   own `timeoutMs` stop is mandatory (§8).
5. Live view while on the same network as the camera: a cloud device whose serial matches a
   LAN camera uses the existing LAN RTSP path (one tile, not two). Remote live is step 2.
6. UI: add/remove EZVIZ account in the Bridges screen, MFA prompt, cloud cameras appear in the
   grid with the existing PTZ overlay. All UI text Vietnamese.

**Step 2 (spike first, time-boxed 2 agent-days): remote live + playback through NetStream.**
Find out whether a separate 32-bit helper process can drive Studio's installed
`hplugin\netstream\NetStream.dll` (→ libCASClient: LAN direct / UPnP / P2P / VTDU relay) to
open live and SD-card playback for an H8c, and where decryption with the verification code
happens (NetStream or PlayCtrl). Output: `docs/spikes/s2-netstream.md` with go/no-go, the
function signatures found, and the cost to productise. If go, a later design adds a
`pipe`-kind stream (bridge-protocol §7.3, then promoted from reserved) and `playback.list/open`.
If no-go, fall back to the EZOpenSDK 120-day trial.

## 4. Non-goals (this round)

Imou and other brands; alarms/notifications; device settings; two-way audio; cloud-storage
playback; local ONVIF playback (decided after the spike, because NetStream may cover LAN
playback too); mobile clients.

## 5. Anti-goals

- Any secret (password, token, session id, verification code, MFA code) in logs, config,
  crash output, test fixtures or git. Tests use fake credentials and a fake EZVIZ API server.
- An agent moving a real camera or logging into the owner's real account. Real-account and
  real-PTZ checks are done by the owner in the app.
- Breaking LAN-only use when EZVIZ cloud is down or no account is added.
- Main-process RAM over the G1 budget because of the bridge (the bridge runs in its own process).

## 6. Approaches considered (step 2)

| Approach | Trade-off | Decision |
|---|---|---|
| 1. Drive Studio's installed NetStream/PlayCtrl from a helper | fastest to parity incl. encrypted streams; undocumented 32-bit ABI; breaks if Studio updates; Studio must stay installed | **chosen**, spike first |
| 2. EZOpenSDK (official) | documented; developer account; free 120 days, price after unknown | fallback |
| 3. Re-implement the EZVIZ P2P/CAS protocol | no vendor dependency; weeks of work, highest risk | allowed (owner, 2026-11-24: reverse engineering is not banned) |

Step 1 has one sensible approach: the private REST API as documented by the open-source
pyezvizapi (Apache-2.0) — login, device list, PTZ. The official Open Platform was rejected
(paid after trial, no encrypted video).

## 7. Shape of the solution (step 1)

- New workspace crate `src/camdeck-bridge-ezviz` (binary), depending on `camdeck-bridge` with
  `default-features = false` (wire types only), shipped as a bridge folder with a manifest that
  the app's existing `discover` finds. Out-of-process, supervised like any bridge (ADR-0010).
- HTTPS is required by the EZVIZ cloud. ADR-0011 says "no TLS stack"; this design allows a
  rustls-based TLS stack **in the bridge crate only** (new ADR-0012). The main exe stays TLS-free;
  `check-deps` must enforce that.
- Module split inside the bridge: `api` (HTTP client, endpoints, error mapping, region hosts),
  `session` (login, MFA, refresh, state machine), `devices`, `ptz` (incl. safety timeout),
  `rpc` (camdeck-bridge/1 dispatch). Each module documented.
- Tests: unit tests per module; integration tests against a wiremock fake of the EZVIZ API
  built from redacted real response shapes; the bridge must pass `camdeck-bridge-conformance`.

## 8. Constraints

- Windows 11, Rust workspace toolchain; everything built or written on E:, never C:.
- Bridge protocol camdeck-bridge/1 as specified; extend only MINOR-compatibly, update
  `docs/bridge-protocol.md` and the generated schema together.
- PTZ safety: the bridge sends a stop when `timeoutMs` passes without a new `ptz.move`, and on
  shutdown/EOF.
- No vendor DLL is copied into the repo or the install folder.
- Full `scripts/check.ps1` green; docs updated (architecture, bridge-protocol, README, notices).

## 9. Left to the builder

Exact endpoints and request signing (from pyezvizapi and live behaviour), region host
selection, PTZ speed mapping from `[-1,1]`, how the LAN match by serial is surfaced in the
UI, bridge folder layout under the install dir, and the spike's tooling (32-bit Rust target
or C, static analysis tools installed on E:).
