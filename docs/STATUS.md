# Status

Current state and next step for the project. Update this file at the end of each wave.

Last update: 2026-12-21.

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
- `main` is at version 0.5.57. It is built and installed locally. It is not released, not tagged and not pushed.

## Owner priorities (2026-12-14)

1. The Peeper account login (sync, multi-device) is the important feature. It is fixed first.
2. The 2D map and the audio-intelligence features move to later versions. For now they live only in developer builds. A `preview` cargo feature that keeps them out of release builds is planned.

## Done in W21

- G-onboard-01: Easy or Strict is picked before the first sign-in, each with its cost (en+vi). `PRIVACY.md` has a draft section on who is responsible and the legal basis.
- J-04: "Alerts" / "Cảnh báo" for alerts; "Notifications" / "Thông báo" only for Windows notifications.
- [ADR-0078](adr/0078-2d-map-automatic-calibration.md) S0: the accuracy gates in `map_eval --gates`.
- ADR-0078 S1: the map builds by itself, one canvas, Good/Fair/Low badges, a tray, inside/outside labels, a truthful known-distance line.
- 2D map rebuild, matched to the mockup: header and area chips, canvas frame with chips, pills and legend, side cards, the inside/outside popover with an Undo toast. The Flat/3D switch and the 3D view are gone.
- Legal to-do for server-held data is parked in [legal-todo.md](legal-todo.md). It must be done before server data opens to any user other than the owner.
- [ADR-0079](adr/0079-audio-intelligence-talk-detection-captions-ducking.md) S1, the Windows ducking spike: no ducking at any policy. Do not run it again without a new owner OK.

## W21 design (accepted 2026-12-13)

- [ADR-0078](adr/0078-2d-map-automatic-calibration.md): the 2D map calibrates itself. Build order is slices S0 to S8, with S1b for transit persistence. Diagram: [12-map2d-autocal](diagrams/12-map2d-autocal.html).
- [ADR-0079](adr/0079-audio-intelligence-talk-detection-captions-ducking.md): audio intelligence in three parts. B1 speech alert, B2 local captions, B3 talk with system ducking. Slices S1 to S9. Diagram: [13-audio-intel](diagrams/13-audio-intel.html).
- UI/UX audit: 236 issues, 7 of them P0. The fix plan runs in waves.
- UI output check: built screens are compared with the approved mockup frame by frame ([process](design/ui-output-check.md)); the 2D map has a screenshot harness ([map2d-output-check](design/map2d-output-check.md)).

### Owner decisions

ADR-0078:

1. PTZ scan: one tap per camera per scan; no standing opt-in.
2. Notification pictures: use pictures already cached on the PC, once; nothing is fetched or indexed. `PRIVACY.md` changes in the slice that ships it.
3. Prediction is on by default (tracking and appearance).
4. Numbers: a rounded percent and a time range after 20 transits per pair; "Learning" before that.
5. Accuracy gates stand as written in the ADR.
6. Real-site check: one field test at the end of S7, with the owner present and asked first.
7. The area sketch is retired; the map has one metric canvas.

ADR-0079:

1. Speech-to-text models: permissive licences only.
2. A watched camera may keep its stream open in the background, per camera.
3. No cloud speech-to-text in v1; local only.
4. EZVIZ talk comes later, after S6.
5. Counsel approval is required before the speech opt-in ships; a legal pre-check is pending.
6. The captions model is bundled in the installer when captions ship.
7. Crash restore uses the Windows ducking policy only; the limits are shown in Settings. Peeper does not restore other apps' audio.

## Next step

The account login is provisionally accepted. The clean-install fix and the sync messages are done. Next, in this order:

1. Check that the `preview` cargo feature keeps every 2D map and audio-intelligence entry out of release builds.
2. The 2D map and audio intelligence continue in developer builds only (ADR-0078, ADR-0079).
3. Design the next sign-in methods (user name and password, a code by email, family share) before any build.
4. Login follow-ups: a full two-device test, and the small review items that are still open.
5. Release gate for 0.5.57, then a push and a release with the owner's OK.

## Open gates

- Release: no tag or release without the owner's OK. 0.5.51 to 0.5.57 are not released.
- Account login: provisionally accepted. A real-device check on host, Sandbox and PC2 is still open.
- Server-held data: the [legal to-do](legal-todo.md) is done before any user other than the owner gets sync.
- Deferred (2D map, audio intelligence), when they come back:
  - counsel approval of the consent and recording wording before the speech opt-in ships (ADR-0079);
  - `PRIVACY.md` changes before the slices that need them: notification pictures (ADR-0078 S5), transit persistence (S1b) and the other stored data (ADR-0078, section 9), audio analysis (ADR-0079);
  - the ADR-0025 addendum on the speech runtime, after the S6 link audit (ADR-0079).
  - the speech model is picked in the S6 bake-off; the options are in [speech-model-options](design/speech-model-options.md).
