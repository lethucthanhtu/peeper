//! The live key bindings: the registry's defaults plus the user's overrides from `[shortcuts]`.

use std::collections::BTreeMap;

use camdeck_config::model::ShortcutsConfig;

use super::{ActionId, Chord};

/// Every action's chords, in registry order. One chord belongs to at most one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    chords: BTreeMap<ActionId, Vec<Chord>>,
}

impl Default for Keymap {
    fn default() -> Keymap {
        Keymap {
            chords: ActionId::ALL
                .into_iter()
                .map(|a| (a, a.defaults().to_vec()))
                .collect(),
        }
    }
}

impl Keymap {
    /// Defaults with the saved overrides on top. Unknown ids, unparseable or reserved chords are
    /// skipped. A chord saved for two actions stays with the first one in registry order.
    pub fn from_config(saved: &ShortcutsConfig) -> Keymap {
        let mut map = Keymap::default();
        for (id, texts) in &saved.bindings {
            if let Some(a) = ActionId::from_id(id) {
                let mut list: Vec<Chord> = Vec::new();
                for c in texts.iter().filter_map(|t| Chord::parse(t)) {
                    if !super::is_reserved(c) && !list.contains(&c) {
                        list.push(c);
                    }
                }
                map.chords.insert(a, list);
            }
        }
        // Drop chords a later action shares with an earlier one.
        let mut seen = Vec::new();
        for a in ActionId::ALL {
            let list = map.chords.entry(a).or_default();
            list.retain(|c| !seen.contains(c));
            seen.extend(list.iter().copied());
        }
        map
    }

    /// Only the actions whose chords differ from the defaults; an empty list means unbound.
    pub fn to_config(&self) -> ShortcutsConfig {
        ShortcutsConfig {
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

    /// Makes `c` the only chord of `a`, taking it from any other action.
    pub fn bind(&mut self, a: ActionId, c: Chord) {
        for list in self.chords.values_mut() {
            list.retain(|x| *x != c);
        }
        self.chords.insert(a, vec![c]);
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
        *self = Keymap::default();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::Key;

    use super::*;

    fn saved(pairs: &[(&str, &[&str])]) -> ShortcutsConfig {
        ShortcutsConfig {
            bindings: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
                .collect(),
        }
    }

    #[test]
    fn defaults_save_nothing_and_an_old_config_loads_the_defaults() {
        let map = Keymap::from_config(&ShortcutsConfig::default());
        assert_eq!(map, Keymap::default());
        assert!(map.to_config().bindings.is_empty());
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
        let cfg = map.to_config();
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
}
