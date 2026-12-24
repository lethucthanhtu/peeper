//! The action registry: every command a user can run in the main window, with a stable id, a
//! label, a category, default keys and what it needs to act. Keyboard shortcuts use it now; the
//! gamepad remap, the command palette and the pinned hover-bar buttons ([`pins`]) read the same
//! list.
//! See `docs/superpowers/specs/2026-12-06-action-registry.md`.

pub mod chord;
mod defaults;
pub mod dispatch;
mod id;
pub mod keymap;
pub mod pins;
pub mod single_key;

pub use chord::Chord;
pub use defaults::{RESERVED, is_reserved, is_reserved_for};
pub use id::{
    ActionId, Category, Needs, TOAST_LAUNCH_PREFIX, Trigger, from_toast_launch, toast_launch,
};
pub use keymap::Keymap;

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use camdeck_core::caps::QuickControl;
    use eframe::egui::Key as K;

    use super::*;

    #[test]
    fn ids_are_unique_and_parse_back() {
        let ids: HashSet<_> = ActionId::ALL.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), ActionId::ALL.len());
        for a in ActionId::ALL {
            assert_eq!(ActionId::from_id(a.id()), Some(a));
        }
        assert_eq!(ActionId::from_id("camera.jump"), None);
    }

    #[test]
    fn defaults_have_no_conflict_and_no_reserved_chord() {
        let mut seen = HashSet::new();
        for a in ActionId::ALL {
            for c in a.defaults() {
                assert!(seen.insert(*c), "{c} is a default of two actions");
                assert!(!is_reserved_for(*c, a), "{c} of {} is reserved", a.id());
            }
        }
        assert_eq!(ActionId::Talk.defaults(), &[Chord::key(K::Space)]);
    }

    #[test]
    fn space_is_reserved_for_every_action_but_talk() {
        let space = Chord::key(K::Space);
        assert!(is_reserved(space));
        assert!(!is_reserved_for(space, ActionId::Talk));
        for a in ActionId::ALL.into_iter().filter(|a| *a != ActionId::Talk) {
            assert!(is_reserved_for(space, a), "{a:?}");
        }
        // Only Space is let through, and only for Talk.
        assert!(is_reserved_for(Chord::key(K::Escape), ActionId::Talk));
        for c in [
            Chord::alt(K::Tab),
            Chord::ctrl(K::Escape),
            Chord::shift(K::Escape),
        ] {
            assert!(is_reserved(c), "{c}");
        }
    }

    #[test]
    fn toast_launch_names_the_action_and_nothing_else() {
        for a in ActionId::ALL {
            assert_eq!(from_toast_launch(&toast_launch(a)), Some(a));
        }
        // A camera id or the update toast is not an action.
        for other in [
            "",
            "peeper:update",
            "view.notifications",
            "peeper:action:nope",
        ] {
            assert_eq!(from_toast_launch(other), None, "{other:?}");
        }
    }

    #[test]
    fn every_quick_control_has_its_own_action() {
        for c in QuickControl::ALL {
            let a = ActionId::of_quick(c);
            assert_eq!(a.quick_control(), Some(c));
            assert_eq!(a.category(), Category::Camera);
            assert_eq!(a.trigger(), Trigger::Press);
            assert!(a.defaults().is_empty(), "{a:?} starts unbound");
        }
        assert_eq!(ActionId::Mute.quick_control(), None);
    }

    #[test]
    fn every_action_has_a_label_in_both_languages() {
        use crate::i18n::{Lang, tr};
        for lang in [Lang::En, Lang::Vi] {
            let labels: HashSet<_> = ActionId::ALL.iter().map(|a| tr(lang, a.label())).collect();
            assert_eq!(labels.len(), ActionId::ALL.len(), "{lang:?}");
        }
    }
}
