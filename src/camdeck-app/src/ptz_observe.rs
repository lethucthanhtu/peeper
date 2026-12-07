//! Pure helpers for matching observed ONVIF PTZ positions to known presets.

use std::time::Duration;

use camdeck_core::traits::{Preset, PtzPosition as CorePosition};

use crate::state::PtzObservation;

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

    /// Tests whether two positions describe the same place within `tolerance`.
    /// A scene axis (pan, tilt) known on one side only never matches: an observation that
    /// lacks tilt must not match every tilt. At least one scene axis must be compared; zoom
    /// is compared only when both sides have it and never identifies a scene on its own.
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
            match (left, right) {
                (Some(left), Some(right)) => {
                    if !left.is_finite() || !right.is_finite() || (left - right).abs() > tolerance {
                        return false;
                    }
                    compared_scene_axis |= scene_axis;
                }
                (Some(_), None) | (None, Some(_)) if scene_axis => return false,
                _ => {}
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

/// Computes the matching tolerance for a preset from its nearest other preset.
/// Distances use only scene axes present in both positions; zoom does not identify a scene.
pub fn preset_tolerance(target: PtzPosition, others: &[PtzPosition]) -> f64 {
    let nearest = others
        .iter()
        .filter_map(|other| scene_distance(target, *other))
        .filter(|distance| *distance > 0.0)
        .reduce(f64::min);
    nearest.map_or(0.02, |distance| 0.02_f64.min(0.35 * distance))
}

/// Distance over the scene axes. `None` when the positions can never match each other
/// (an axis known on one side only, non-finite values, or no scene axis at all).
fn scene_distance(left: PtzPosition, right: PtzPosition) -> Option<f64> {
    let mut squared = 0.0;
    let mut count = 0;
    for (left, right) in [(left.pan, right.pan), (left.tilt, right.tilt)] {
        match (left, right) {
            (Some(left), Some(right)) => {
                if !left.is_finite() || !right.is_finite() {
                    return None;
                }
                squared += (left - right).powi(2);
                count += 1;
            }
            (Some(_), None) | (None, Some(_)) => return None,
            (None, None) => {}
        }
    }
    (count > 0).then(|| squared.sqrt())
}

/// Returns the id of the only preset whose saved position matches within `tolerance`.
/// Returns `None` when nothing matches or several presets do, so a preset is never guessed.
pub fn matching_preset(
    observed: PtzPosition,
    presets: &[(String, PtzPosition)],
    tolerance: f64,
) -> Option<&str> {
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

/// Matches with a candidate-specific tolerance that narrows near another preset.
pub fn matching_preset_nearest(
    observed: PtzPosition,
    presets: &[(String, PtzPosition)],
) -> Option<&str> {
    let positions: Vec<_> = presets.iter().map(|(_, position)| *position).collect();
    match nearest_match(observed, &positions) {
        Match::One(index) => Some(presets[index].0.as_str()),
        Match::Nothing | Match::Several => None,
    }
}

/// How many positions `observed` matches with each one's own nearest-neighbour tolerance.
enum Match {
    Nothing,
    One(usize),
    Several,
}

fn nearest_match(observed: PtzPosition, positions: &[PtzPosition]) -> Match {
    let mut found = Match::Nothing;
    for (index, position) in positions.iter().enumerate() {
        let others: Vec<_> = positions
            .iter()
            .enumerate()
            .filter_map(|(other_index, other)| (other_index != index).then_some(*other))
            .collect();
        if observed.matches(*position, preset_tolerance(*position, &others)) {
            if matches!(found, Match::One(_)) {
                return Match::Several;
            }
            found = Match::One(index);
        }
    }
    found
}

/// A saved position the device reported with a non-finite axis: it matches nothing, and
/// `scene_distance` ignores it.
const UNUSABLE: PtzPosition = PtzPosition::new(Some(f64::NAN), Some(f64::NAN), None);

/// Widens a device position to `f64`; `None` when pan or tilt is not finite.
/// A non-finite zoom is dropped (zoom never identifies a scene).
fn widen(position: CorePosition) -> Option<PtzPosition> {
    let pan = f64::from(position.pan);
    let tilt = f64::from(position.tilt);
    let zoom = position.zoom.map(f64::from).filter(|zoom| zoom.is_finite());
    (pan.is_finite() && tilt.is_finite()).then(|| PtzPosition::new(Some(pan), Some(tilt), zoom))
}

/// Maps a device position to a saved preset. Presets without a stored position are skipped
/// (never invent a PresetId). No preset with a position -> Unknown. Exactly one match with
/// the nearest-preset tolerance -> Preset(id). Nothing matches -> Elsewhere. Several match
/// (ambiguous) or the observed position is non-finite -> Unknown: no information, so a
/// correct active preset is never cleared.
pub fn resolve_preset(observed: CorePosition, presets: &[Preset]) -> PtzObservation {
    let positioned: Vec<(&Preset, PtzPosition)> = presets
        .iter()
        .filter_map(|preset| Some((preset, widen(preset.position?).unwrap_or(UNUSABLE))))
        .collect();
    if positioned.is_empty() {
        return PtzObservation::Unknown;
    }
    let Some(observed) = widen(observed) else {
        return PtzObservation::Unknown;
    };
    let positions: Vec<PtzPosition> = positioned.iter().map(|(_, position)| *position).collect();
    match nearest_match(observed, &positions) {
        Match::One(index) => PtzObservation::Preset(positioned[index].0.id.clone()),
        Match::Nothing => PtzObservation::Elsewhere,
        Match::Several => PtzObservation::Unknown,
    }
}

/// Emits an observation after two consecutive equal non-Unknown polls. It keeps emitting on
/// every further equal poll: the reducer ignores a repeat, and it must see the preset again
/// after something else cleared it (scene jump, failed goto). Unknown resets the streak and
/// emits nothing.
#[derive(Debug, Default)]
pub struct Stabilizer {
    pending: Option<PtzObservation>,
}

impl Stabilizer {
    pub fn observe(&mut self, obs: PtzObservation) -> Option<PtzObservation> {
        if obs == PtzObservation::Unknown {
            self.pending = None;
            return None;
        }
        if self.pending.as_ref() != Some(&obs) {
            self.pending = Some(obs);
            return None;
        }
        Some(obs)
    }

    /// Forget everything (e.g. after Peeper's own move or a reconnect).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::ids::PresetId;

    #[test]
    fn partial_axes_never_match_a_full_preset() {
        let preset = PtzPosition::new(Some(0.21), Some(0.5), None);
        let pan_only = PtzPosition::new(Some(0.2), None, None);
        let tilt_only = PtzPosition::new(None, Some(0.5), None);
        assert!(!pan_only.matches(preset, 0.02));
        assert!(!preset.matches(pan_only, 0.02));
        assert!(!tilt_only.matches(preset, 0.02));
        assert!(!preset.matches(tilt_only, 0.02));
    }

    #[test]
    fn missing_tilt_does_not_match_any_tilt() {
        let pan_only = PtzPosition::new(Some(0.2), None, None);
        for tilt in [-1.0, 0.0, 0.5, 1.0] {
            let preset = PtzPosition::new(Some(0.2), Some(tilt), None);
            assert!(!pan_only.matches(preset, 0.02), "tilt {tilt}");
        }
    }

    #[test]
    fn matches_axes_present_on_both_sides_and_ignores_missing_zoom() {
        let pan_only = PtzPosition::new(Some(0.2), None, None);
        assert!(pan_only.matches(PtzPosition::new(Some(0.21), None, Some(0.4)), 0.02));
        let full = PtzPosition::new(Some(0.2), Some(0.5), Some(0.3));
        assert!(full.matches(PtzPosition::new(Some(0.21), Some(0.5), None), 0.02));
        assert!(!full.matches(PtzPosition::new(Some(0.2), Some(0.5), Some(0.5)), 0.02));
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

    #[test]
    fn tolerance_shrinks_to_keep_nearby_presets_distinct() {
        let target = PtzPosition::new(Some(0.0), Some(0.0), None);
        let far = PtzPosition::new(Some(0.5), Some(0.0), None);
        let near = PtzPosition::new(Some(0.04), Some(0.0), None);
        assert_eq!(preset_tolerance(target, &[far]), 0.02);
        assert!((preset_tolerance(target, &[near]) - 0.014).abs() < f64::EPSILON);
    }

    #[test]
    fn presets_that_can_never_match_do_not_shrink_the_tolerance() {
        let target = PtzPosition::new(Some(0.0), Some(0.0), None);
        let pan_only_neighbour = PtzPosition::new(Some(0.04), None, None);
        assert_eq!(preset_tolerance(target, &[pan_only_neighbour]), 0.02);
    }

    #[test]
    fn nearest_tolerance_does_not_alias_close_presets() {
        let presets = vec![
            ("a".to_owned(), PtzPosition::new(Some(0.0), Some(0.0), None)),
            (
                "b".to_owned(),
                PtzPosition::new(Some(0.04), Some(0.0), None),
            ),
        ];
        assert_eq!(
            matching_preset_nearest(PtzPosition::new(Some(0.0), Some(0.0), None), &presets),
            Some("a")
        );
        assert_eq!(
            matching_preset_nearest(PtzPosition::new(Some(0.02), Some(0.0), None), &presets),
            None
        );
    }

    fn core_preset(id: &str, position: Option<(f32, f32)>) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: format!("preset {id}"),
            position: position.map(|(pan, tilt)| CorePosition {
                pan,
                tilt,
                zoom: None,
            }),
        }
    }

    fn at(pan: f32, tilt: f32) -> CorePosition {
        CorePosition {
            pan,
            tilt,
            zoom: None,
        }
    }

    fn preset_obs(id: &str) -> PtzObservation {
        PtzObservation::Preset(PresetId::new(id))
    }

    #[test]
    fn resolves_exact_and_near_position() {
        let presets = [
            core_preset("1", Some((0.1, 0.2))),
            core_preset("2", Some((0.8, -0.4))),
        ];
        assert_eq!(resolve_preset(at(0.1, 0.2), &presets), preset_obs("1"));
        assert_eq!(resolve_preset(at(0.8, -0.41), &presets), preset_obs("2"));
    }

    #[test]
    fn outside_tolerance_is_elsewhere() {
        let presets = [core_preset("1", Some((0.1, 0.2)))];
        assert_eq!(
            resolve_preset(at(0.1, 0.3), &presets),
            PtzObservation::Elsewhere
        );
        assert_eq!(
            resolve_preset(at(0.5, 0.2), &presets),
            PtzObservation::Elsewhere
        );
    }

    #[test]
    fn ambiguous_close_presets_never_guess() {
        // Several presets match: the position says nothing certain, so it is Unknown and
        // never clears a correct active preset. Only "matches nothing" is Elsewhere.
        let same_spot = [
            core_preset("1", Some((0.3, 0.3))),
            core_preset("2", Some((0.3, 0.3))),
        ];
        assert_eq!(
            resolve_preset(at(0.3, 0.3), &same_spot),
            PtzObservation::Unknown
        );
        let close = [
            core_preset("1", Some((0.0, 0.0))),
            core_preset("2", Some((0.04, 0.0))),
        ];
        assert_eq!(resolve_preset(at(0.0, 0.0), &close), preset_obs("1"));
        assert_eq!(
            resolve_preset(at(0.02, 0.0), &close),
            PtzObservation::Elsewhere
        );
    }

    #[test]
    fn sparse_tokens_not_aliased() {
        let presets = [
            core_preset("3", None),
            core_preset("7", Some((0.5, 0.5))),
            core_preset("9", None),
        ];
        assert_eq!(resolve_preset(at(0.5, 0.5), &presets), preset_obs("7"));
        assert_eq!(
            resolve_preset(at(0.0, 0.0), &presets),
            PtzObservation::Elsewhere
        );
        let none_positioned = [core_preset("3", None), core_preset("7", None)];
        assert_eq!(
            resolve_preset(at(0.5, 0.5), &none_positioned),
            PtzObservation::Unknown
        );
        assert_eq!(resolve_preset(at(0.5, 0.5), &[]), PtzObservation::Unknown);
    }

    #[test]
    fn non_finite_positions_never_match() {
        let presets = [core_preset("1", Some((0.1, 0.2)))];
        assert_eq!(
            resolve_preset(at(f32::NAN, 0.2), &presets),
            PtzObservation::Unknown
        );
        let broken = [core_preset("1", Some((f32::INFINITY, 0.2)))];
        assert_eq!(
            resolve_preset(at(0.1, 0.2), &broken),
            PtzObservation::Elsewhere
        );
    }

    #[test]
    fn zoom_is_compared_only_when_both_sides_have_it() {
        let mut preset = core_preset("1", Some((0.1, 0.2)));
        preset.position.as_mut().unwrap().zoom = Some(0.5);
        let presets = [preset];
        let zoomed = |zoom| CorePosition {
            pan: 0.1,
            tilt: 0.2,
            zoom,
        };
        assert_eq!(resolve_preset(zoomed(None), &presets), preset_obs("1"));
        assert_eq!(resolve_preset(zoomed(Some(0.5)), &presets), preset_obs("1"));
        assert_eq!(
            resolve_preset(zoomed(Some(0.9)), &presets),
            PtzObservation::Elsewhere
        );
    }

    #[test]
    fn needs_two_matching_polls() {
        let mut stabilizer = Stabilizer::default();
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), Some(preset_obs("1")));
        // No dedupe: the reducer ignores a repeat, and a preset cleared meanwhile (scene
        // jump, failed goto) must come back with the next stable poll.
        assert_eq!(stabilizer.observe(preset_obs("1")), Some(preset_obs("1")));
        // A flip needs its own two polls.
        assert_eq!(stabilizer.observe(PtzObservation::Elsewhere), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(PtzObservation::Elsewhere), None);
        assert_eq!(
            stabilizer.observe(PtzObservation::Elsewhere),
            Some(PtzObservation::Elsewhere)
        );
    }

    #[test]
    fn unknown_resets_the_streak_and_emits_nothing() {
        let mut stabilizer = Stabilizer::default();
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(PtzObservation::Unknown), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), Some(preset_obs("1")));
        assert_eq!(stabilizer.observe(PtzObservation::Unknown), None);
        assert_eq!(stabilizer.observe(PtzObservation::Unknown), None);
    }

    #[test]
    fn reset_forgets_the_streak() {
        let mut stabilizer = Stabilizer::default();
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        stabilizer.reset();
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), Some(preset_obs("1")));
        stabilizer.reset();
        assert_eq!(stabilizer.observe(preset_obs("1")), None);
        assert_eq!(stabilizer.observe(preset_obs("1")), Some(preset_obs("1")));
    }
}
