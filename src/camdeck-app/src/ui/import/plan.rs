//! What an import turns into: the cameras that are added and the ones that are left out, each
//! with the reason, so the dialog can say so (UX-07) instead of dropping them silently.

use std::net::IpAddr;

use camdeck_config::import::{ImportResult, ImportedCamera};
use camdeck_config::model::CameraConfig;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use crate::i18n::{self, Key};

const IMPORT_PRESET: &str = "ezviz-h8c";

/// Why a Studio camera is not imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkipReason {
    /// The Studio list has no serial number, so it cannot be matched to a device on the LAN.
    NoSerial,
    /// Not found on the network and no address typed (or the typed one is not an IP).
    NoAddress,
    /// An earlier camera of the list has the same serial.
    DuplicateSerial,
}

impl SkipReason {
    pub(super) fn text(self) -> &'static str {
        i18n::t(match self {
            SkipReason::NoSerial => Key::ImportSkipNoSerial,
            SkipReason::NoAddress => Key::ImportSkipNoAddress,
            SkipReason::DuplicateSerial => Key::ImportSkipDuplicate,
        })
    }
}

/// A Studio camera that was left out, titled like its row in the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SkippedCamera {
    pub(super) title: String,
    pub(super) reason: SkipReason,
}

#[derive(Debug, Default)]
pub(super) struct ImportPlan {
    pub(super) configs: Vec<CameraConfig>,
    pub(super) skipped: Vec<SkippedCamera>,
}

/// The title of a camera row: its name, or its serial when it has no name.
pub(super) fn camera_title(cam: &ImportedCamera) -> &str {
    match cam.name.trim() {
        "" => cam.serial.trim(),
        n => n,
    }
}

fn serial_key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// Splits the Studio cameras into LAN cameras with preset `ezviz-h8c` that still need their
/// secret, and the ones that are skipped with a reason.
///
/// `matches` maps serial -> IP (discovered or typed by the user). Serials compare trimmed and
/// case-insensitively; a serial that appears twice is imported once.
pub(super) fn plan_import(r: &ImportResult, matches: &[(String, IpAddr)]) -> ImportPlan {
    let preset = PresetKey::new(IMPORT_PRESET);
    let user = camdeck_lan::presets::preset(&preset).and_then(|p| p.default_user.clone());
    let mut seen: Vec<String> = Vec::new();
    let mut plan = ImportPlan::default();
    for cam in &r.cameras {
        let key = serial_key(&cam.serial);
        let skip = |reason| SkippedCamera {
            title: camera_title(cam).to_owned(),
            reason,
        };
        if key.is_empty() {
            plan.skipped.push(skip(SkipReason::NoSerial));
            continue;
        }
        if seen.contains(&key) {
            plan.skipped.push(skip(SkipReason::DuplicateSerial));
            continue;
        }
        let found = matches.iter().find(|(s, _)| serial_key(s) == key);
        seen.push(key);
        let Some((_, ip)) = found else {
            plan.skipped.push(skip(SkipReason::NoAddress));
            continue;
        };
        let mut cfg = CameraConfig::new(
            DeviceId::lan(&uuid::Uuid::new_v4().to_string()),
            camera_title(cam),
            ProviderId::lan(),
            preset.clone(),
            ip.to_string(),
        );
        cfg.username.clone_from(&user);
        cfg.needs_secret = true;
        plan.configs.push(cfg);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(name: &str, serial: &str) -> ImportedCamera {
        ImportedCamera {
            name: name.into(),
            serial: serial.into(),
        }
    }

    fn result(cameras: Vec<ImportedCamera>) -> ImportResult {
        ImportResult {
            cameras,
            layout: None,
            photo_path: None,
        }
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn import_marks_cameras_needs_secret_and_h8c() {
        let r = result(vec![
            cam("Cổng trước", "FAKESN0001"),
            cam("Sân sau", "FAKESN0002"),
        ]);
        let plan = plan_import(&r, &[("FAKESN0001".into(), ip("192.168.1.50"))]);
        assert_eq!(plan.configs.len(), 1, "the unmatched camera is skipped");
        let c = &plan.configs[0];
        assert_eq!(c.preset, PresetKey::new("ezviz-h8c"));
        assert!(c.needs_secret);
        assert_eq!(c.host, "192.168.1.50");
        assert_eq!(c.provider, ProviderId::new("lan"));
        assert!(c.id.as_str().starts_with("lan:"));
        assert_eq!(c.name, "Cổng trước");
        assert_eq!(c.username.as_deref(), Some("admin"));
    }

    #[test]
    fn a_camera_without_an_address_is_reported_not_dropped() {
        let r = result(vec![
            cam("Cổng trước", "FAKESN0001"),
            cam("Sân sau", "FAKESN0002"),
        ]);
        let plan = plan_import(&r, &[("FAKESN0001".into(), ip("192.168.1.50"))]);
        assert_eq!(
            plan.skipped,
            vec![SkippedCamera {
                title: "Sân sau".into(),
                reason: SkipReason::NoAddress,
            }]
        );
    }

    #[test]
    fn serial_match_is_trimmed_and_case_insensitive() {
        let r = result(vec![cam("A", " fakesn0001 ")]);
        let plan = plan_import(&r, &[("FakeSN0001  ".into(), ip("10.0.0.7"))]);
        assert_eq!(plan.configs.len(), 1);
        assert_eq!(plan.configs[0].host, "10.0.0.7");
        assert!(plan.skipped.is_empty());
    }

    #[test]
    fn duplicate_serials_are_imported_once_with_fresh_ids_and_reported() {
        let r = result(vec![
            cam("A", "FAKESN0001"),
            cam("A again", "fakesn0001"),
            cam("B", "FAKESN0002"),
        ]);
        let m = [
            ("FAKESN0001".to_owned(), ip("10.0.0.1")),
            ("FAKESN0002".to_owned(), ip("10.0.0.2")),
        ];
        let plan = plan_import(&r, &m);
        assert_eq!(plan.configs.len(), 2);
        assert_ne!(plan.configs[0].id, plan.configs[1].id);
        assert_eq!(plan.configs[0].name, "A");
        assert_eq!(
            plan.skipped,
            vec![SkippedCamera {
                title: "A again".into(),
                reason: SkipReason::DuplicateSerial,
            }]
        );
    }

    #[test]
    fn blank_name_falls_back_to_serial_and_blank_serial_is_skipped_with_a_reason() {
        let r = result(vec![cam("  ", "FAKESN0003"), cam("No serial", "")]);
        let m = [
            ("FAKESN0003".to_owned(), ip("10.0.0.3")),
            (String::new(), ip("10.0.0.4")),
        ];
        let plan = plan_import(&r, &m);
        assert_eq!(plan.configs.len(), 1);
        assert_eq!(plan.configs[0].name, "FAKESN0003");
        assert_eq!(
            plan.skipped,
            vec![SkippedCamera {
                title: "No serial".into(),
                reason: SkipReason::NoSerial,
            }]
        );
    }

    #[test]
    fn every_skip_reason_has_its_own_words() {
        let all = [
            SkipReason::NoSerial,
            SkipReason::NoAddress,
            SkipReason::DuplicateSerial,
        ];
        for (i, a) in all.iter().enumerate() {
            assert!(!a.text().is_empty());
            for b in &all[i + 1..] {
                assert_ne!(a.text(), b.text());
            }
        }
    }
}
