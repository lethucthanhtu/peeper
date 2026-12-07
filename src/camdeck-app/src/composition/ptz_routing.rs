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
}

/// Shortest serial that may match as the tail of a longer one.
const MIN_SERIAL_TAIL: usize = 8;

/// Serials are equal ignoring case and surrounding space; an empty serial matches nothing.
/// Hikvision-family ONVIF reports `model + date + short serial` while the cloud knows only
/// the short serial, so a long serial ending in a short one of at least
/// [`MIN_SERIAL_TAIL`] characters also matches.
pub fn serials_match(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_uppercase(), b.trim().to_ascii_uppercase());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (long, short) = if a.len() >= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    long == short || (short.len() >= MIN_SERIAL_TAIL && long.ends_with(short.as_str()))
}

/// The first cloud device with PTZ whose serial matches `serial`.
pub fn match_cloud_by_serial(serial: &str, cloud: &[CloudCandidate]) -> Option<DeviceId> {
    cloud
        .iter()
        .find(|c| {
            c.ptz
                && c.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
        })
        .map(|c| c.id.clone())
}

/// The first cloud device with tap-to-point PTZ whose serial matches `serial`.
pub fn match_cloud_tap_to_point_by_serial(
    serial: &str,
    cloud: &[CloudCandidate],
) -> Option<DeviceId> {
    cloud
        .iter()
        .find(|c| {
            c.tap_to_point
                && c.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
        })
        .map(|c| c.id.clone())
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

/// The first cloud device with playback whose serial matches `serial`.
pub fn match_cloud_playback_by_serial(
    serial: &str,
    cloud: &[PlaybackCandidate],
) -> Option<DeviceId> {
    cloud
        .iter()
        .find(|c| {
            c.playback
                && c.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
        })
        .map(|c| c.id.clone())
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
        };
        let ezviz = CloudCandidate {
            id: DeviceId::bridge("ezviz", "B"),
            serial: Some("ZZ0000009".into()),
            ptz: true,
            tap_to_point: true,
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
}
