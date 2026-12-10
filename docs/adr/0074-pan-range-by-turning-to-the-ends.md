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
   end found, a failure, a timeout, Cancel) stops the camera and sends it back: to the home preset
   when there is one, else to the pan it started at, or, without a position, by turning back for
   as long as it took. Without a home preset the way back is best effort. Any other PTZ command for
   that camera takes over at once. Quitting Peeper stops the camera and recalls the home preset;
   without one it only stops the camera.
6. **Kept in the site file.** The result is a `PanRange` per camera on the map: the two ends in
   the generic space (when known), the degrees between them, the degrees left of centre, a
   full-turn flag and where it came from. Facing uses it in place of 180 degrees per unit. Older
   site files load unchanged. There is no device-stated range: ONVIF gives none.

## Consequences

- A measured camera's arrow on the map turns by the right amount.
- A camera without a position and without pictures cannot be measured; Peeper says so.
- The recording of the measured camera shows the sweep; the question warns about this.
- The button is in the map's side panel, not in the PTZ controls of the tile.
