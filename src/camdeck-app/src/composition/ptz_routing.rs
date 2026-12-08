//! Where PTZ and playback of a camera go: the camera itself or its cloud twin, matched by
//! serial. Pure functions, no I/O.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;

use crate::state::PtzCmd;

/// Device-side safety net of a continuous PTZ move; the UI always follows with a stop.
pub const PTZ_TIMEOUT: Duration = Duration::from_secs(1);

/// A pin without a move for this long is dropped (HL-03): the device stopped on its own
/// after [`PTZ_TIMEOUT`], so a stop that never came must not keep the route frozen.
const PIN_EXPIRY: Duration = PTZ_TIMEOUT.saturating_mul(2);

/// A cloud device as the LAN merge and the PTZ fallback see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudCandidate {
    pub id: DeviceId,
    pub serial: Option<String>,
    pub ptz: bool,
    pub tap_to_point: bool,
    /// The cloud can list the device's presets, at least their names.
    pub preset_names: bool,
}

/// Shortest serial that may match as the tail of a longer one.
const MIN_SERIAL_TAIL: usize = 8;

/// Normalises a hardware serial (trimmed, uppercase) or returns `None` when absent/blank.
pub fn normalize_serial(serial: Option<&str>) -> Option<String> {
    let trimmed = serial?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_ascii_uppercase())
}

/// Serials are equal ignoring case and surrounding space; an empty serial matches nothing.
/// Hikvision-family ONVIF reports `model + date + short serial` while the cloud knows only
/// the short serial, so a long serial ending in a short one of at least
/// [`MIN_SERIAL_TAIL`] characters also matches.
pub fn serials_match(a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (normalize_serial(Some(a)), normalize_serial(Some(b))) else {
        return false;
    };
    let (long, short) = if a.len() >= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    long == short || (short.len() >= MIN_SERIAL_TAIL && long.ends_with(short.as_str()))
}

/// Picks a single unambiguous match for `serial` among `(candidate_serial, value)` pairs:
/// an exact normalized match wins; otherwise a suffix match is accepted only when every matched
/// candidate serial is mutually consistent under [`serials_match`].
fn unambiguous_serial_match<'a, T>(
    serial: &str,
    candidates: impl Iterator<Item = (&'a str, T)>,
) -> Option<T> {
    let target = normalize_serial(Some(serial))?;
    let matches: Vec<(String, T)> = candidates
        .filter_map(|(s, v)| {
            let norm = normalize_serial(Some(s))?;
            serials_match(&norm, &target).then_some((norm, v))
        })
        .collect();
    if matches.is_empty() {
        return None;
    }
    if let Some(idx) = matches.iter().position(|(s, _)| s == &target) {
        return matches.into_iter().nth(idx).map(|(_, v)| v);
    }
    let consistent = matches
        .iter()
        .enumerate()
        .all(|(i, (a, _))| matches[i + 1..].iter().all(|(b, _)| serials_match(a, b)));
    consistent.then(|| matches.into_iter().next().map(|(_, v)| v))?
}

/// Groups `(item, serial)` entries by physical device using [`serials_match`], refusing ambiguous
/// suffix merges.
///
/// Entries with an empty or missing serial stay in their own singleton group. Among entries with
/// serials, a connected component under [`serials_match`] merges as one group only when every
/// pair in the component mutually matches (an unambiguous clique). If a short serial matches two
/// distinct longer serials that do not match each other (for example `"12345678"` matching both
/// `"MODELA-12345678"` and `"MODELB-12345678"`), suffix links in that component are dropped and
/// only exact-match serials merge. Groups preserve earliest-member input order.
pub fn group_by_serial<T: Clone>(entries: &[(T, Option<String>)]) -> Vec<Vec<T>> {
    let norms: Vec<Option<String>> = entries
        .iter()
        .map(|(_, s)| normalize_serial(s.as_deref()))
        .collect();
    let n = entries.len();
    let mut visited = vec![false; n];
    let mut raw_groups: Vec<(usize, Vec<T>)> = Vec::new();

    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let Some(_) = norms[start] else {
            raw_groups.push((start, vec![entries[start].0.clone()]));
            continue;
        };

        // BFS to collect the connected component under `serials_match`.
        let mut comp = vec![start];
        let mut cursor = 0;
        while cursor < comp.len() {
            let cur = comp[cursor];
            cursor += 1;
            let Some(cur_s) = norms[cur].as_deref() else {
                continue;
            };
            for (other, other_s) in norms.iter().enumerate() {
                if !visited[other]
                    && let Some(os) = other_s.as_deref()
                    && serials_match(cur_s, os)
                {
                    visited[other] = true;
                    comp.push(other);
                }
            }
        }
        comp.sort_unstable();

        // Check whether every pair in the component is mutually consistent (unambiguous).
        let unambiguous = comp.iter().enumerate().all(|(i, &a)| {
            let sa = norms[a].as_deref().unwrap_or("");
            comp[i + 1..]
                .iter()
                .all(|&b| serials_match(sa, norms[b].as_deref().unwrap_or("")))
        });

        if unambiguous {
            let first = comp[0];
            let members = comp.into_iter().map(|i| entries[i].0.clone()).collect();
            raw_groups.push((first, members));
        } else {
            // Ambiguous suffix component: merge only exact normalized serial matches.
            let mut exact_groups: Vec<(String, usize, Vec<T>)> = Vec::new();
            for i in comp {
                let s = norms[i].as_deref().unwrap_or("");
                if let Some((_, _, members)) = exact_groups.iter_mut().find(|(k, _, _)| k == s) {
                    members.push(entries[i].0.clone());
                } else {
                    exact_groups.push((s.to_owned(), i, vec![entries[i].0.clone()]));
                }
            }
            for (_, first, members) in exact_groups {
                raw_groups.push((first, members));
            }
        }
    }

    raw_groups.sort_by_key(|(first, _)| *first);
    raw_groups.into_iter().map(|(_, members)| members).collect()
}

/// The unambiguous cloud device with PTZ whose serial matches `serial`.
pub fn match_cloud_by_serial(serial: &str, cloud: &[CloudCandidate]) -> Option<DeviceId> {
    unambiguous_serial_match(
        serial,
        cloud
            .iter()
            .filter(|c| c.ptz)
            .filter_map(|c| c.serial.as_deref().map(|s| (s, c.id.clone()))),
    )
}

/// The unambiguous cloud device with tap-to-point PTZ whose serial matches `serial`.
pub fn match_cloud_tap_to_point_by_serial(
    serial: &str,
    cloud: &[CloudCandidate],
) -> Option<DeviceId> {
    unambiguous_serial_match(
        serial,
        cloud
            .iter()
            .filter(|c| c.tap_to_point)
            .filter_map(|c| c.serial.as_deref().map(|s| (s, c.id.clone()))),
    )
}

/// The unambiguous cloud device that lists preset names whose serial matches `serial`.
pub fn match_cloud_preset_names_by_serial(
    serial: &str,
    cloud: &[CloudCandidate],
) -> Option<DeviceId> {
    unambiguous_serial_match(
        serial,
        cloud
            .iter()
            .filter(|c| c.preset_names)
            .filter_map(|c| c.serial.as_deref().map(|s| (s, c.id.clone()))),
    )
}

/// Where the PTZ of a LAN tile goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtzRoute {
    /// The camera itself, over ONVIF.
    Lan,
    /// The cloud device with the same serial.
    Cloud(DeviceId),
}

/// ONVIF PTZ wins whenever the probe found it. The cloud is used only for a probed camera
/// without working ONVIF PTZ (none found, or the probe could not tell) whose serial matches a
/// cloud device with PTZ. An unprobed camera stays on `Lan`: its probe will decide.
pub fn ptz_route(
    lan_caps: &Capabilities,
    lan_probe_failed: bool,
    lan_serial: Option<&str>,
    cloud: &[CloudCandidate],
) -> PtzRoute {
    let lan_works = lan_caps.ptz.is_some() && !lan_probe_failed;
    if lan_caps.probed_at.is_none() || lan_works {
        return PtzRoute::Lan;
    }
    lan_serial
        .and_then(|s| match_cloud_by_serial(s, cloud))
        .map_or(PtzRoute::Lan, PtzRoute::Cloud)
}

/// A cloud device as the playback route sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackCandidate {
    pub id: DeviceId,
    pub serial: Option<String>,
    pub playback: bool,
}

/// The unambiguous cloud device with playback whose serial matches `serial`.
pub fn match_cloud_playback_by_serial(
    serial: &str,
    cloud: &[PlaybackCandidate],
) -> Option<DeviceId> {
    unambiguous_serial_match(
        serial,
        cloud
            .iter()
            .filter(|c| c.playback)
            .filter_map(|c| c.serial.as_deref().map(|s| (s, c.id.clone()))),
    )
}

/// The device each moving tile is pinned to, with the time of its last move.
pub(super) type PtzPins<K, V> = HashMap<K, (V, Instant)>;

/// Picks the device for one PTZ command. The route can change while a camera moves (a
/// bridge list error, a new LAN probe), and a stop must reach the device that got the
/// move. So a move pins the device it used, later moves reuse it, and a stop goes to the
/// pinned device and releases it. A pin whose last move is [`PIN_EXPIRY`] old is dropped.
/// `fresh` is the device the route picks `now`.
pub(super) fn pin_ptz<K: Clone + Eq + Hash, V: Clone>(
    pinned: &mut PtzPins<K, V>,
    id: &K,
    cmd: &PtzCmd,
    fresh: Option<V>,
    now: Instant,
) -> Option<V> {
    if pinned
        .get(id)
        .is_some_and(|(_, at)| now.saturating_duration_since(*at) >= PIN_EXPIRY)
    {
        pinned.remove(id);
    }
    match cmd {
        PtzCmd::Move(_) => {
            let v = match pinned.get(id) {
                Some((v, _)) => v.clone(),
                None => fresh?,
            };
            pinned.insert(id.clone(), (v.clone(), now));
            Some(v)
        }
        PtzCmd::Stop => pinned.remove(id).map(|(v, _)| v).or(fresh),
        PtzCmd::Point { .. }
        | PtzCmd::Goto(_)
        | PtzCmd::SavePreset(_)
        | PtzCmd::RenamePreset { .. }
        | PtzCmd::DeletePreset(_) => fresh,
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::PtzCaps;
    use camdeck_core::traits::PtzVelocity;

    use super::*;

    /// Where playback for a camera goes.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum PlaybackRoute {
        /// The device itself supports playback.
        Own,
        /// A matching cloud twin provides playback for this LAN camera.
        Cloud(DeviceId),
    }

    /// The camera's own device when it supports playback, else the matching cloud twin by
    /// serial, else `None` (unsupported).
    fn playback_route(
        own_playback: bool,
        lan_serial: Option<&str>,
        cloud: &[PlaybackCandidate],
    ) -> Option<PlaybackRoute> {
        if own_playback {
            return Some(PlaybackRoute::Own);
        }
        lan_serial
            .and_then(|s| match_cloud_playback_by_serial(s, cloud))
            .map(PlaybackRoute::Cloud)
    }

    fn candidate(vendor: &str, serial: Option<&str>, ptz: bool) -> CloudCandidate {
        CloudCandidate {
            id: DeviceId::bridge("ezviz", vendor),
            serial: serial.map(Into::into),
            ptz,
            tap_to_point: ptz,
            preset_names: false,
        }
    }

    fn caps(ptz: bool, probed: bool) -> Capabilities {
        Capabilities {
            ptz: ptz.then_some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            probed_at: probed.then(std::time::SystemTime::now),
            ..Capabilities::default()
        }
    }

    fn mv() -> PtzCmd {
        PtzCmd::Move(PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        })
    }

    #[test]
    fn match_cloud_by_serial_ignores_case_and_space() {
        let cloud = [
            candidate("A", Some("OTHER"), true),
            candidate("B", Some("Abc123"), true),
        ];
        assert_eq!(
            match_cloud_by_serial("  abc123 ", &cloud),
            Some(DeviceId::bridge("ezviz", "B"))
        );
        assert_eq!(match_cloud_by_serial("nope", &cloud), None);
        assert_eq!(match_cloud_by_serial("", &cloud), None);
    }

    #[test]
    fn serials_match_full_onvif_serial_ending_in_cloud_serial() {
        // Hikvision-family ONVIF reports model + date + short serial; the cloud has the short one.
        assert!(serials_match(
            "CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009",
            "ZZ0000009"
        ));
        assert!(serials_match(
            "zz0000009",
            "CS-H8C-R100-1K3WKFL20000101AAAAZZ0000009"
        ));
        // A short tail is too weak to mean the same camera.
        assert!(!serials_match("CS-H8c-R100-1K3WKFL2000AAAA009", "009"));
        assert!(!serials_match("XZZ0000009", "ZZ0000008"));
    }

    #[test]
    fn match_cloud_by_serial_skips_devices_without_ptz() {
        let cloud = [
            candidate("A", Some("ABC123"), false),
            candidate("B", Some("ABC123"), true),
            candidate("C", None, true),
        ];
        assert_eq!(
            match_cloud_by_serial("ABC123", &cloud),
            Some(DeviceId::bridge("ezviz", "B"))
        );
        assert_eq!(match_cloud_by_serial("ABC123", &cloud[..1]), None);
    }

    #[test]
    fn ptz_stop_goes_to_the_device_that_got_the_move() {
        let (mv, t) = (mv(), Instant::now());
        let mut pinned = HashMap::new();
        // The move goes to the cloud, then the route flips to the LAN mid-move.
        assert_eq!(
            pin_ptz(&mut pinned, &1, &mv, Some("cloud"), t),
            Some("cloud")
        );
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("lan"), t), Some("cloud"));
        assert_eq!(
            pin_ptz(&mut pinned, &1, &PtzCmd::Stop, Some("lan"), t),
            Some("cloud")
        );
        // Released: the next move follows the current route.
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("lan"), t), Some("lan"));
        // A stop with no move in flight follows the route.
        assert_eq!(
            pin_ptz(&mut pinned, &2, &PtzCmd::Stop, Some("lan"), t),
            Some("lan")
        );
        assert!(pin_ptz(&mut pinned, &3, &mv, None::<&str>, t).is_none());
        assert!(!pinned.contains_key(&3));
    }

    /// HL-03: a move whose stop never arrives must not pin the tile's PTZ forever.
    #[test]
    fn ptz_pin_expires_without_a_stop() {
        let (mv, t0) = (mv(), Instant::now());
        let mut pinned = HashMap::new();
        assert_eq!(
            pin_ptz(&mut pinned, &1, &mv, Some("cloud"), t0),
            Some("cloud")
        );
        // Repeated moves keep the pin alive past the expiry of the first one.
        let t1 = t0 + PIN_EXPIRY - Duration::from_millis(1);
        assert_eq!(
            pin_ptz(&mut pinned, &1, &mv, Some("lan"), t1),
            Some("cloud")
        );
        let t2 = t1 + PIN_EXPIRY - Duration::from_millis(1);
        assert_eq!(
            pin_ptz(&mut pinned, &1, &mv, Some("lan"), t2),
            Some("cloud")
        );
        // No stop and no move for PTZ_TIMEOUT * 2: the next move follows the route.
        let t3 = t2 + PTZ_TIMEOUT * 2;
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("lan"), t3), Some("lan"));
        // A late stop after an expired pin follows the route too.
        let t4 = t3 + PTZ_TIMEOUT * 2;
        assert_eq!(
            pin_ptz(&mut pinned, &1, &PtzCmd::Stop, Some("cloud"), t4),
            Some("cloud")
        );
        assert!(pinned.is_empty());
    }

    #[test]
    fn ptz_routes_to_cloud_when_onvif_ptz_missing() {
        let cloud = [candidate("B", Some("ABC123"), true)];
        let want = PtzRoute::Cloud(DeviceId::bridge("ezviz", "B"));
        // Probed, no ONVIF PTZ.
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("abc123"), &cloud),
            want
        );
        // Probed, the PTZ step of the probe failed (caps may still claim PTZ).
        assert_eq!(
            ptz_route(&caps(true, true), true, Some("ABC123"), &cloud),
            want
        );
        // No serial match: nothing to fall back to.
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("OTHER"), &cloud),
            PtzRoute::Lan
        );
        assert_eq!(
            ptz_route(&caps(false, true), false, None, &cloud),
            PtzRoute::Lan
        );
        // A cloud device without PTZ is no fallback.
        let no_ptz = [candidate("B", Some("ABC123"), false)];
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("ABC123"), &no_ptz),
            PtzRoute::Lan
        );
    }

    #[test]
    fn ptz_stays_on_lan_when_onvif_ptz_works() {
        let cloud = [candidate("B", Some("ABC123"), true)];
        assert_eq!(
            ptz_route(&caps(true, true), false, Some("ABC123"), &cloud),
            PtzRoute::Lan
        );
        // Not probed yet: the probe decides, no flicker to the cloud meanwhile.
        assert_eq!(
            ptz_route(&caps(false, false), false, Some("ABC123"), &cloud),
            PtzRoute::Lan
        );
    }

    #[test]
    fn playback_route_matches_cloud_twin_or_reports_unsupported() {
        let twin = |playback| {
            [PlaybackCandidate {
                id: DeviceId::bridge("ezviz", "CAM1"),
                serial: Some("ZZ0000009".into()),
                playback,
            }]
        };
        let (with_pb, without_pb) = (twin(true), twin(false));

        // Own playback wins even without cloud candidates.
        assert_eq!(playback_route(true, None, &[]), Some(PlaybackRoute::Own));
        assert_eq!(
            playback_route(
                false,
                Some("CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009"),
                &with_pb
            ),
            Some(PlaybackRoute::Cloud(DeviceId::bridge("ezviz", "CAM1")))
        );
        assert_eq!(playback_route(false, Some("ZZ0000009"), &without_pb), None);
        assert_eq!(playback_route(false, Some("OTHER12345"), &with_pb), None);
        assert_eq!(playback_route(false, None, &with_pb), None);
    }

    #[test]
    fn match_cloud_tap_to_point_requires_flag() {
        let imou = CloudCandidate {
            id: DeviceId::bridge("imou", "A"),
            serial: Some("ZZ0000009".into()),
            ptz: true,
            tap_to_point: false,
            preset_names: false,
        };
        let ezviz = CloudCandidate {
            id: DeviceId::bridge("ezviz", "B"),
            serial: Some("ZZ0000009".into()),
            ptz: true,
            tap_to_point: true,
            preset_names: false,
        };
        assert_eq!(
            match_cloud_tap_to_point_by_serial("ZZ0000009", std::slice::from_ref(&imou)),
            None
        );
        assert_eq!(
            match_cloud_tap_to_point_by_serial(
                "CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009",
                &[imou, ezviz],
            ),
            Some(DeviceId::bridge("ezviz", "B"))
        );
    }

    #[test]
    fn match_cloud_preset_names_requires_flag_and_a_serial_match() {
        let names = CloudCandidate {
            preset_names: true,
            ..candidate("B", Some("ZZ0000009"), true)
        };
        let without = candidate("A", Some("ZZ0000009"), true);
        assert_eq!(
            match_cloud_preset_names_by_serial("ZZ0000009", std::slice::from_ref(&without)),
            None
        );
        assert_eq!(
            match_cloud_preset_names_by_serial(
                "CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009",
                &[without, names.clone()],
            ),
            Some(DeviceId::bridge("ezviz", "B"))
        );
        assert_eq!(
            match_cloud_preset_names_by_serial("ZZ0000008", std::slice::from_ref(&names)),
            None,
            "another camera's names are never borrowed"
        );
    }

    #[test]
    fn group_by_serial_refuses_ambiguous_suffix_merges_regardless_of_order() {
        let short_first = vec![
            ("cloud", Some("12345678".to_owned())),
            ("lan_a", Some("MODELA-12345678".to_owned())),
            ("lan_b", Some("MODELB-12345678".to_owned())),
        ];
        assert_eq!(
            group_by_serial(&short_first),
            vec![vec!["cloud"], vec!["lan_a"], vec!["lan_b"]]
        );

        let long_first = vec![
            ("lan_a", Some("MODELA-12345678".to_owned())),
            ("lan_b", Some("MODELB-12345678".to_owned())),
            ("cloud", Some("12345678".to_owned())),
        ];
        assert_eq!(
            group_by_serial(&long_first),
            vec![vec!["lan_a"], vec!["lan_b"], vec!["cloud"]]
        );

        // Exact matches inside an ambiguous component still merge, and unambiguous suffix pairs merge.
        let mixed = vec![
            ("lan_a", Some("MODELA-12345678".to_owned())),
            ("lan_a_dup", Some("modela-12345678 ".to_owned())),
            ("lan_b", Some("MODELB-12345678".to_owned())),
            ("cloud_ambig", Some("12345678".to_owned())),
            ("lan_c", Some("CS-H8c-R100-ZZ999999".to_owned())),
            ("cloud_c", Some("zz999999".to_owned())),
            ("blank", Some("   ".to_owned())),
            ("none", None),
        ];
        assert_eq!(
            group_by_serial(&mixed),
            vec![
                vec!["lan_a", "lan_a_dup"],
                vec!["lan_b"],
                vec!["cloud_ambig"],
                vec!["lan_c", "cloud_c"],
                vec!["blank"],
                vec!["none"],
            ]
        );
    }

    #[test]
    fn match_cloud_by_serial_rejects_ambiguous_suffix_candidates() {
        let cloud = [
            candidate("A", Some("MODELA-12345678"), true),
            candidate("B", Some("MODELB-12345678"), true),
        ];
        // Short serial matches two incompatible cloud devices -> refuse ambiguous match.
        assert_eq!(match_cloud_by_serial("12345678", &cloud), None);
        // Exact match still resolves unambiguously.
        assert_eq!(
            match_cloud_by_serial("MODELB-12345678", &cloud),
            Some(DeviceId::bridge("ezviz", "B"))
        );
    }
}
