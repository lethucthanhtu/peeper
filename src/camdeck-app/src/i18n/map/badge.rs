//! Words for the confidence badges on the site map (ADR-0078 S1): where each badge comes from,
//! why it says what it says, the Confirm and Change chips, and the tray of cameras that are not
//! on the map yet.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

/// How sure the map is of the owner's word, in percent: the one source for every text that says it.
/// The map file keeps no number for it, because an owner's fact is taken as it is.
pub const OWNER_PERCENT: u32 = 100;

/// A fixed phrase of the badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// Source: the app worked it out.
    Auto,
    /// Source: the owner set it.
    Owner,
    /// Source: a built-in value, not measured.
    Default,
    /// Neither the owner nor the app can say inside or outside.
    Unsure,
    /// The name of the position row of the editor.
    Position,
    /// The name of the inside-or-outside row of the editor.
    Place,
    /// The chip that keeps what is shown as the owner's own value.
    Confirm,
    /// The chip that changes it.
    Change,
    /// Why: the owner placed the camera.
    WhyOwnerPosition,
    /// Why: the camera the map is measured from.
    WhyOrigin,
    /// Why: the owner said inside or outside.
    WhyOwnerPlace,
    /// Why: the app called inside or outside itself.
    WhyAutoPlace,
    /// Why: nobody can tell inside or outside yet.
    WhyUnsure,
    /// The heading of the tray.
    Tray,
    /// Tray reason: no evidence ties the camera to the others.
    NotLinked,
    /// What a tray entry does when it is opened.
    TrayHint,
}

/// `word` in the app language.
pub fn t(word: Word) -> &'static str {
    t_in(current(), word)
}

/// `word` in a chosen language.
pub fn t_in(lang: Lang, word: Word) -> &'static str {
    match lang {
        Lang::En => en(word),
        Lang::Vi => vi(word),
    }
}

fn en(word: Word) -> &'static str {
    match word {
        Word::Auto => "Auto",
        Word::Owner => "Owner",
        Word::Default => "Default",
        Word::Unsure => "Unsure",
        Word::Position => "Position",
        Word::Place => "Indoor / outdoor",
        Word::Confirm => "Confirm",
        Word::Change => "Change",
        Word::WhyOwnerPosition => "You placed this camera.",
        Word::WhyOrigin => "The map is measured from this camera.",
        Word::WhyOwnerPlace => "You said where this camera is.",
        Word::WhyAutoPlace => "The app worked this out from the camera's place and pictures.",
        Word::WhyUnsure => "The app cannot tell yet. You can say which it is.",
        Word::Tray => "Not on the map yet",
        Word::NotLinked => "Nothing links it to the other cameras yet",
        Word::TrayHint => "Open it to set a known distance to another camera.",
    }
}

fn vi(word: Word) -> &'static str {
    match word {
        Word::Auto => "Tự động",
        Word::Owner => "Chủ nhà",
        Word::Default => "Mặc định",
        Word::Unsure => "Chưa rõ",
        Word::Position => "Vị trí",
        Word::Place => "Trong nhà / ngoài trời",
        Word::Confirm => "Xác nhận",
        Word::Change => "Đổi",
        Word::WhyOwnerPosition => "Bạn đã đặt camera này.",
        Word::WhyOrigin => "Bản đồ được đo từ camera này.",
        Word::WhyOwnerPlace => "Bạn đã cho biết camera này ở đâu.",
        Word::WhyAutoPlace => "Ứng dụng tự suy ra từ vị trí và hình ảnh của camera.",
        Word::WhyUnsure => "Ứng dụng chưa biết. Bạn có thể cho biết.",
        Word::Tray => "Chưa có trên bản đồ",
        Word::NotLinked => "Chưa có gì nối nó với các camera khác",
        Word::TrayHint => "Mở để đặt khoảng cách đã biết tới camera khác.",
    }
}

/// "Fair · Auto": a badge's level and source, both already words.
pub fn badge(level: &str, source: Word) -> String {
    format!("{level} · {}", t(source))
}

/// "Placed by the app from what the cameras saw, within about 3 m.": why an automatic position
/// has its badge. `r` is the 90 % radius, already formatted.
pub fn why_auto(r: &str) -> String {
    why_auto_in(current(), r)
}

/// Same as [`why_auto`], in a chosen language.
pub fn why_auto_in(lang: Lang, r: &str) -> String {
    match lang {
        Lang::En => format!("Placed by the app from what the cameras saw, within about {r} m."),
        Lang::Vi => format!("Ứng dụng đặt theo những gì camera thấy, sai lệch khoảng {r} m."),
    }
}

/// "Too unsure where it is (±6 m)": the tray reason for a camera placed too loosely.
pub fn too_unsure(r: &str) -> String {
    too_unsure_in(current(), r)
}

/// Same as [`too_unsure`], in a chosen language.
pub fn too_unsure_in(lang: Lang, r: &str) -> String {
    match lang {
        Lang::En => format!("Too unsure where it is (±{r} m)"),
        Lang::Vi => format!("Chưa chắc nó ở đâu (±{r} m)"),
    }
}

/// "Confirm position of Gate": the screen-reader name of the position Confirm chip.
pub fn confirm_position(camera: &str) -> String {
    match current() {
        Lang::En => format!("Confirm position of {camera}"),
        Lang::Vi => format!("Xác nhận vị trí của {camera}"),
    }
}

/// "Move Gate on the map": the screen-reader name of the position Change chip.
pub fn change_position(camera: &str) -> String {
    match current() {
        Lang::En => format!("Move {camera} on the map"),
        Lang::Vi => format!("Di chuyển {camera} trên bản đồ"),
    }
}

/// "Confirm Gate is outside": the screen-reader name of the inside-or-outside Confirm chip.
/// `place` is the word of the side, already in the app language.
pub fn confirm_place(camera: &str, place: &str) -> String {
    let place = place.to_lowercase();
    match current() {
        Lang::En => format!("Confirm {camera} is {place}"),
        Lang::Vi => format!("Xác nhận {camera} ở {place}"),
    }
}

/// "Change Gate to inside": the screen-reader name of a chip that sets the side.
pub fn change_place(camera: &str, place: &str) -> String {
    let place = place.to_lowercase();
    match current() {
        Lang::En => format!("Change {camera} to {place}"),
        Lang::Vi => format!("Đổi {camera} sang {place}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Word; 16] = [
        Word::Auto,
        Word::Owner,
        Word::Default,
        Word::Unsure,
        Word::Position,
        Word::Place,
        Word::Confirm,
        Word::Change,
        Word::WhyOwnerPosition,
        Word::WhyOrigin,
        Word::WhyOwnerPlace,
        Word::WhyAutoPlace,
        Word::WhyUnsure,
        Word::Tray,
        Word::NotLinked,
        Word::TrayHint,
    ];

    #[test]
    fn every_word_has_english_and_vietnamese() {
        for word in ALL {
            let (en, vi) = (t_in(Lang::En, word), t_in(Lang::Vi, word));
            assert!(!en.is_empty() && !vi.is_empty(), "{word:?}");
            assert_ne!(en, vi, "{word:?} is not translated");
        }
    }

    #[test]
    fn the_owner_has_one_word() {
        assert_eq!(t_in(Lang::En, Word::Owner), "Owner");
        assert_eq!(t_in(Lang::Vi, Word::Owner), "Chủ nhà");
    }

    #[test]
    fn the_sentences_carry_their_numbers() {
        assert!(why_auto_in(Lang::En, "3").contains("about 3 m"));
        assert!(why_auto_in(Lang::Vi, "3").contains("3 m"));
        assert_eq!(
            too_unsure_in(Lang::En, "6"),
            "Too unsure where it is (±6 m)"
        );
        assert_eq!(too_unsure_in(Lang::Vi, "6"), "Chưa chắc nó ở đâu (±6 m)");
    }
}
