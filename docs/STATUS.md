# Status

Current state and next step for the project. Update this file at the end of each wave.

Last update: 2026-12-31.

## Audio intelligence

The preview build contains an experimental speech-alert baseline for already-open streams. It is
off by default and per camera. An opted-in live tile analyses compressed audio in memory, even
when muted, routes policy alerts as local Speech alarms, and shows status in Settings and on the
tile. No audio or text is stored. TV or radio can cause false alerts. Synthetic tests prove the
wiring only; real detection quality has not been measured. Privacy documentation and counsel
approval remain release blockers.

Audit result (2026-12-15): the Peeper account sync bug came back because the account and credential layer has no single owner and no per-item status, not because of the sync engine. The owner decided to keep the engine and rebuild that layer ([ADR-0084](adr/0084-reconcile-sync-state-per-account-and-camera.md)). EZVIZ device keys now sync, `bridge_account` records are added, mobile is out of scope for this wave, and LAN cameras across networks need Tailscale or a VPN.

## Critical features

Rules and acceptance sentences: [CRITICAL.md](CRITICAL.md).

- Sync account login: reopened 5 times (count: 5).
  - Status: slices S1 to S5a are merged ([ADR-0084](adr/0084-reconcile-sync-state-per-account-and-camera.md)). Review fixes follow: a replay that survives restarts, all-or-nothing storage of sign-ins, an Imou host allow-list, and claim and rollback of pulled device keys. Session sync is proposed in [ADR-0085](adr/0085-peeper-account-is-the-only-sign-in.md) and waits for real-account proof.
  - Acceptance ("Signing in with the Peeper account on another device opens every camera, with no exception."): the owner accepted the feature provisionally on 2026-12-21. Host, Sandbox and PC2 are not yet checked on a real device. Evidence so far: automated tests and independent review only.
  - An EZVIZ account that was signed in before the sync feature needs one new sign-in on the host. The banner stays until then.
  - The two-strike rule applies: no further patch without a root-cause analysis, an architecture review and an independent review.

## Current release

- Latest release: tag `v0.5.50`.
- The version is 0.5.61. It is not released and not tagged. `origin/main` is at `ecb9b95f` (pushed 2026-12-26). Each push needs its own owner OK.
- The next release drops the 3D map (owner, 2026-12-24). The line is in [CHANGELOG.md](../CHANGELOG.md) under Unreleased.

## Owner priorities (2026-12-14)

1. The Peeper account login (sync, multi-device) is the important feature. It is fixed first.
2. The audio-intelligence features move to later versions. The 2D map ships in every build since 0.5.59 (owner, 2026-12-22); the `preview` cargo feature now gates only the 3D machine check.

## Done in W21

- G-onboard-01: Easy or Strict is picked before the first sign-in, each with its cost (en+vi). `PRIVACY.md` has a draft section on who is responsible and the legal basis.
- J-04: "Alerts" / "Cảnh báo" for alerts; "Notifications" / "Thông báo" only for Windows notifications.
- [ADR-0078](adr/0078-2d-map-automatic-calibration.md) S0: the accuracy gates in `map_eval --gates`.
- ADR-0078 S1: the map builds by itself, one canvas, Good/Fair/Low badges, a tray, inside/outside labels, a truthful known-distance line.
- 2D map rebuild, matched to the mockup: header and area chips, canvas frame with chips, pills and legend, side cards, the inside/outside popover with an Undo toast. The Flat/3D switch and the 3D view are gone.
- Legal to-do for server-held data is parked in [legal-todo.md](legal-todo.md). It must be done before server data opens to any user other than the owner.
- `preview` gate audit: the 3D machine check no longer runs in release builds; tests prove that no map entry runs without the `preview` feature.
- ADR-0078 S1b: learned paths are saved in `learned.json` and restored after a restart, and a "Forget learned paths" action is added. Tracking off, Forget and camera removal delete the data. `PRIVACY.md` is updated.
- [ADR-0079](adr/0079-audio-intelligence-talk-detection-captions-ducking.md) S1, the Windows ducking spike: no ducking at any policy. Do not run it again without a new owner OK.

## W21 design (accepted 2026-12-13)

- [ADR-0078](adr/0078-2d-map-automatic-calibration.md): the 2D map calibrates itself. Build order is slices S0 to S8, with S1b for transit persistence. Diagram: [12-map2d-autocal](diagrams/12-map2d-autocal.html).
- [ADR-0079](adr/0079-audio-intelligence-talk-detection-captions-ducking.md): audio intelligence in three parts. B1 speech alert, B2 local captions, B3 talk with system ducking. Slices S1 to S9. Diagram: [13-audio-intel](diagrams/13-audio-intel.html).
- UI/UX audit: 236 issues, 7 of them P0. The fix plan runs in waves.
- UI output check: built screens are compared with the approved mockup frame by frame ([process](design/ui-output-check.md)); the 2D map has a screenshot harness ([map2d-output-check](design/map2d-output-check.md)).

### Owner decisions

ADR-0078:

1. PTZ scan: every PTZ camera scans by itself while the map is built (changed 2026-12-23; before: one tap per camera per scan). The owner can switch this off (ADR-0088).
2. Notification pictures: use pictures already cached on the PC, once; nothing is fetched or indexed. `PRIVACY.md` changes in the slice that ships it.
3. Prediction: tracking and appearance are on for a fresh install only; an existing install keeps its values. The prediction layer (`map.prediction`) is on by default ([ADR-0091](adr/0091-owner-answers-fov-reach-and-s2-prediction.md)).
4. Numbers: a rounded percent and a time range after 20 transits per pair; "Learning" before that.
5. Accuracy gates stand as written in the ADR.
6. Real cameras: one S2 and S4 session with the owner before release; the later S8 check remains after S7.
7. The area sketch is retired; the map has one metric canvas.

ADR-0079:

1. Speech-to-text models: permissive licences only.
2. A watched camera may keep its stream open in the background, per camera.
3. No cloud speech-to-text in v1; local only.
4. EZVIZ talk comes later, after S6.
5. Counsel approval is required before the speech opt-in ships; a legal pre-check is pending.
6. The captions model is bundled in the installer when captions ship.
7. Crash restore uses the Windows ducking policy only; the limits are shown in Settings. Peeper does not restore other apps' audio.

## Done in W22

- The 2D map ships in release builds. Looks for a map build are taken only while story tracking is on.
- EZVIZ cloud live audio: the bridge logs the audio codec and why audio is dropped; G.711 over RTP goes to the audio path.

## Done in W26

- MCP over HTTP: a port that Windows reserves is told apart from a port in use, and new ports are picked from 40000 to 49151 ([ADR-0092](adr/0092-mcp-port-range-and-reserved-ports.md)).
- Speech alert (ADR-0079 S2): wired to live tiles, in the preview build only.
- The vulnerable D-Bus packages in the lock file are updated.

## 2D Map (0.5.61, not released)

**Paused for new app code (owner, 2026-12-28).** The owner tried 0.5.61 and rejected the map: no camera turned, and it did not detect the house, the neighbours or the current facing. The agreed order is: mockup (approved), proof on one real camera, then app code. Prediction waits until the 2D map is complete.

**Real-camera proof: open.** In a short check on 2026-12-31, control, measuring and stop worked, but the camera came back 36.9 px off; the limit is 30 px. The full scan did not run. A fix to the test driver is in review and has been shown in simulation only.

| Slice | Status |
|---|---|
| S0, S1, S1b | Built |
| S2 | Built; needs a real-camera try with the owner |
| S3 | Not started |
| S4 | Built; needs a real-camera try with the owner |
| S5 | Not started |
| S6 | Stopped; hand-drawn walls are not built and will be reconsidered after S7 |
| S7, S8 | Not started |

**M2D-04:** Field of view and Reach have **Confirm** for an automatic value and **Change** for an owner value. The answer is saved through rebuilds; it cannot be reset to automatic ([ADR-0091](adr/0091-owner-answers-fov-reach-and-s2-prediction.md)).

**Prediction:** within-view paths show people only. Cross-camera chips can also stand for a vehicle or an animal. A pair says **Learning k of 20** below 20 transits, then shows a rounded percentage and whole-second window. The toolbar switch hides the layer without stopping tracking or learning. Fresh installs enable tracking and appearance; existing installs keep their values. The prediction setting defaults to on.

**Limits:** S2 has automated-test and synthetic-picture coverage, not real-camera testing. A moved PTZ camera has no prediction path until Re-scan or restart. The S2 gate uses the first 20 of the 120 held-out seeds, the minimum of ADR-0078 section 5a; its unrounded upper-window result is 88.8% with a 91.8% bootstrap bound and is not enforced ([map-eval](map-eval.md)).

- The reason behind a badge shows on mouse hover only, so keyboard and touch users do not get it.
- A 3D section in `site.json` that is empty but holds an inside/outside answer reads as a 2D map. Settle this before anything writes `cues`; it needs a new field.
- When the map is zoomed, the name of an area that is partly out of view moves to the edge of the canvas and may sit next to another area.
- An installed build turns real cameras when the Map opens, unless **Auto-turn to scan** is off.
- A camera with no saved position that Peeper can read never scans by itself. This can include EZVIZ cameras that are reached only through the cloud.
- After a scan, a live picture is compared with the panorama to confirm that the camera is back. When they cannot be compared, only the PTZ scan window says that it could not be checked; the Map screen does not say it.
- If the app closes after a scan is stopped and before the camera is back, the camera is not sent back later.

**Also built since 0.5.60:** the S1 frames were compared with the mockup ([map2d-output-check](design/map2d-output-check.md)); the **Auto-turn to scan** switch ([ADR-0088](adr/0088-map-auto-scan-setting.md)); the headless `Engine` ([ADR-0089](adr/0089-engine-seam.md)); the core stays free of the UI ([ADR-0090](adr/0090-core-stays-ui-free.md)).

**Next:** a new short check on one real camera, then one full scan, each after a new owner OK. Do not release a 2D Map version before S2 has been tried on real cameras.

## Next step

The account login is provisionally accepted. Next, in this order:

1. Off-LAN EZVIZ audio: read the 0.5.59 logs from a machine off the LAN and fix the cause.
2. Family share and sign-in by email code. Family share v1 is an encrypted file with a passphrase, on the LAN, for desktop: [ADR-0086](adr/0086-family-share-v1-encrypted-file-and-passphrase.md) has the owner's answers of 2026-12-24. Its code starts after the 2D map work, which the owner put first. Sign-in by email code gets ADR-0087, not yet written.
3. EZVIZ talk off the LAN: the owner chose a live probe. It waits for a time when the owner is at the PC.
4. ADR-0078 S2 and S4: the real-camera proof above comes first. S6, walls: automatic walls are stopped, because a small error in the camera angle gives false walls. Walls drawn by hand are not built; the owner looks at them again after S7. The two trial branches (`lethucthanhtu/s6l1-reader`, `lethucthanhtu/s6r2-walls`) are kept, and no new wall work starts.
5. Login follow-ups: a full two-device test, and the small review items that are still open.
6. A release with the owner's OK, after S2 was tried on real cameras (owner, 2026-12-27).

## Open gates

- Release: no tag or release without the owner's OK. 0.5.51 to 0.5.61 are not released. No version with the 2D map is released before S2 was tried on real cameras ([ADR-0091](adr/0091-owner-answers-fov-reach-and-s2-prediction.md)).
- Account login: provisionally accepted. A real-device check on host, Sandbox and PC2 is still open.
- Server-held data: the [legal to-do](legal-todo.md) is done before any user other than the owner gets sync.
- Deferred (2D map, audio intelligence), when they come back:
  - counsel approval of the consent and recording wording before the speech opt-in ships (ADR-0079);
  - `PRIVACY.md` changes before the slices that need them: notification pictures (ADR-0078 S5), the other stored data (ADR-0078, section 9), audio analysis (ADR-0079);
  - the ADR-0025 addendum on the speech runtime, after the S6 link audit (ADR-0079).
  - the speech model is picked in the S6 bake-off; the options are in [speech-model-options](design/speech-model-options.md).
