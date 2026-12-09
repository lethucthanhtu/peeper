//! The live key bindings: the registry's defaults plus the user's overrides from `[shortcuts]`.

use std::collections::BTreeMap;

use camdeck_config::model::ShortcutsConfig;
use eframe::egui::{Key, Modifiers};

use super::{ActionId, Chord};

/// Every action's chords, in registry order. One chord belongs to at most one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    chords: BTreeMap<ActionId, Vec<Chord>>,
    /// The "single-key shortcuts" switch is off, see [`super::single_key`].
    single_keys_off: bool,
}

impl Default for Keymap {
    fn default() -> Keymap {
        Keymap {
            chords: ActionId::ALL
                .into_iter()
                .map(|a| (a, a.defaults().to_vec()))
                .collect(),
            single_keys_off: false,
        }
    }
}

impl Keymap {
    /// Defaults with the saved overrides on top. Unknown ids, unparsable or reserved chords are
    /// skipped. A chord saved for two actions stays with the first one in registry order.
    pub fn from_config(saved: &ShortcutsConfig) -> Keymap {
        Keymap::build(saved).0
    }

    /// [`Keymap::from_config`] that also logs a chord saved for two actions, by action ids
    /// only. For the one place that rebuilds the live keymap when the config changes; the
    /// Settings page, which builds one every frame, uses `from_config`.
    pub fn from_config_logged(saved: &ShortcutsConfig) -> Keymap {
        let (map, dropped) = Keymap::build(saved);
        for (loser, owner) in dropped {
            tracing::warn!(
                action = loser.id(),
                kept_by = owner.id(),
                "shortcut ignored: its key is saved for two actions"
            );
        }
        map
    }

    /// The keymap, and for each chord a later action lost the pair (loser, keeper).
    fn build(saved: &ShortcutsConfig) -> (Keymap, Vec<(ActionId, ActionId)>) {
        let mut map = Keymap {
            single_keys_off: saved.single_keys_off,
            ..Keymap::default()
        };
        for (id, texts) in &saved.bindings {
            if let Some(a) = ActionId::from_id(id) {
                let mut list: Vec<Chord> = Vec::new();
                for c in texts.iter().filter_map(|t| Chord::parse(t)) {
                    if !super::is_reserved_for(c, a) && !list.contains(&c) {
                        list.push(c);
                    }
                }
                map.chords.insert(a, list);
            }
        }
        // Drop chords a later action shares with an earlier one.
        let mut seen: Vec<(Chord, ActionId)> = Vec::new();
        let mut dropped = Vec::new();
        for a in ActionId::ALL {
            let list = map.chords.entry(a).or_default();
            list.retain(|c| match seen.iter().find(|(s, _)| s == c) {
                Some((_, owner)) => {
                    dropped.push((a, *owner));
                    false
                }
                None => true,
            });
            seen.extend(list.iter().map(|c| (*c, a)));
        }
        (map, dropped)
    }

    /// Only the actions whose chords differ from the defaults; an empty list means unbound.
    /// The pinned bar buttons share the `[shortcuts]` section but are not part of the keymap,
    /// so they are carried over from `saved` as they are. The single-key switch is the map's own.
    pub fn to_config(&self, saved: &ShortcutsConfig) -> ShortcutsConfig {
        ShortcutsConfig {
            pinned: saved.pinned.clone(),
            single_keys_off: self.single_keys_off,
            bindings: ActionId::ALL
                .into_iter()
                .filter(|a| !self.is_default(*a))
                .map(|a| {
                    let texts = self.chords(a).iter().map(|c| c.to_string()).collect();
                    (a.id().to_string(), texts)
                })
                .collect(),
        }
    }

    /// Whether the user switched the single-key shortcuts off ([`super::single_key`]).
    pub fn single_keys_off(&self) -> bool {
        self.single_keys_off
    }

    /// Switches the single-key shortcuts off or on again. The bindings stay as they are.
    pub fn set_single_keys_off(&mut self, off: bool) {
        self.single_keys_off = off;
    }

    pub fn chords(&self, a: ActionId) -> &[Chord] {
        self.chords.get(&a).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn action_for(&self, c: Chord) -> Option<ActionId> {
        ActionId::ALL
            .into_iter()
            .find(|a| self.chords(*a).contains(&c))
    }

    /// The other action that owns `c`, if any.
    pub fn conflict(&self, c: Chord, except: ActionId) -> Option<ActionId> {
        self.action_for(c).filter(|a| *a != except)
    }

    pub fn is_default(&self, a: ActionId) -> bool {
        self.chords(a) == a.defaults()
    }

    /// Makes `c` the only chord of `a`, taking it from any other action. A reserved chord is
    /// refused (returns false) and nothing changes.
    pub fn bind(&mut self, a: ActionId, c: Chord) -> bool {
        if super::is_reserved_for(c, a) {
            return false;
        }
        for list in self.chords.values_mut() {
            list.retain(|x| *x != c);
        }
        self.chords.insert(a, vec![c]);
        true
    }

    /// Whether the held-type action `a` is held: one of its keys is down (`key_down`) while
    /// `m` are the modifiers. The chord's own modifiers must be held; extra ones don't matter,
    /// unless that modified chord belongs to another action: Shift+ArrowUp pans, Ctrl+ArrowUp
    /// bound to Snapshot does not.
    pub fn is_held(&self, a: ActionId, m: Modifiers, key_down: impl Fn(Key) -> bool) -> bool {
        self.chords(a).iter().any(|c| {
            if !super::single_key::fires(*c, a, false, self.single_keys_off) {
                return false;
            }
            let held = Chord::from_event(c.key, m);
            key_down(c.key)
                && (!c.ctrl || held.ctrl)
                && (!c.shift || held.shift)
                && (!c.alt || held.alt)
                && self.action_for(held).is_none_or(|owner| owner == a)
        })
    }

    pub fn unbind(&mut self, a: ActionId) {
        self.chords.insert(a, Vec::new());
    }

    /// Back to the defaults. A default chord now used by another action is taken back from it.
    pub fn reset(&mut self, a: ActionId) {
        for c in a.defaults() {
            for (other, list) in self.chords.iter_mut() {
                if *other != a {
                    list.retain(|x| x != c);
                }
            }
        }
        self.chords.insert(a, a.defaults().to_vec());
    }

    pub fn reset_all(&mut self) {
        *self = Keymap {
            single_keys_off: self.single_keys_off,
            ..Keymap::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(pairs: &[(&str, &[&str])]) -> ShortcutsConfig {
        ShortcutsConfig {
            bindings: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
                .collect(),
            ..ShortcutsConfig::default()
        }
    }

    #[test]
    fn defaults_save_nothing_and_an_old_config_loads_the_defaults() {
        let map = Keymap::from_config(&ShortcutsConfig::default());
        assert_eq!(map, Keymap::default());
        assert!(
            map.to_config(&ShortcutsConfig::default())
                .bindings
                .is_empty()
        );
        assert_eq!(map.action_for(Chord::key(Key::S)), Some(ActionId::Snapshot));
        assert_eq!(
            map.action_for(Chord::key(Key::Equals)),
            Some(ActionId::PtzZoomIn)
        );
    }

    #[test]
    fn overrides_round_trip_through_config() {
        let mut map = Keymap::default();
        map.bind(ActionId::Snapshot, Chord::ctrl(Key::S));
        map.unbind(ActionId::Mute);
        map.bind(ActionId::Talk, Chord::key(Key::T));
        let cfg = map.to_config(&ShortcutsConfig::default());
        assert_eq!(cfg.bindings["camera.snapshot"], vec!["Ctrl+S".to_string()]);
        assert!(cfg.bindings["camera.mute"].is_empty());
        assert_eq!(cfg.bindings.len(), 3);
        assert_eq!(Keymap::from_config(&cfg), map);
    }

    #[test]
    fn unknown_ids_bad_and_reserved_chords_are_skipped() {
        let map = Keymap::from_config(&saved(&[
            ("camera.jump", &["J"]),
            ("camera.snapshot", &["Hyper+S", "Ctrl+C", "P"]),
        ]));
        assert_eq!(map.chords(ActionId::Snapshot), &[Chord::key(Key::P)]);
        assert_eq!(map.action_for(Chord::key(Key::J)), None);
    }

    #[test]
    fn a_hand_edited_conflict_keeps_the_first_action() {
        // Mute (later in the registry) also claims F, the fullscreen key.
        let map = Keymap::from_config(&saved(&[("camera.mute", &["F", "M"])]));
        assert_eq!(
            map.action_for(Chord::key(Key::F)),
            Some(ActionId::Fullscreen)
        );
        assert_eq!(map.chords(ActionId::Mute), &[Chord::key(Key::M)]);
    }

    #[test]
    fn bind_takes_the_chord_from_the_other_action_and_reset_takes_it_back() {
        let mut map = Keymap::default();
        let s = Chord::key(Key::S);
        assert_eq!(map.conflict(s, ActionId::Record), Some(ActionId::Snapshot));
        assert_eq!(map.conflict(s, ActionId::Snapshot), None);
        map.bind(ActionId::Record, s);
        assert_eq!(map.action_for(s), Some(ActionId::Record));
        assert!(map.chords(ActionId::Snapshot).is_empty());
        map.reset(ActionId::Snapshot);
        assert_eq!(map.action_for(s), Some(ActionId::Snapshot));
        assert!(map.chords(ActionId::Record).is_empty());
        map.reset_all();
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn bind_refuses_reserved_chords_but_lets_talk_have_space() {
        let mut map = Keymap::default();
        let before = map.clone();
        for c in [
            Chord::key(Key::Escape),
            Chord::alt(Key::Tab),
            Chord::ctrl(Key::Escape),
            Chord::shift(Key::Escape),
            Chord::ctrl(Key::C),
            Chord::key(Key::Space),
        ] {
            assert!(!map.bind(ActionId::Snapshot, c), "{c}");
        }
        assert_eq!(map, before, "a refused bind changes nothing");
        assert!(map.bind(ActionId::Snapshot, Chord::key(Key::P)));
        assert!(!map.bind(ActionId::Talk, Chord::alt(Key::Tab)));
        map.bind(ActionId::Talk, Chord::key(Key::T));
        assert!(map.bind(ActionId::Talk, Chord::key(Key::Space)));
        assert_eq!(map.action_for(Chord::key(Key::Space)), Some(ActionId::Talk));
    }

    #[test]
    fn a_rebound_shortcut_keeps_the_pins() {
        let saved = ShortcutsConfig {
            pinned: Some(vec!["camera.siren".into(), "camera.future".into()]),
            ..ShortcutsConfig::default()
        };
        let mut map = Keymap::from_config(&saved);
        map.bind(ActionId::Snapshot, Chord::ctrl(Key::S));
        let cfg = map.to_config(&saved);
        assert_eq!(cfg.pinned, saved.pinned);
        assert_eq!(cfg.bindings["camera.snapshot"], vec!["Ctrl+S".to_string()]);
    }

    #[test]
    fn a_rebound_shortcut_keeps_the_single_key_switch() {
        let saved = ShortcutsConfig {
            single_keys_off: true,
            ..ShortcutsConfig::default()
        };
        let mut map = Keymap::from_config(&saved);
        map.bind(ActionId::Snapshot, Chord::ctrl(Key::S));
        assert!(map.to_config(&saved).single_keys_off);
    }

    #[test]
    fn talk_holds_space_by_default_and_a_saved_space_works_for_talk_only() {
        let map = Keymap::default();
        assert_eq!(map.chords(ActionId::Talk), &[Chord::key(Key::Space)]);
        assert!(
            map.to_config(&ShortcutsConfig::default())
                .bindings
                .is_empty()
        );
        let map = Keymap::from_config(&saved(&[
            ("camera.talk", &["T"]),
            ("camera.mute", &["Space"]),
        ]));
        assert_eq!(map.chords(ActionId::Talk), &[Chord::key(Key::T)]);
        assert!(
            map.chords(ActionId::Mute).is_empty(),
            "Space stays reserved"
        );
        assert_eq!(map.action_for(Chord::key(Key::Space)), None);
        let map = Keymap::from_config(&saved(&[("camera.talk", &["Space", "T"])]));
        assert_eq!(
            map.chords(ActionId::Talk),
            &[Chord::key(Key::Space), Chord::key(Key::T)]
        );
    }

    #[test]
    fn a_chord_saved_for_two_actions_is_reported_with_both_ids() {
        let (map, dropped) = Keymap::build(&saved(&[("camera.mute", &["F", "M"])]));
        assert_eq!(dropped, vec![(ActionId::Mute, ActionId::Fullscreen)]);
        assert_eq!(map.chords(ActionId::Mute), &[Chord::key(Key::M)]);
        assert!(Keymap::build(&ShortcutsConfig::default()).1.is_empty());
    }

    #[test]
    fn a_held_key_works_with_extra_modifiers_unless_another_action_owns_that_chord() {
        let map = Keymap::default();
        let up = |m: Modifiers| map.is_held(ActionId::PtzUp, m, |k| k == Key::ArrowUp);
        assert!(up(Modifiers::NONE));
        assert!(up(Modifiers::SHIFT), "Shift+ArrowUp still pans");
        assert!(up(Modifiers::CTRL | Modifiers::ALT));
        assert!(!map.is_held(ActionId::PtzUp, Modifiers::NONE, |k| k == Key::ArrowDown));

        let mut map = Keymap::default();
        map.bind(ActionId::Snapshot, Chord::ctrl(Key::ArrowUp));
        let up = |m: Modifiers| map.is_held(ActionId::PtzUp, m, |k| k == Key::ArrowUp);
        assert!(up(Modifiers::NONE));
        assert!(up(Modifiers::SHIFT));
        assert!(!up(Modifiers::COMMAND), "Ctrl+ArrowUp is Snapshot's");
        assert!(!up(Modifiers::CTRL));
        // The same for Talk: Space holds, Ctrl+Space too, Shift+Space bound elsewhere does not.
        map.bind(ActionId::Mute, Chord::shift(Key::Space));
        assert!(!map.is_held(ActionId::Talk, Modifiers::SHIFT, |k| k == Key::Space));
        assert!(map.is_held(ActionId::Talk, Modifiers::NONE, |k| k == Key::Space));
        assert!(map.is_held(ActionId::Talk, Modifiers::ALT, |k| k == Key::Space));
    }

    #[test]
    fn a_held_chord_needs_its_own_modifiers() {
        let mut map = Keymap::default();
        assert!(map.bind(ActionId::PtzUp, Chord::ctrl(Key::W)));
        let up = |m: Modifiers| map.is_held(ActionId::PtzUp, m, |k| k == Key::W);
        assert!(!up(Modifiers::NONE), "bare W must not pan");
        assert!(!up(Modifiers::SHIFT));
        assert!(up(Modifiers::COMMAND));
        assert!(
            up(Modifiers::CTRL | Modifiers::SHIFT),
            "extra modifiers still pan"
        );

        assert!(map.bind(ActionId::Talk, Chord::alt(Key::T)));
        let talk = |m: Modifiers| map.is_held(ActionId::Talk, m, |k| k == Key::T);
        assert!(!talk(Modifiers::NONE), "bare T must not talk");
        assert!(talk(Modifiers::ALT));
    }
}
