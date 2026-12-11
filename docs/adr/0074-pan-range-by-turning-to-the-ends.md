# ADR-0074: Pan range by turning the camera until it stops

- Status: Accepted 2026-12-10 (owner-approved)
- Date: 2026-12-10
- Builds on: ADR-0046 (panorama sweep and picture shift), ADR-0068 (facing marks on the map)

## Context

The facing marks on the map turn a pan the camera reports into degrees. ONVIF reports pan in a
generic space from -1 to 1 and gives no limits in degrees, so the map assumed 180 degrees per unit.
For most cameras that is a guess, and the arrow can point the wrong way. The only way to learn the
real range is to turn the camera and watch where it stops.

## Decision

1. **Only the owner starts it.** A **Measure turning range** button sits by each PTZ camera in the
   map's side panel. It asks first, and the question says the camera will turn to both ends and
   come back, and that its recording may show the sweep. One camera at a time.
2. **Refused while the camera is busy.** It does not start during a panorama scan, an event
   recording or a move to a preset, or while another camera is measured. A camera that is not on
   the map has nowhere to keep a range, so it is refused too.
3. **Turn until it stops.** Peeper pans left at a moderate speed until the camera stops, then
   right until it stops. With a reported position, an end is three reads in a row that do not
   change; a pan that jumps across the -1/1 seam means the camera turns all the way round. Without
   a position (cloud cameras), an end is three pictures in a row that do not move.
4. **Degrees from the pictures.** When frames come in, the degrees between the ends are the sum of
   the picture shifts (the ADR-0046 estimator) times the field of view. Without frames, or when
   frames cannot be matched, the ends are kept and the degrees stay unknown.
5. **Always stop and bring it back.** Each direction gives up after 60 seconds. Every ending (an
   end found, a failure, a timeout, Cancel, the camera leaving the app) stops the camera and sends
   it back: to the home preset when there is one, else to the pan it started at, or, without a
   position, by turning back for as long as it took. Without a home preset the way back is best
   effort. Once the way back has begun, another Cancel cannot cut it short. A Cancel before the
   first move (while the camera still connects) sends no command at all.
   - **Someone else moves the camera.** Any other PTZ command for that camera, or a panorama scan
     of it, takes over: Peeper stops the camera, waits for the stop, and only then sends the new
     command. The stop has one second; with a stop that runs over (below) the wait can reach
     about two and a half seconds, three and a half when quitting. It does not bring the camera back first, because the way back
     would fight the new owner's move. The panel then says the camera was stopped because
     someone took control, and that it was not sent back.
   - **Quitting Peeper** stops the camera and recalls the home preset, within two seconds. Without
     a home preset it only stops the camera, where it is. The way back to the start pan can take
     up to a minute, and quitting must not hang that long.
   - **A stop that runs over.** When the stop of a takeover (one second) or of quitting (two
     seconds) has not finished in time, for example because the camera is slow to answer, Peeper
     drops it and sends a bare stop on a fresh connection instead, for at most one more second,
     and logs both. No part of the dropped stop that has not gone out yet is sent after that
     (a request already on the wire: see the limit below). Only after this does the new command go out, or the app close. The
     app waits `GUARD_MARGIN` (half a second) longer than these limits, because their clock
     starts only when the stop really begins, which can be a little after the app starts waiting.
     If even that runs out (the runtime is stalled), the app drops the stop work before the new
     command goes out, so no stop starts after it.

     **Limit, accepted.** Dropping the work cannot call back a stop request already written to the
     network. Commands to a camera go out on separate requests with no shared queue (true of all
     PTZ in Peeper, not only here), so the camera may, rarely, act on such a stop after the new
     owner's command and halt it. This needs the runtime stalled for over two seconds while a
     stop is mid-send. No client-side token or queue can close it: the request is already past
     every point the app controls. It is accepted because the outcome is fail-safe: the camera
     stops, nothing turns it the wrong way, and the owner's next press moves it again.
6. **Kept in the site file.** The result is a `PanRange` per camera on the map: the two ends in
   the generic space (when known), the degrees between them, the degrees left of centre, a
   full-turn flag and where it came from. Facing uses it in place of 180 degrees per unit. Older
   site files load unchanged. There is no device-stated range: ONVIF gives none.

7. **The picture is kept awake.** The Map hides every tile, and a hidden tile closes its stream
   after ten seconds. Without a stream a camera with no position (the EZVIZ cloud twin of a LAN
   camera) has no picture either, and the measurement would stop before the first move. So while
   it runs, the measurement holds the measured camera's tile awake (`TileHandle::hold_live`, a
   count that works beside the UI's own visible flag, released when the run ends). It then waits up
   to 20 seconds for the first picture, because a stream that was asleep needs a moment to open.
   Pictures still come only from the local decoded frame (ADR-0056), never from a snapshot API.
   The hold follows the camera's tile, not one handle: stopping a tile closes its handle and
   starting it again makes a new one (a decoder change, Retry, a bridge restart). Keeping the
   first handle would leave the run with a dead one and the new tile unheld, so the Map would
   pause it, and a camera without a position would read the missing pictures as movement until the
   direction timeout. The tile code therefore tells the run each time the camera's handle changes
   (`composition/tile_follow.rs`), and the run moves its hold to the new tile at the next picture.
   Cancelling the run on a restart was rejected: it would end a good measurement with a bare
   "cancelled" for something the user did not do. While the camera has no tile there is no picture,
   as for a camera that never had one.
8. **It leaves a trace.** The start, each phase, the end and every refusal or failure are written
   to the log under the `pan-measure` target (info, and warn for a refusal or a failure). Device
   ids are not logged because a device id can carry a camera serial; a line has the run number and
   the kind of provider instead, and a failure is logged by its kind, never by its text (a camera's
   error text can carry an address). In the panel a refusal or failure shows in the danger colour, and it
   shows even when no turning camera is left on the map.

## Consequences

- A measured camera's arrow on the map turns by the right amount.
- A camera without a position and without pictures cannot be measured; Peeper says so, and says
  that the camera did not move (it is not "sent back", because it never left).
- The camera's stream stays open for the length of the run even though the Map hides the tile; it
  is released when the run ends, and the tile then sleeps again by the usual rules.
- The recording of the measured camera shows the sweep; the question warns about this.
- A recording that starts during the measurement (an event on that camera) does not stop it: only
  a recording already running refuses a start. This is an accepted exception, so the measurement
  is not cut off half-way by every event; the recording shows the rest of the sweep.
- The button is in the map's side panel, not in the PTZ controls of the tile.
