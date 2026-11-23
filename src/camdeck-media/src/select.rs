//! Owner: T11. Main/sub stream choice per tile (arch section 4.4).

use std::time::{Duration, Instant};

use camdeck_core::caps::StreamId;

use crate::path::DecodePath;

/// How long a new choice must hold before the tile switches streams.
pub const STABLE_FOR: Duration = Duration::from_millis(500);
/// Tile height limit for the sub stream when the sub height is unknown.
pub const SUB_MAX_TILE_H_UNKNOWN: u32 = 720;

/// The grid layout a tile is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutKind {
    One,
    Four,
    Nine,
    Sixteen,
    Fullscreen,
}

/// Picks the stream for one tile (arch section 4.4). Rules, first match wins:
/// no sub stream → main; one-up or fullscreen → main; 9- or 16-up → sub; CPU path → sub;
/// otherwise sub while the tile is at most 1.5× the sub height (720 px when unknown).
pub fn choose_stream(
    layout: LayoutKind,
    tile_h_px: u32,
    sub_h: Option<u32>,
    path: DecodePath,
    has_sub: bool,
) -> StreamId {
    if !has_sub {
        return StreamId::Main;
    }
    match layout {
        LayoutKind::One | LayoutKind::Fullscreen => return StreamId::Main,
        LayoutKind::Nine | LayoutKind::Sixteen => return StreamId::Sub,
        LayoutKind::Four => {}
    }
    if path == DecodePath::Cpu {
        return StreamId::Sub;
    }
    let fits = match sub_h {
        Some(h) => u64::from(tile_h_px) * 2 <= u64::from(h) * 3,
        None => tile_h_px <= SUB_MAX_TILE_H_UNKNOWN,
    };
    if fits { StreamId::Sub } else { StreamId::Main }
}

/// Debounces [`choose_stream`] results: emits a choice once it has been wanted for
/// [`STABLE_FOR`] and differs from the last emitted one. The first stable choice is emitted.
#[derive(Debug, Default)]
pub struct StreamChooser {
    emitted: Option<StreamId>,
    pending: Option<(StreamId, Instant)>,
}

impl StreamChooser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds the current wanted stream; returns it when the tile should switch now.
    pub fn observe(&mut self, want: StreamId, now: Instant) -> Option<StreamId> {
        if self.emitted.as_ref() == Some(&want) {
            self.pending = None;
            return None;
        }
        match &self.pending {
            Some((p, since)) if *p == want => {
                if now.saturating_duration_since(*since) >= STABLE_FOR {
                    self.pending = None;
                    self.emitted = Some(want.clone());
                    return Some(want);
                }
            }
            _ => self.pending = Some((want, now)),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_sub_rule() {
        use DecodePath::{Cpu, Hw};
        use LayoutKind::*;
        assert_eq!(choose_stream(Four, 540, Some(360), Hw, true), StreamId::Sub); // 540 ≤ 1.5×360
        assert_eq!(
            choose_stream(Four, 541, Some(360), Hw, true),
            StreamId::Main
        );
        assert_eq!(choose_stream(Four, 720, None, Hw, true), StreamId::Sub);
        assert_eq!(choose_stream(One, 300, Some(360), Hw, true), StreamId::Main);
        assert_eq!(
            choose_stream(Nine, 2000, Some(360), Hw, true),
            StreamId::Sub
        );
        assert_eq!(
            choose_stream(Four, 1400, Some(360), Cpu, true),
            StreamId::Sub
        );
        assert_eq!(
            choose_stream(Fullscreen, 1400, Some(360), Cpu, true),
            StreamId::Main
        );
        assert_eq!(choose_stream(Sixteen, 200, None, Hw, false), StreamId::Main);
        assert_eq!(choose_stream(Four, 721, None, Hw, true), StreamId::Main);
        assert_eq!(
            choose_stream(Four, u32::MAX, Some(u32::MAX), Hw, true),
            StreamId::Sub
        );
    }

    #[test]
    fn chooser_needs_500ms_stability() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut c = StreamChooser::new();
        assert_eq!(c.observe(StreamId::Main, ms(0)), None);
        assert_eq!(c.observe(StreamId::Sub, ms(0)), None);
        assert_eq!(c.observe(StreamId::Main, ms(300)), None); // flip restarts the timer
        assert_eq!(c.observe(StreamId::Main, ms(500)), None);
        assert_eq!(c.observe(StreamId::Main, ms(799)), None);
        assert_eq!(c.observe(StreamId::Main, ms(800)), Some(StreamId::Main));
        assert_eq!(c.observe(StreamId::Main, ms(900)), None); // emitted once
        assert_eq!(c.observe(StreamId::Main, ms(5000)), None);

        assert_eq!(c.observe(StreamId::Sub, ms(6000)), None);
        assert_eq!(c.observe(StreamId::Main, ms(6200)), None); // back to current: cancel
        assert_eq!(c.observe(StreamId::Sub, ms(6400)), None);
        assert_eq!(c.observe(StreamId::Sub, ms(6899)), None);
        assert_eq!(c.observe(StreamId::Sub, ms(6900)), Some(StreamId::Sub));
    }
}
