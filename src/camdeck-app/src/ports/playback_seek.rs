//! Which recorded range to play for an instant or an event.

/// Snap clicks within 5 minutes of a segment to that segment.
pub(crate) const SNAP_SECS: i64 = 300;

/// Picks the playback range `(from_unix, to_unix)` for the instant `t` (unix seconds): the
/// exact second through the end of the segment that contains it, or the nearest segment
/// within [`SNAP_SECS`].
pub fn target_at_time(segments: &[(i64, i64)], t: i64) -> Option<(i64, i64)> {
    for &(s, e) in segments {
        if s <= t && t < e {
            return Some((t, e));
        }
    }
    let mut best: Option<(i64, (i64, i64))> = None;
    for &(s, e) in segments {
        if s >= e {
            continue;
        }
        let dist = if t < s { s - t } else { t - e };
        if dist <= SNAP_SECS && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, (s, e)));
        }
    }
    best.map(|(_, seg)| seg)
}

/// How far before an event its recording starts playing, so the moment itself is not missed.
pub const EVENT_PRE_ROLL_SECS: i64 = 5;

/// Recordings this close together (or overlapping) count as one continuous recording, so an
/// event near the start of one can take its lead-in from the one before.
pub const ADJACENT_GAP_SECS: i64 = 2;

/// The playback range for an event at `t`: a few seconds before it, but never before the
/// continuous recording that holds it starts. Segments that touch, overlap or are at most
/// [`ADJACENT_GAP_SECS`] apart form one recording, so the lead-in may reach back into the
/// previous segment; across a larger gap it stops at the start of the event's own recording.
/// An event in a gap snaps to the nearest recording's start.
pub fn event_target(segments: &[(i64, i64)], t: i64) -> Option<(i64, i64)> {
    let (from, to) = target_at_time(segments, t)?;
    let mut sorted: Vec<(i64, i64)> = segments.iter().copied().filter(|(s, e)| s < e).collect();
    sorted.sort_unstable();
    // Start of the continuous run that holds `from`.
    let mut run_start = None;
    let mut run_end = i64::MIN;
    for (s, e) in sorted {
        if run_start.is_none() || s > run_end + ADJACENT_GAP_SECS {
            if run_start.is_some() && run_end > from {
                break;
            }
            run_start = Some(s);
        }
        run_end = run_end.max(e);
    }
    let start = run_start.map_or(from, |s| s.min(from));
    Some(((from - EVENT_PRE_ROLL_SECS).max(start), to))
}
