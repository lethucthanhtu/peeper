//! The name and description of each event kind.
//!
//! The Speech words live here, not in the big per-language tables, which may not grow.

use super::{Key, Lang, current, fmt1, t};

words!(
    /// Name of a speech event. It says what was heard, not that a person is at the camera.
    speech_label,
    speech_label_in,
    "Speech detected",
    "Phát hiện tiếng nói"
);
words!(
    /// When a speech event fires, for the notification settings.
    speech_desc,
    speech_desc_in,
    "Talking was heard near the camera.",
    "Phát hiện tiếng nói gần camera."
);

/// The short name of an event kind.
pub fn event_kind_label(kind: &camdeck_core::caps::EventKind) -> &'static str {
    use camdeck_core::caps::EventKind as K;
    match kind {
        K::Motion => t(Key::EventKindMotion),
        K::Person => t(Key::EventKindPerson),
        K::Vehicle => t(Key::EventKindVehicle),
        K::Pet => t(Key::EventKindPet),
        K::Face => t(Key::EventKindFace),
        K::LineCrossing => t(Key::EventKindLineCrossing),
        K::Intrusion => t(Key::EventKindIntrusion),
        K::Pir => t(Key::EventKindPir),
        K::Sound => t(Key::EventKindSound),
        K::Speech => speech_label(),
        K::BabyCry => t(Key::EventKindBabyCry),
        K::Doorbell => t(Key::EventKindDoorbell),
        K::Tamper => t(Key::EventKindTamper),
        K::SceneChange => t(Key::EventKindSceneChange),
        K::VideoLoss => t(Key::EventKindVideoLoss),
        K::DoorContact => t(Key::EventKindDoorContact),
        K::Emergency => t(Key::EventKindEmergency),
        K::Smoke => t(Key::EventKindSmoke),
        K::Gas => t(Key::EventKindGas),
        K::WaterLeak => t(Key::EventKindWaterLeak),
        K::LowBattery => t(Key::EventKindLowBattery),
        K::Storage => t(Key::EventKindStorage),
        K::Offline => t(Key::EventKindOffline),
        K::Online => t(Key::EventKindOnline),
        K::Privacy => t(Key::EventKindPrivacy),
        K::Defence => t(Key::EventKindDefence),
        K::Other(s) if s.as_ref() == crate::preset_schedule::EVENT_KIND => {
            t(Key::PresetScheduleTitle)
        }
        K::Other(s) if s.as_ref() == crate::area_sync::EVENT_KIND => t(Key::AreaPresetSyncTitle),
        K::Other(_) => t(Key::EventKindOther),
    }
}

/// One line that says when an event kind fires, for the notification settings.
pub fn event_kind_desc(kind: &camdeck_core::caps::EventKind) -> &'static str {
    use camdeck_core::caps::EventKind as K;
    t(match kind {
        K::Motion => Key::EventDescMotion,
        K::Person => Key::EventDescPerson,
        K::Vehicle => Key::EventDescVehicle,
        K::Pet => Key::EventDescPet,
        K::Face => Key::EventDescFace,
        K::LineCrossing => Key::EventDescLineCrossing,
        K::Intrusion => Key::EventDescIntrusion,
        K::Pir => Key::EventDescPir,
        K::Sound => Key::EventDescSound,
        K::Speech => return speech_desc(),
        K::BabyCry => Key::EventDescBabyCry,
        K::Doorbell => Key::EventDescDoorbell,
        K::Tamper => Key::EventDescTamper,
        K::SceneChange => Key::EventDescSceneChange,
        K::VideoLoss => Key::EventDescVideoLoss,
        K::DoorContact => Key::EventDescDoorContact,
        K::Emergency => Key::EventDescEmergency,
        K::Smoke => Key::EventDescSmoke,
        K::Gas => Key::EventDescGas,
        K::WaterLeak => Key::EventDescWaterLeak,
        K::LowBattery => Key::EventDescLowBattery,
        K::Storage => Key::EventDescStorage,
        K::Offline => Key::EventDescOffline,
        K::Online => Key::EventDescOnline,
        K::Privacy => Key::EventDescPrivacy,
        K::Defence => Key::EventDescDefence,
        K::Other(_) => Key::EventDescOther,
    })
}

/// The tooltip for an alarm kind the app does not know: the vendor's raw code.
pub fn event_kind_raw_code(code: &str) -> String {
    fmt1(current(), Key::EventKindRawCode, "{code}", code)
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::EventKind;

    use super::super::tr;
    use super::*;

    #[test]
    fn speech_has_its_own_words_in_both_languages() {
        assert_eq!(speech_label_in(Lang::En), "Speech detected");
        assert_eq!(speech_label_in(Lang::Vi), "Phát hiện tiếng nói");
        assert_ne!(speech_desc_in(Lang::En), speech_desc_in(Lang::Vi));
        for lang in [Lang::En, Lang::Vi] {
            for key in [Key::EventKindSound, Key::EventKindPerson] {
                assert_ne!(speech_label_in(lang), tr(lang, key), "{lang:?} {key:?}");
            }
            for key in [Key::EventDescSound, Key::EventDescPerson] {
                assert_ne!(speech_desc_in(lang), tr(lang, key), "{lang:?} {key:?}");
            }
        }
    }

    // Compares with both languages, because other tests may switch the current one.
    #[test]
    fn the_speech_kind_uses_the_speech_words() {
        let both = [Lang::En, Lang::Vi];
        let label = event_kind_label(&EventKind::Speech);
        assert!(both.map(speech_label_in).contains(&label), "{label}");
        let desc = event_kind_desc(&EventKind::Speech);
        assert!(both.map(speech_desc_in).contains(&desc), "{desc}");
    }

    #[test]
    fn sound_and_person_keep_their_words() {
        let both = [Lang::En, Lang::Vi];
        for (kind, label_key, desc_key) in [
            (EventKind::Sound, Key::EventKindSound, Key::EventDescSound),
            (
                EventKind::Person,
                Key::EventKindPerson,
                Key::EventDescPerson,
            ),
        ] {
            let label = event_kind_label(&kind);
            assert!(both.map(|l| tr(l, label_key)).contains(&label), "{label}");
            let desc = event_kind_desc(&kind);
            assert!(both.map(|l| tr(l, desc_key)).contains(&desc), "{desc}");
        }
    }
}
