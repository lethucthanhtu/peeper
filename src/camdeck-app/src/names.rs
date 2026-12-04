//! The one place that turns a device into the name the user reads (ADR-0020).
//!
//! Order: the user's alias, then the vendor name (for a LAN camera, the name of its cloud
//! twin matched by serial first), then the model and the last four characters of the
//! serial, then a generic word. A raw device id or a full serial is never returned.

use std::collections::BTreeMap;

use camdeck_core::ids::DeviceId;

use crate::composition::ptz_routing::serials_match;
use crate::i18n::{self, Key};

/// What a running device reports about itself. Runtime only, never saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VendorInfo {
    pub name: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
}

/// The vendor info of every running LAN camera and cloud device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameBook {
    devices: BTreeMap<DeviceId, VendorInfo>,
}

impl NameBook {
    pub fn insert(&mut self, id: DeviceId, info: VendorInfo) {
        self.devices.insert(id, info);
    }

    pub fn get(&self, id: &DeviceId) -> Option<&VendorInfo> {
        self.devices.get(id)
    }

    /// The device of the other kind (LAN vs cloud) with the same serial.
    fn twin(&self, id: &DeviceId, serial: &str) -> Option<&VendorInfo> {
        self.devices
            .iter()
            .filter(|(other, _)| *other != id && other.is_bridge() != id.is_bridge())
            .find(|(_, v)| {
                v.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
            })
            .map(|(_, v)| v)
    }
}

/// The name a person gave `id` (the alias) or its vendor reports, when it is readable. `None` for a
/// camera that only has a model or a serial: [`display_name`] then adds the last four characters
/// of the serial, which AI agents must never see (ADR-0035).
pub fn given_name(id: &DeviceId, alias: Option<&str>, book: &NameBook) -> Option<String> {
    let own = book.get(id);
    let serial = own.and_then(|v| v.serial.as_deref());
    let twin = serial.and_then(|s| book.twin(id, s));
    let ok = |name: Option<&str>| -> Option<String> {
        let name = name?.trim();
        readable(name, id, serial).then(|| name.to_owned())
    };
    let own_name = || ok(own.and_then(|v| v.name.as_deref()));
    let twin_name = || ok(twin.and_then(|v| v.name.as_deref()));
    let vendor = if id.is_bridge() {
        own_name().or_else(twin_name)
    } else {
        twin_name().or_else(own_name)
    };
    ok(alias).or(vendor)
}

/// The readable name of `id`, for people. `alias` is the name the user gave it, if any. A camera
/// without a readable name shows its model and the last four characters of its serial.
pub fn display_name(id: &DeviceId, alias: Option<&str>, book: &NameBook) -> String {
    if let Some(name) = given_name(id, alias, book) {
        return name;
    }
    let own = book.get(id);
    let serial = own.and_then(|v| v.serial.as_deref());
    let twin = serial.and_then(|s| book.twin(id, s));
    let model = own
        .and_then(|v| v.model.as_deref())
        .or_else(|| twin.and_then(|v| v.model.as_deref()))
        .map(str::trim)
        .filter(|m| readable(m, id, serial));
    let generic = || i18n::t(Key::CameraGeneric).to_owned();
    match (model, serial.and_then(last_four)) {
        (Some(m), Some(tail)) => format!("{m} ·{tail}"),
        (Some(m), None) => m.to_owned(),
        (None, Some(tail)) => format!("{} ·{tail}", generic()),
        (None, None) => generic(),
    }
}

/// The last four characters of a serial, when it is long enough to hide the rest.
fn last_four(serial: &str) -> Option<String> {
    let chars: Vec<char> = serial.trim().chars().collect();
    (chars.len() > 4).then(|| chars[chars.len() - 4..].iter().collect())
}

/// False for an empty name, the device id, its vendor id, its serial or anything that
/// looks like a serial.
fn readable(name: &str, id: &DeviceId, serial: Option<&str>) -> bool {
    if name.is_empty() || name.eq_ignore_ascii_case(id.as_str()) {
        return false;
    }
    if let Some((_, vendor)) = id.bridge_parts()
        && name.eq_ignore_ascii_case(vendor)
    {
        return false;
    }
    if let Some(s) = id.as_str().split_once(':').map(|(_, rest)| rest)
        && name.eq_ignore_ascii_case(s)
    {
        return false;
    }
    if serial.is_some_and(|s| name.eq_ignore_ascii_case(s.trim()) || serials_match(name, s)) {
        return false;
    }
    !looks_like_serial(name)
}

/// One token of capitals and digits with at least five digits, like `BD1234567`.
fn looks_like_serial(name: &str) -> bool {
    name.len() >= 9
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && name.chars().filter(char::is_ascii_digit).count() >= 5
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERIAL: &str = "BD1234567";

    fn lan() -> DeviceId {
        DeviceId::new("lan:0f8e2c4a")
    }

    fn cloud() -> DeviceId {
        DeviceId::new(format!("bridge:ezviz:{SERIAL}"))
    }

    fn info(name: &str, model: Option<&str>, serial: Option<&str>) -> VendorInfo {
        VendorInfo {
            name: Some(name.into()),
            model: model.map(Into::into),
            serial: serial.map(Into::into),
        }
    }

    fn book(entries: Vec<(DeviceId, VendorInfo)>) -> NameBook {
        let mut b = NameBook::default();
        for (id, v) in entries {
            b.insert(id, v);
        }
        b
    }

    #[test]
    fn the_user_alias_wins() {
        let b = book(vec![(cloud(), info("Garage", None, Some(SERIAL)))]);
        assert_eq!(display_name(&cloud(), Some("Front door"), &b), "Front door");
    }

    #[test]
    fn an_alias_that_is_an_id_or_serial_falls_back_to_the_vendor_name() {
        let b = book(vec![(cloud(), info("Garage", None, Some(SERIAL)))]);
        for alias in [cloud().as_str(), SERIAL, "bd1234567", "", "  "] {
            assert_eq!(display_name(&cloud(), Some(alias), &b), "Garage", "{alias}");
        }
    }

    #[test]
    fn a_lan_tile_takes_its_cloud_twins_name() {
        let b = book(vec![
            (lan(), info("IPC", Some("CS-H8c"), Some(SERIAL))),
            (cloud(), info("Garage", None, Some(SERIAL))),
        ]);
        assert_eq!(display_name(&lan(), None, &b), "Garage");
        assert_eq!(display_name(&lan(), Some(lan().as_str()), &b), "Garage");
    }

    #[test]
    fn a_lan_tile_matches_a_longer_onvif_serial() {
        let b = book(vec![
            (lan(), info("", None, Some("CS-H8c-R100-BD1234567"))),
            (cloud(), info("Garage", None, Some(SERIAL))),
        ]);
        assert_eq!(display_name(&lan(), None, &b), "Garage");
    }

    #[test]
    fn without_names_it_shows_the_model_and_the_last_four() {
        let b = book(vec![(cloud(), info(SERIAL, Some("CS-H8c"), Some(SERIAL)))]);
        let name = display_name(&cloud(), None, &b);
        assert_eq!(name, "CS-H8c ·4567");
        assert!(!name.contains(SERIAL));
    }

    #[test]
    fn never_a_raw_id_or_full_serial() {
        let b = book(vec![(cloud(), info(SERIAL, None, Some(SERIAL)))]);
        let name = display_name(&cloud(), Some(cloud().as_str()), &b);
        assert!(name.ends_with("·4567"), "{name}");
        assert!(!name.contains(SERIAL) && !name.contains("bridge:"));
        let unknown = DeviceId::new("lan:abc");
        let name = display_name(&unknown, Some("lan:abc"), &NameBook::default());
        assert!(!name.contains("lan:") && !name.contains("abc"), "{name}");
        assert!(!name.is_empty());
    }

    #[test]
    fn serial_like_names_are_not_readable() {
        assert!(looks_like_serial("BD1234567"));
        assert!(looks_like_serial("Q12345678"));
        assert!(!looks_like_serial("Garage"));
        assert!(!looks_like_serial("CS-H8c-R100"));
        assert!(!looks_like_serial("CAM 1"));
    }
}
