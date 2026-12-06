//! A key with its modifiers, saved as text such as `Ctrl+Shift+S`.

use std::fmt;

use eframe::egui::{Key, Modifiers};

/// One keyboard chord. Only Ctrl, Shift and Alt count; on Windows `Ctrl` is egui's `command`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    pub const fn key(key: Key) -> Chord {
        Chord {
            ctrl: false,
            shift: false,
            alt: false,
            key,
        }
    }

    pub const fn ctrl(key: Key) -> Chord {
        Chord {
            ctrl: true,
            shift: false,
            alt: false,
            key,
        }
    }

    pub const fn shift(key: Key) -> Chord {
        Chord {
            ctrl: false,
            shift: true,
            alt: false,
            key,
        }
    }

    pub const fn alt(key: Key) -> Chord {
        Chord {
            ctrl: false,
            shift: false,
            alt: true,
            key,
        }
    }

    /// The chord of a key event.
    pub fn from_event(key: Key, m: Modifiers) -> Chord {
        Chord {
            ctrl: m.ctrl || m.command,
            shift: m.shift && !shift_typed(key),
            alt: m.alt,
            key,
        }
    }

    pub fn modifiers(self) -> Modifiers {
        let mut m = Modifiers::NONE;
        if self.ctrl {
            m = m | Modifiers::COMMAND;
        }
        if self.shift {
            m = m | Modifiers::SHIFT;
        }
        if self.alt {
            m = m | Modifiers::ALT;
        }
        m
    }

    /// The modifiers held now are exactly this chord's.
    pub fn mods_match(self, m: Modifiers) -> bool {
        if shift_typed(self.key) {
            m.alt == self.alt && m.matches_logically(self.modifiers())
        } else {
            m.matches_exact(self.modifiers())
        }
    }

    /// Parses `Ctrl+Shift+S`. Modifier names are case-insensitive; the key uses
    /// [`egui::Key::from_name`].
    pub fn parse(s: &str) -> Option<Chord> {
        let s = s.trim();
        let (mods, key) = match s.rsplit_once('+') {
            // A bare "+" or a trailing "+" (as in "Ctrl++") names the Plus key.
            Some(("", "")) => ("", "+"),
            Some((head, "")) => (head.strip_suffix('+')?, "+"),
            Some((head, key)) => (head, key),
            None => ("", s),
        };
        let mut c = Chord::key(Key::from_name(key.trim())?);
        for m in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            let flag = match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" => &mut c.ctrl,
                "shift" => &mut c.shift,
                "alt" => &mut c.alt,
                _ => return None,
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
        Some(c)
    }

    /// The text on a keycap: `Ctrl+,` rather than `Ctrl+Comma`.
    pub fn label(self) -> String {
        let mut out = self.prefix();
        out.push_str(match self.key {
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::Minus => "-",
            k => k.symbol_or_name(),
        });
        out
    }

    fn prefix(self) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if on {
                out.push_str(name);
            }
        }
        out
    }
}

/// Symbols most layouts type with Shift (`+` is Shift+= on a US keyboard). Shift is part of the
/// key there, not a modifier of the chord.
fn shift_typed(key: Key) -> bool {
    matches!(
        key,
        Key::Plus
            | Key::Colon
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::Pipe
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
    )
}

/// The saved form: `Ctrl+Shift+Comma`.
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.prefix(), self.key.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_parse_round_trip() {
        let all = [
            Chord::key(Key::S),
            Chord::ctrl(Key::Comma),
            Chord::key(Key::Period),
            Chord::key(Key::Num1),
            Chord::key(Key::ArrowUp),
            Chord::key(Key::Plus),
            Chord::key(Key::Equals),
            Chord::key(Key::Minus),
            Chord::ctrl(Key::E),
            Chord {
                ctrl: true,
                shift: true,
                alt: true,
                key: Key::F5,
            },
        ];
        for c in all {
            let text = c.to_string();
            assert_eq!(Chord::parse(&text), Some(c), "{text}");
        }
        assert_eq!(Chord::ctrl(Key::Comma).to_string(), "Ctrl+Comma");
        assert_eq!(Chord::ctrl(Key::Comma).label(), "Ctrl+,");
        assert_eq!(Chord::key(Key::ArrowLeft).label(), "←");
    }

    #[test]
    fn parse_is_lenient_about_case_and_symbols() {
        assert_eq!(
            Chord::parse("ctrl + Shift + S"),
            Some(Chord {
                ctrl: true,
                shift: true,
                alt: false,
                key: Key::S
            })
        );
        assert_eq!(Chord::parse("Ctrl+,"), Some(Chord::ctrl(Key::Comma)));
        assert_eq!(Chord::parse("+"), Some(Chord::key(Key::Plus)));
        assert_eq!(Chord::parse("Ctrl++"), Some(Chord::ctrl(Key::Plus)));
    }

    #[test]
    fn parse_rejects_bad_text() {
        for bad in ["", "Ctrl+", "Hyper+S", "Ctrl+Ctrl+S", "Turbo", "Ctrl+Turbo"] {
            assert_eq!(Chord::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let s = Chord::key(Key::S);
        assert!(s.mods_match(Modifiers::NONE));
        assert!(!s.mods_match(Modifiers::SHIFT));
        assert!(!s.mods_match(Modifiers::COMMAND));
        assert!(Chord::ctrl(Key::E).mods_match(Modifiers::COMMAND));
        assert_eq!(
            Chord::from_event(Key::E, Modifiers::COMMAND),
            Chord::ctrl(Key::E)
        );
        // `+` needs Shift on most layouts; the chord is still plain `+`.
        assert_eq!(
            Chord::from_event(Key::Plus, Modifiers::SHIFT),
            Chord::key(Key::Plus)
        );
        assert!(Chord::key(Key::Plus).mods_match(Modifiers::SHIFT));
        assert!(!Chord::key(Key::Plus).mods_match(Modifiers::COMMAND));
    }
}
