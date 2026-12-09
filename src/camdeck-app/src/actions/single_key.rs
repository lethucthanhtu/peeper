//! Which key chords may fire a shortcut right now (UX-35, owner D8): single-letter shortcuts
//! stay, they are ignored while a text field has the keyboard, and a Settings switch turns them
//! off (WCAG 2.1.4, character key shortcuts).
//!
//! A "single key" is a printable character with no Ctrl or Alt: letters, digits and punctuation,
//! Shift included because Shift only picks the character (`?`, `+`). Not single keys, so the
//! switch leaves them alone: chords with Ctrl or Alt, F-keys, the arrows (PTZ) and Space (Talk),
//! which are not characters a speech or one-handed user hits by accident. The shortcut sheet
//! (`?`) stays on even with the switch off, so the user can always see which shortcuts exist.

use eframe::egui::Key;

use super::{ActionId, Chord};

/// Whether `c` is a printable character with no Ctrl or Alt.
pub fn is_single_key(c: Chord) -> bool {
    !c.ctrl && !c.alt && printable(c.key)
}

/// Letters, digits and punctuation: what a text field would type. Space and the navigation keys
/// are not in it.
fn printable(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        A | B
            | C
            | D
            | E
            | F
            | G
            | H
            | I
            | J
            | K
            | L
            | M
            | N
            | O
            | P
            | Q
            | R
            | S
            | T
            | U
            | V
            | W
            | X
            | Y
            | Z
            | Num0
            | Num1
            | Num2
            | Num3
            | Num4
            | Num5
            | Num6
            | Num7
            | Num8
            | Num9
            | Colon
            | Comma
            | Backslash
            | Slash
            | Pipe
            | Questionmark
            | Exclamationmark
            | OpenBracket
            | CloseBracket
            | OpenCurlyBracket
            | CloseCurlyBracket
            | Backtick
            | Minus
            | Period
            | Plus
            | Equals
            | Semicolon
            | Quote
    )
}

/// Whether chord `c`, bound to action `a`, may fire. Nothing fires while a text field has the
/// keyboard (`typing`); with the single-key switch off (`single_keys_off`) the single-key chords
/// stay quiet, except the shortcut sheet's.
pub fn fires(c: Chord, a: ActionId, typing: bool, single_keys_off: bool) -> bool {
    if typing {
        return false;
    }
    !(single_keys_off && a != ActionId::ShowShortcuts && is_single_key(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_punctuation_are_single_keys() {
        for k in [Key::S, Key::Num1, Key::Period, Key::Questionmark, Key::Plus] {
            assert!(is_single_key(Chord::key(k)), "{k:?}");
        }
    }

    #[test]
    fn modified_chords_and_navigation_keys_are_not() {
        assert!(!is_single_key(Chord::ctrl(Key::K)));
        assert!(!is_single_key(Chord::alt(Key::S)));
        for k in [
            Key::F5,
            Key::ArrowUp,
            Key::Space,
            Key::Escape,
            Key::Enter,
            Key::Home,
        ] {
            assert!(!is_single_key(Chord::key(k)), "{k:?}");
        }
        // Shift only picks the character, so Shift+letter is still a single key.
        assert!(is_single_key(Chord::shift(Key::S)));
    }

    #[test]
    fn nothing_fires_while_typing() {
        for off in [false, true] {
            assert!(!fires(Chord::key(Key::S), ActionId::Snapshot, true, off));
            assert!(!fires(Chord::ctrl(Key::K), ActionId::Search, true, off));
            assert!(!fires(Chord::key(Key::F5), ActionId::Snapshot, true, off));
        }
    }

    #[test]
    fn the_switch_silences_single_keys_only() {
        assert!(fires(Chord::key(Key::S), ActionId::Snapshot, false, false));
        assert!(!fires(Chord::key(Key::S), ActionId::Snapshot, false, true));
        assert!(fires(Chord::ctrl(Key::K), ActionId::Search, false, true));
        assert!(fires(Chord::key(Key::F5), ActionId::Snapshot, false, true));
        assert!(fires(Chord::key(Key::Space), ActionId::Talk, false, true));
    }

    #[test]
    fn the_shortcut_sheet_works_with_the_switch_off() {
        let q = Chord::key(Key::Questionmark);
        assert!(fires(q, ActionId::ShowShortcuts, false, true));
        assert!(!fires(q, ActionId::ShowShortcuts, true, false));
    }
}
