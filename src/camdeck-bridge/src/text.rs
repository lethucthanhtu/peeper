//! Text helpers shared by every place that shows or forwards a name that came from a device, a
//! cloud or a bridge, so they all strip the same set of characters.

/// Characters that are not control characters but show nothing: zero-width, bidi marks,
/// overrides and isolates, invisible operators, the BOM, the "tag" and variation-selector blocks
/// that can hide a whole instruction from a person while a model still reads it, and fillers
/// that draw as blanks (soft hyphen, combining grapheme joiner, Hangul and Braille fillers, Khmer
/// inherent vowels, Mongolian free variation selectors, interlinear annotation marks, musical
/// formatting marks).
///
/// Line and paragraph separators (U+2028/U+2029) are whitespace, not invisible: callers that
/// keep one line fold them into a space like any other whitespace.
#[must_use]
pub fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

#[cfg(test)]
mod tests {
    use super::is_invisible;

    #[test]
    fn every_hidden_character_class_is_invisible() {
        let classes: [(&str, &[char]); 8] = [
            ("zero-width", &['\u{200B}', '\u{200C}', '\u{200D}']),
            ("bidi marks", &['\u{200E}', '\u{200F}', '\u{061C}']),
            (
                "bidi controls",
                &['\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}'],
            ),
            (
                "word joiner",
                &['\u{2060}', '\u{2064}', '\u{206A}', '\u{206F}'],
            ),
            ("BOM", &['\u{FEFF}']),
            ("soft hyphen", &['\u{00AD}']),
            ("tags", &['\u{E0000}', '\u{E0041}', '\u{E007F}']),
            (
                "selectors",
                &['\u{FE00}', '\u{FE0F}', '\u{E0100}', '\u{E01EF}'],
            ),
        ];
        for (class, chars) in classes {
            for &c in chars {
                let code = u32::from(c);
                assert!(is_invisible(c), "{class}: U+{code:04X} should be invisible");
            }
        }
    }

    #[test]
    fn visible_text_and_plain_whitespace_are_not_invisible() {
        for c in ['a', 'ạ', '中', ' ', '-', '\u{2028}', '\u{2029}', '\u{2065}'] {
            let code = u32::from(c);
            assert!(!is_invisible(c), "U+{code:04X} should not be invisible");
        }
    }
}
