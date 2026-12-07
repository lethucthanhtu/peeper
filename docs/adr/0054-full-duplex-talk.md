# ADR-0054: Full-duplex push-to-talk by default

- Status: accepted (amends ADR-0017)
- Date: 2026-12-07

## Context

ADR-0017 made talk half duplex: while a tile talks, `ui::audio::sync` mutes that tile's listen audio, so the camera does not hear itself. The owner reported this as a bug: pressing talk silences the camera, so they cannot hear the person they are talking to. A conversation through the camera needs both directions at once.

Peeper has no acoustic echo cancellation (AEC). With full duplex and laptop speakers, the microphone can pick up the camera's audio and send it back, so the camera (and the user) may hear an echo.

## Decision

- **Full duplex is the default.** Once a tile's talk is connected (Talking, not while it is still connecting), that tile plays its live audio unmuted, at the tile's own volume, even if the user had not unmuted it.
- **One output at a time.** If another tile was unmuted, it is muted for the length of the talk, so the user hears only the camera they talk to.
- **Derived, not stored.** The effective audio of each tile is computed every frame by `AppState::live_audio_plays` from the talk state, the setting and the user's own audio choice (`AudioState.on`). Talk never writes the user's choice. The ordinary ways a talk ends (release, stop, camera ended the talk, failure, talking on another tile, closing or removing the tile, hiding to the tray) reach the talk state through an update, so the next frame brings back the previous mute state and volume. If the talk worker panics or never reports an end, the tile can stay in its talk audio until the user stops the talk or removes the tile.
- **Speaker clicks during a talk.** While a full-duplex talk is connected, the speaker button of any other tile does nothing, so a click cannot change a choice the user cannot see. The talking tile's button mutes it for this talk only (see below). In half duplex, the talking tile's button does nothing and the other tiles keep working as usual.
- **Mute during a talk lasts only for that talk.** Pressing the speaker button on the talking tile mutes it (`AudioState.talk_muted`) without changing the user's choice. The next talk starts unmuted again.
- **Setting.** `[media] mute_live_while_talking` (Settings > Advanced, "Mute live audio while talking (reduces echo)"), default off. When on, ADR-0017's half-duplex behaviour applies unchanged: the talking tile is muted and the other tiles keep the user's choice.

## Consequences

- Users hear the camera while they talk, which is what they expect from a two-way talk button.
- Echo risk: without AEC, speakers near the microphone can feed the camera's audio back to it. Headphones avoid it; the setting brings back half duplex for users who hear echo.
- "Fixed in code" only: the full-duplex sound and the echo level must be checked live on a real camera by the owner.

## Follow-ups (not researched)

- Windows communications-mode capture (the system AEC that voice apps get), so full duplex works on laptop speakers.
- A hint near the mic button suggesting headphones when echo is likely.
