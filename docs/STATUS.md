# Status

Current state and next step for the project. Update this file at the end of each wave.

## Current release

0.5.50.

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

1. ADR-0078 S0 (the evaluation harness) and S1.
2. The first ADR-0079 slice, S1 (the Windows ducking spike).
3. Audit P0 fixes, starting with these two:
   - G-onboard-01: done in priv-1: Easy or Strict is picked before the first sign-in, each with its cost (en+vi); PRIVACY.md draft awaits the owner.
   - J-04: use "Cảnh báo" for "alert" and "Thông báo" only for OS notifications.

## Open gates

- Counsel approval of the consent and recording wording before the speech opt-in ships (ADR-0079).
- Legal pre-check done (ADR-0079, Privacy section). Counsel review is still required before the speech opt-in ships. The speech-to-text model is chosen in the S6 bake-off from permissive candidates only.
- `PRIVACY.md` changes before the slices that need them:
  - notification pictures (ADR-0078 S5);
  - transit persistence (S1b) and the other stored data (ADR-0078, section 9);
  - audio analysis (ADR-0079): crash dumps and page files, saved-path metadata, audio-free counters.
- Follow-up amendments to other ADRs, listed in the last section of each new ADR:
  - the ADR-0025 addendum on the speech runtime, after the S6 link audit (ADR-0079).
  - Done 2026-12-13: the ADR-0078 amendments to ADR-0064, ADR-0060, ADR-0056 and ADR-0046, and the "Superseded by ADR-0078" notes on ADR-0070 decision 2, ADR-0075, ADR-0068 decision 4 and ADR-0069.
