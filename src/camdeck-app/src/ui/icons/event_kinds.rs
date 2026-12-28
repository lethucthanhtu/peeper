//! Which icon each event kind shows.

use super::Icon;

/// The icon for an event kind, shared by toasts, the notification centre and settings.
pub fn event_kind_icon(kind: &camdeck_core::caps::EventKind) -> Icon {
    use camdeck_core::caps::EventKind as K;
    match kind {
        K::Motion => Icon::Motion,
        K::Person => Icon::Person,
        K::Vehicle => Icon::Car,
        K::Pet => Icon::Paw,
        K::Face => Icon::Face,
        K::LineCrossing => Icon::LineCross,
        K::Intrusion => Icon::Region,
        K::Pir => Icon::Pir,
        K::Sound => Icon::Speaker,
        K::Speech => Icon::Speech,
        K::BabyCry => Icon::Baby,
        K::Doorbell => Icon::Doorbell,
        K::Tamper => Icon::Tamper,
        K::SceneChange => Icon::Camera,
        K::VideoLoss => Icon::Video,
        K::DoorContact => Icon::Door,
        K::Emergency => Icon::Siren,
        K::Smoke | K::Gas => Icon::Flame,
        K::WaterLeak => Icon::Drop,
        K::LowBattery => Icon::Battery,
        K::Storage => Icon::SdCard,
        K::Offline => Icon::CloudOff,
        K::Online => Icon::Link,
        K::Privacy => Icon::EyeOff,
        K::Defence => Icon::Shield,
        K::Other(_) => Icon::Warning,
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::EventKind;

    use super::*;

    #[test]
    fn speech_shares_its_icon_with_no_other_kind() {
        assert_eq!(event_kind_icon(&EventKind::Speech), Icon::Speech);
        for kind in EventKind::KNOWN {
            if kind != EventKind::Speech {
                assert_ne!(event_kind_icon(&kind), Icon::Speech, "{kind:?}");
            }
        }
    }

    #[test]
    fn sound_and_person_keep_their_icons() {
        assert_eq!(event_kind_icon(&EventKind::Sound), Icon::Speaker);
        assert_eq!(event_kind_icon(&EventKind::Person), Icon::Person);
    }
}
