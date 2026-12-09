//! The orange PTZ note on a tile (UX-27).
//!
//! A camera that never had PTZ must not wear a "PTZ unavailable" badge: the note is for a
//! camera where PTZ was expected and then failed. The LAN device sets its "probe failed" flag
//! whenever the camera is unreachable, so the flag alone cannot tell the two cases apart.
//! "Expected" means: the capabilities showed PTZ at some point in this session. The answer is
//! remembered per camera in the egui context, because a failed probe replaces the capabilities
//! with ones that have no PTZ.

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;
use eframe::egui;

use crate::i18n;

/// Whether PTZ is expected on camera `id`: its capabilities list PTZ now, or did earlier in
/// this session. Call once per frame per tile; it updates the memory.
pub fn expected(ctx: &egui::Context, id: &DeviceId, caps: Option<&Capabilities>) -> bool {
    let key = egui::Id::unique(("camdeck.tile.ptz-expected", id));
    let has_now = caps.is_some_and(|c| c.ptz.is_some());
    ctx.data_mut(|d| {
        let seen = d.get_temp::<bool>(key).unwrap_or(false);
        if has_now && !seen {
            d.insert_temp(key, true);
        }
        seen || has_now
    })
}

/// The text of the PTZ note, if the tile shows one. A cloud stand-in always says so; the
/// "probe failed" note shows only when PTZ was `expected`.
pub fn hint(cloud: Option<&str>, probe_failed: bool, expected: bool) -> Option<String> {
    if let Some(brand) = cloud {
        return Some(i18n::ptz_via_cloud(brand));
    }
    (probe_failed && expected).then(|| i18n::ptz_probe_failed().to_owned())
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::PtzCaps;

    use super::*;
    use crate::ui::theme;

    fn caps(ptz: bool) -> Capabilities {
        Capabilities {
            ptz: ptz.then(PtzCaps::default),
            ..Capabilities::default()
        }
    }

    #[test]
    fn a_camera_that_never_had_ptz_gets_no_note() {
        assert_eq!(hint(None, true, false), None);
    }

    #[test]
    fn a_camera_that_had_ptz_and_lost_it_gets_the_note() {
        assert_eq!(
            hint(None, true, true).as_deref(),
            Some(i18n::ptz_probe_failed())
        );
    }

    #[test]
    fn a_healthy_camera_gets_no_note() {
        assert_eq!(hint(None, false, true), None);
        assert_eq!(hint(None, false, false), None);
    }

    #[test]
    fn a_cloud_stand_in_always_says_so() {
        for (failed, expected) in [(false, false), (true, false), (true, true)] {
            assert_eq!(
                hint(Some("Fake"), failed, expected),
                Some(i18n::ptz_via_cloud("Fake"))
            );
        }
    }

    #[test]
    fn expected_remembers_ptz_after_the_capabilities_lose_it() {
        let ctx = egui::Context::default();
        let id = DeviceId::lan("cam-1");
        let other = DeviceId::lan("cam-2");
        let mut seen = Vec::new();
        for frame in [Some(caps(false)), Some(caps(true)), Some(caps(false)), None] {
            theme::run_headless(&ctx, egui::RawInput::default(), |_| {
                seen.push(expected(&ctx, &id, frame.as_ref()));
            });
        }
        assert_eq!(seen, [false, true, true, true]);
        theme::run_headless(&ctx, egui::RawInput::default(), |_| {
            assert!(!expected(&ctx, &other, Some(&caps(false))), "per camera");
        });
    }
}
