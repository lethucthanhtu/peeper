//! Labels that tell cameras with the same name apart (owner item 13).
//!
//! A list of cameras (Notify for cameras, the preset schedule column, later the bridge sections of
//! the sidebar) shows each camera's [`crate::names::display_name`]. Two cameras can share one name,
//! so [`camera_labels`] looks at the whole list: a unique name is returned unchanged, and only
//! names that collide get a disambiguator, in this order of preference:
//!
//! 1. the source (bridge or account the camera comes from, or "LAN"),
//! 2. the channel (`Ch 2`, translated through [`crate::i18n`]),
//! 3. a short id suffix (`…1234`, the last four characters of the device id, only when the id is
//!    longer than that), the same short tail ADR-0020 allows in display names.
//!
//! A part is added only when it differs inside the colliding group, so two cameras of one account
//! are not both tagged with the same account name. If every part is exhausted and two labels are
//! still equal (identical data), a counter `(2)`, `(3)` keeps them apart. Only that short suffix
//! of an id is ever shown: a full serial, device id or IP address is never part of a label, and a
//! source that looks like one is ignored.
//!
//! The module has no egui in it so any front end can reuse it.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use camdeck_core::ids::DeviceId;

use crate::i18n::{self, Key, Lang};
use crate::state::AppState;

/// Between the name and each disambiguator.
const SEP: &str = " · ";
/// How many trailing characters of the device id the suffix shows.
const SUFFIX_CHARS: usize = 4;

/// One camera of a list, as plain data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraLabelInput<'a> {
    /// The name people read, normally [`crate::names::display_name`].
    pub name: &'a str,
    /// The bridge or account label the camera comes from ("EZVIZ", "Home account", "LAN").
    pub source: Option<&'a str>,
    /// The channel of a multi-channel recorder, 1-based.
    pub channel: Option<u32>,
    /// The raw device id or serial. Only its last four characters can ever be shown.
    pub device_id: &'a str,
}

/// The labels of `cameras`, in the same order. A unique name is returned as it is; names that
/// collide (ignoring case and surrounding blanks) get the smallest disambiguator that makes them
/// differ. See the module docs for the order.
pub fn camera_labels(cameras: &[CameraLabelInput<'_>]) -> Vec<String> {
    camera_labels_in(i18n::current(), cameras)
}

/// [`camera_labels`] with the channel word in `lang` instead of the active language.
fn camera_labels_in(lang: Lang, cameras: &[CameraLabelInput<'_>]) -> Vec<String> {
    let mut labels: Vec<String> = cameras.iter().map(|c| c.name.trim().to_owned()).collect();
    let parts: Vec<[Option<String>; 3]> = cameras.iter().map(|c| parts_of(lang, c)).collect();

    // Camera indexes by name, so only a colliding group is refined.
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, l) in labels.iter().enumerate() {
        groups.entry(l.to_lowercase()).or_default().push(i);
    }
    for group in groups.values().filter(|g| g.len() > 1) {
        for stage in 0..3 {
            // The cameras of the group that still share their label with another one.
            let colliding = still_colliding(group, &labels);
            if colliding.len() < 2 {
                break;
            }
            // A part that is the same for all of them (or missing for all) tells nothing.
            let distinct: HashSet<&Option<String>> =
                colliding.iter().map(|&i| &parts[i][stage]).collect();
            if distinct.len() < 2 {
                continue;
            }
            for &i in &colliding {
                if let Some(part) = &parts[i][stage] {
                    labels[i] = format!("{}{SEP}{part}", labels[i]);
                }
            }
        }
    }
    number_leftovers(&mut labels);
    labels
}

/// [`camera_labels`] for the cameras `ids` of the app: the name is [`AppState::display_name`], the
/// source is "LAN" or the bridge id of the device id. Same order as `ids`. The account name of a
/// bridge is not known to [`AppState`]; a caller that has it can build the inputs itself.
pub fn camera_labels_for(state: &AppState, ids: &[DeviceId]) -> Vec<String> {
    let names: Vec<String> = ids.iter().map(|id| state.display_name(id)).collect();
    let inputs: Vec<CameraLabelInput<'_>> = ids
        .iter()
        .zip(&names)
        .map(|(id, name)| CameraLabelInput {
            name,
            source: match id.bridge_parts() {
                Some((bridge, _)) => Some(bridge),
                None => id
                    .as_str()
                    .starts_with("lan:")
                    .then_some(i18n::t(Key::SourceLan)),
            },
            channel: None,
            device_id: id.as_str(),
        })
        .collect();
    camera_labels(&inputs)
}

/// The label of `id` among the cameras `ids` (which should contain it). A convenience for a list
/// that draws one row at a time.
pub fn camera_label(state: &AppState, ids: &[DeviceId], id: &DeviceId) -> String {
    let labels = camera_labels_for(state, ids);
    ids.iter()
        .position(|other| other == id)
        .and_then(|i| labels.into_iter().nth(i))
        .unwrap_or_else(|| state.display_name(id))
}

/// Source, channel and suffix of one camera, already formatted, or `None` when it has none.
fn parts_of(lang: Lang, c: &CameraLabelInput<'_>) -> [Option<String>; 3] {
    let source = c
        .source
        .map(str::trim)
        .filter(|s| !s.is_empty() && !leaks(s, c.device_id))
        .map(str::to_owned);
    let channel = c
        .channel
        .map(|n| format!("{} {n}", i18n::tr(lang, Key::CameraLabelChannel)));
    let chars: Vec<char> = c.device_id.trim().chars().collect();
    let suffix = (chars.len() > SUFFIX_CHARS).then(|| {
        let tail: String = chars[chars.len() - SUFFIX_CHARS..].iter().collect();
        format!("…{tail}")
    });
    [source, channel, suffix]
}

/// True for a "source" that is really the device id (or its vendor part), a serial-looking token
/// or an IP address (with or without a port).
fn leaks(source: &str, device_id: &str) -> bool {
    let id = device_id.trim();
    let tail = id.rsplit_once(':').map_or(id, |(_, t)| t);
    if source.eq_ignore_ascii_case(id) || source.eq_ignore_ascii_case(tail) {
        return true;
    }
    let host = source.rsplit_once(':').map_or(source, |(h, _)| h);
    if source.parse::<IpAddr>().is_ok() || host.parse::<IpAddr>().is_ok() {
        return true;
    }
    // One token with at least five digits and nine characters, like `BD1234567`.
    source.len() >= 9
        && source.chars().all(|c| c.is_ascii_alphanumeric())
        && source.chars().filter(char::is_ascii_digit).count() >= 5
}

/// The members of `group` whose label equals (ignoring case) the label of another member.
fn still_colliding(group: &[usize], labels: &[String]) -> Vec<usize> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for &i in group {
        *count.entry(labels[i].to_lowercase()).or_default() += 1;
    }
    group
        .iter()
        .copied()
        .filter(|&i| count[&labels[i].to_lowercase()] > 1)
        .collect()
}

/// Last resort: identical labels get `(2)`, `(3)` so no two rows read the same.
fn number_leftovers(labels: &mut [String]) {
    let mut taken: HashSet<String> = HashSet::new();
    for label in labels.iter_mut() {
        if taken.insert(label.to_lowercase()) {
            continue;
        }
        let base = label.clone();
        let mut n = 2;
        loop {
            let candidate = format!("{base} ({n})");
            if taken.insert(candidate.to_lowercase()) {
                *label = candidate;
                break;
            }
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERIAL_A: &str = "FAKE123456789";
    const SERIAL_B: &str = "FAKE987654321";
    const IP: &str = "192.0.2.10";

    fn cam<'a>(name: &'a str, source: Option<&'a str>, id: &'a str) -> CameraLabelInput<'a> {
        CameraLabelInput {
            name,
            source,
            channel: None,
            device_id: id,
        }
    }

    #[test]
    fn unique_names_are_returned_unchanged() {
        let cams = [
            cam("Front gate", Some("EZVIZ"), SERIAL_A),
            cam("Garden", Some("Imou"), SERIAL_B),
        ];
        assert_eq!(camera_labels(&cams), ["Front gate", "Garden"]);
    }

    #[test]
    fn only_the_colliding_names_get_a_disambiguator() {
        let cams = [
            cam("Door", Some("Home"), SERIAL_A),
            cam("Garden", Some("Home"), SERIAL_B),
            cam("Door", Some("Office"), "FAKE000000042"),
        ];
        let labels = camera_labels(&cams);
        assert_eq!(labels[1], "Garden");
        assert_eq!(labels[0], "Door · Home");
        assert_eq!(labels[2], "Door · Office");
    }

    #[test]
    fn duplicates_are_told_apart_ignoring_case_and_blanks() {
        let cams = [
            cam("Door", Some("Home"), SERIAL_A),
            cam("  door ", Some("Office"), SERIAL_B),
        ];
        let labels = camera_labels(&cams);
        assert_ne!(labels[0].to_lowercase(), labels[1].to_lowercase());
        assert!(labels[0].contains("Home") && labels[1].contains("Office"));
    }

    #[test]
    fn the_source_is_preferred_over_channel_and_suffix() {
        let a = CameraLabelInput {
            channel: Some(1),
            ..cam("Door", Some("Home"), SERIAL_A)
        };
        let b = CameraLabelInput {
            channel: Some(1),
            ..cam("Door", Some("Office"), SERIAL_B)
        };
        assert_eq!(camera_labels(&[a, b]), ["Door · Home", "Door · Office"]);
    }

    #[test]
    fn the_channel_comes_next_when_the_source_is_the_same() {
        let a = CameraLabelInput {
            channel: Some(1),
            ..cam("NVR", Some("Home"), SERIAL_A)
        };
        let b = CameraLabelInput {
            channel: Some(2),
            ..cam("NVR", Some("Home"), SERIAL_A)
        };
        assert_eq!(
            camera_labels_in(Lang::En, &[a, b]),
            ["NVR · Ch 1", "NVR · Ch 2"]
        );
    }

    #[test]
    fn the_channel_word_is_translated() {
        let a = CameraLabelInput {
            channel: Some(1),
            ..cam("NVR", Some("Home"), SERIAL_A)
        };
        let b = CameraLabelInput {
            channel: Some(2),
            ..cam("NVR", Some("Home"), SERIAL_A)
        };
        assert_eq!(
            camera_labels_in(Lang::Vi, &[a, b]),
            ["NVR · Kênh 1", "NVR · Kênh 2"]
        );
    }

    #[test]
    fn the_short_suffix_is_the_last_resort() {
        let cams = [
            cam("Door", Some("Home"), SERIAL_A),
            cam("Door", Some("Home"), SERIAL_B),
        ];
        assert_eq!(camera_labels(&cams), ["Door · …6789", "Door · …4321"]);
    }

    #[test]
    fn a_source_refines_only_the_cameras_that_still_collide() {
        let cams = [
            cam("Door", Some("Home"), SERIAL_A),
            cam("Door", Some("Home"), SERIAL_B),
            cam("Door", Some("Office"), "FAKE000000042"),
        ];
        let labels = camera_labels(&cams);
        assert_eq!(labels[2], "Door · Office");
        assert_eq!(labels[0], "Door · Home · …6789");
        assert_eq!(labels[1], "Door · Home · …4321");
    }

    #[test]
    fn identical_cameras_get_a_counter_instead_of_equal_labels() {
        let cams = [cam("Door", None, "x"), cam("Door", None, "x")];
        assert_eq!(camera_labels(&cams), ["Door", "Door (2)"]);
    }

    #[test]
    fn no_label_carries_a_full_serial_device_id_or_ip() {
        let cams = [
            cam("Door", Some(IP), SERIAL_A),
            cam("Door", Some("192.0.2.11:554"), SERIAL_B),
            cam("Door", Some(SERIAL_A), "bridge:ezviz:FAKE555555555"),
            cam("Door", None, "lan:0f8e2c4a-aaaa-bbbb"),
            cam("Door", Some("Home"), "bridge:ezviz:FAKE666666666"),
        ];
        let labels = camera_labels(&cams);
        for label in &labels {
            for secret in [
                SERIAL_A,
                SERIAL_B,
                "FAKE555555555",
                "FAKE666666666",
                "bridge:",
                "lan:",
                "0f8e2c4a",
                "192.0.2.",
            ] {
                assert!(!label.contains(secret), "{label:?} shows {secret:?}");
            }
        }
        let unique: HashSet<String> = labels.iter().map(|l| l.to_lowercase()).collect();
        assert_eq!(unique.len(), labels.len(), "{labels:?}");
    }

    #[test]
    fn a_short_id_is_never_shown_as_a_suffix() {
        let cams = [cam("Door", None, "AB12"), cam("Door", None, "CD34")];
        let labels = camera_labels(&cams);
        assert!(
            labels
                .iter()
                .all(|l| !l.contains("AB12") && !l.contains("CD34"))
        );
    }

    #[test]
    fn an_empty_list_gives_no_labels() {
        assert!(camera_labels(&[]).is_empty());
    }
}
