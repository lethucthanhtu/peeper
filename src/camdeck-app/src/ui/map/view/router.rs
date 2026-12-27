//! Which state the Map screen is in, chosen only from data the app has today: the PTZ sweep, the
//! build phase, the saved site and its scale confidence (the badge grade).

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::build::BuildState;

use crate::state::AppState;

/// The states of the 2D Map screen (mockup frames: empty, scanning, placed, e-low, correct,
/// correct-done, e-scan).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapState {
    /// No map and no build: the empty canvas.
    Empty,
    /// A sweep or a build is running.
    Scanning,
    /// A built map whose scale is good enough.
    Placed,
    /// A built map whose scale is still rough.
    LowConfidence,
    /// The owner is moving a camera by hand.
    Correcting,
    /// The owner just set a camera by hand.
    Corrected,
    /// The last build failed.
    Failed,
    /// The saved map file could not be read, so nothing is built over it.
    Unreadable,
}

impl MapState {
    /// Whether a built map is on screen, so the area chips and Re-scan belong there.
    pub(crate) fn has_map(self) -> bool {
        matches!(
            self,
            Self::Placed | Self::LowConfidence | Self::Correcting | Self::Corrected
        )
    }
}

/// The facts the state is chosen from, read once a frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Facts {
    pub read_only: bool,
    pub sweeping: bool,
    pub building: bool,
    pub failed: bool,
    pub has_site: bool,
    pub low: bool,
    pub editing: bool,
    pub corrected: bool,
}

impl Facts {
    /// Reads the facts from the app state. `editing` and `corrected` come from the screen.
    pub(crate) fn read(state: &AppState) -> Self {
        let sm = &state.sitemap;
        let build = sm.build.state();
        Self {
            read_only: sm.read_only,
            sweeping: sm.sweep.is_active(),
            building: matches!(
                build,
                BuildState::Capturing | BuildState::Analysing { .. } | BuildState::Draft
            ),
            failed: matches!(build, BuildState::Failed(_)),
            has_site: sm.site.is_some(),
            low: sm
                .site
                .as_ref()
                .is_some_and(|s| s.scale.label() == ConfidenceLabel::Low),
            editing: false,
            corrected: false,
        }
    }

    /// Adds what the screen knows: the popover is open, or its Undo toast is up.
    pub(crate) fn with_correct(self, correct: &super::popover::Correct) -> Self {
        Self {
            editing: correct.is_editing(),
            corrected: correct.is_corrected(),
            ..self
        }
    }
}

/// Picks the state, in the same order the site map view always checked it: a running scan first,
/// then an unreadable file, a failure, no map, and the built map.
pub(crate) fn choose(f: Facts) -> MapState {
    if f.sweeping || f.building {
        MapState::Scanning
    } else if f.read_only && !f.has_site {
        MapState::Unreadable
    } else if f.failed {
        MapState::Failed
    } else if !f.has_site {
        MapState::Empty
    } else if f.editing {
        MapState::Correcting
    } else if f.corrected {
        MapState::Corrected
    } else if f.low {
        MapState::LowConfidence
    } else {
        MapState::Placed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Facts {
        Facts {
            has_site: true,
            ..Facts::default()
        }
    }

    #[test]
    fn nothing_built_is_empty() {
        assert_eq!(choose(Facts::default()), MapState::Empty);
    }

    #[test]
    fn a_sweep_or_a_build_is_scanning_even_over_a_map() {
        let sweep = Facts {
            sweeping: true,
            ..site()
        };
        let build = Facts {
            building: true,
            failed: true,
            ..Facts::default()
        };
        assert_eq!(choose(sweep), MapState::Scanning);
        assert_eq!(choose(build), MapState::Scanning);
    }

    #[test]
    fn an_unreadable_file_with_no_map_wins_over_a_failure() {
        let f = Facts {
            read_only: true,
            failed: true,
            ..Facts::default()
        };
        assert_eq!(choose(f), MapState::Unreadable);
        let kept = Facts {
            read_only: true,
            ..site()
        };
        assert_eq!(choose(kept), MapState::Placed);
    }

    #[test]
    fn a_failure_is_failed_with_or_without_a_map() {
        let bare = Facts {
            failed: true,
            ..Facts::default()
        };
        let over = Facts {
            failed: true,
            low: true,
            ..site()
        };
        assert_eq!(choose(bare), MapState::Failed);
        assert_eq!(choose(over), MapState::Failed);
    }

    #[test]
    fn a_built_map_is_placed_or_low_by_its_scale() {
        assert_eq!(choose(site()), MapState::Placed);
        let low = Facts {
            low: true,
            ..site()
        };
        assert_eq!(choose(low), MapState::LowConfidence);
    }

    #[test]
    fn editing_and_corrected_come_before_the_scale() {
        let editing = Facts {
            editing: true,
            corrected: true,
            low: true,
            ..site()
        };
        let corrected = Facts {
            corrected: true,
            low: true,
            ..site()
        };
        assert_eq!(choose(editing), MapState::Correcting);
        assert_eq!(choose(corrected), MapState::Corrected);
    }

    #[test]
    fn the_popover_is_correcting_and_its_toast_is_corrected() {
        use super::super::popover::Correct;
        use camdeck_sitemap::CameraKey;
        use camdeck_sitemap::model::Mount;
        let camera = CameraKey("kitchen".into());
        let mut correct = Correct::default();
        assert_eq!(choose(site().with_correct(&correct)), MapState::Placed);
        correct.arm(camera.clone(), Mount::Indoor, Mount::Unknown);
        assert_eq!(choose(site().with_correct(&correct)), MapState::Corrected);
        correct.open(camera, Mount::Outdoor, None);
        assert_eq!(choose(site().with_correct(&correct)), MapState::Correcting);
    }

    /// The screen relies on this: over a built map it always has a site to predict on and draw.
    #[test]
    fn a_map_on_screen_always_has_a_site() {
        for bits in 0..256_u32 {
            let bit = |n: u32| bits & (1 << n) != 0;
            let facts = Facts {
                read_only: bit(0),
                sweeping: bit(1),
                building: bit(2),
                failed: bit(3),
                has_site: bit(4),
                low: bit(5),
                editing: bit(6),
                corrected: bit(7),
            };
            assert!(!choose(facts).has_map() || facts.has_site, "{facts:?}");
        }
    }

    #[test]
    fn only_a_built_map_has_chips() {
        for s in [
            MapState::Placed,
            MapState::LowConfidence,
            MapState::Correcting,
            MapState::Corrected,
        ] {
            assert!(s.has_map(), "{s:?}");
        }
        for s in [
            MapState::Empty,
            MapState::Scanning,
            MapState::Failed,
            MapState::Unreadable,
        ] {
            assert!(!s.has_map(), "{s:?}");
        }
    }
}
