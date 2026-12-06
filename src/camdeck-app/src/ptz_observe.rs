//! Pure helpers for matching observed ONVIF PTZ positions to known presets.

use std::time::Duration;

/// Pan, tilt, and zoom coordinates reported by ONVIF, when available.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PtzPosition {
    pub pan: Option<f64>,
    pub tilt: Option<f64>,
    pub zoom: Option<f64>,
}

impl PtzPosition {
    pub const fn new(pan: Option<f64>, tilt: Option<f64>, zoom: Option<f64>) -> Self {
        Self { pan, tilt, zoom }
    }

    /// Tests whether every axis present in both positions is within `tolerance`.
    /// At least pan or tilt must be comparable; zoom alone is not a scene location.
    pub fn matches(self, other: Self, tolerance: f64) -> bool {
        if !tolerance.is_finite() || tolerance < 0.0 {
            return false;
        }
        let mut compared_scene_axis = false;
        for (left, right, scene_axis) in [
            (self.pan, other.pan, true),
            (self.tilt, other.tilt, true),
            (self.zoom, other.zoom, false),
        ] {
            if let (Some(left), Some(right)) = (left, right) {
                if !left.is_finite() || !right.is_finite() || (left - right).abs() > tolerance {
                    return false;
                }
                compared_scene_axis |= scene_axis;
            }
        }
        compared_scene_axis
    }
}

/// A cached PTZ observation and when it was captured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionObservation {
    pub position: PtzPosition,
    pub observed_at: Duration,
}

impl PositionObservation {
    /// A probe is due once the cached observation is at least `max_age` old.
    /// A clock that went backwards does not make the cache expire.
    pub fn probe_due(self, now: Duration, max_age: Duration) -> bool {
        now.saturating_sub(self.observed_at) >= max_age
    }
}

/// Returns the id of the only preset whose saved position matches within `tolerance`.
/// Returns `None` when nothing matches or several presets do, so a preset is never guessed.
pub fn matching_preset<'a>(
    observed: PtzPosition,
    presets: &'a [(String, PtzPosition)],
    tolerance: f64,
) -> Option<&'a str> {
    let mut found = None;
    for (id, position) in presets {
        if observed.matches(*position, tolerance) {
            if found.is_some() {
                return None;
            }
            found = Some(id.as_str());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_partial_axes_but_requires_pan_or_tilt() {
        let one_axis = PtzPosition::new(Some(0.2), None, None);
        assert!(one_axis.matches(PtzPosition::new(Some(0.21), Some(0.5), None), 0.02));
        assert!(
            !PtzPosition::new(None, None, Some(0.2))
                .matches(PtzPosition::new(None, None, Some(0.2)), 0.02)
        );
    }

    #[test]
    fn rejects_invalid_or_distant_coordinates() {
        let pos = PtzPosition::new(Some(0.2), Some(0.4), Some(0.5));
        assert!(!pos.matches(PtzPosition::new(Some(f64::NAN), Some(0.4), Some(0.5)), 0.1));
        assert!(!pos.matches(pos, -0.1));
        assert!(!pos.matches(PtzPosition::new(Some(0.2), Some(0.7), Some(0.5)), 0.1));
    }

    #[test]
    fn returns_unique_matching_preset_only() {
        let presets = vec![
            (
                "entry".to_owned(),
                PtzPosition::new(Some(0.1), Some(0.2), None),
            ),
            (
                "yard".to_owned(),
                PtzPosition::new(Some(0.8), Some(0.7), None),
            ),
        ];
        assert_eq!(
            matching_preset(
                PtzPosition::new(Some(0.11), Some(0.2), None),
                &presets,
                0.02
            ),
            Some("entry")
        );
        let ambiguous = vec![presets[0].clone(), presets[0].clone()];
        assert_eq!(
            matching_preset(
                PtzPosition::new(Some(0.1), Some(0.2), None),
                &ambiguous,
                0.0
            ),
            None
        );
    }

    #[test]
    fn cache_expires_without_underflowing_clock() {
        let observation = PositionObservation {
            position: PtzPosition::new(Some(0.0), Some(0.0), None),
            observed_at: Duration::from_secs(10),
        };
        assert!(!observation.probe_due(Duration::from_secs(11), Duration::from_secs(2)));
        assert!(observation.probe_due(Duration::from_secs(12), Duration::from_secs(2)));
        assert!(!observation.probe_due(Duration::from_secs(9), Duration::from_secs(2)));
    }
}
