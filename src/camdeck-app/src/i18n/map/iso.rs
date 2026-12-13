//! Words for the 3D (isometric) view of the site map: the toggle, the structures, the cameras
//! and the one inside-or-outside question.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

/// A fixed phrase of the 3D view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The toggle's name for a screen reader: "Map view".
    Toggle,
    /// The flat map choice of the toggle.
    Flat,
    /// The 3D choice of the toggle.
    Iso,
    /// Shown in 3D for a map built before walls and heights were found.
    Empty,
    /// A building outline.
    Building,
    /// A standalone wall or fence.
    Wall,
    /// Source of a structure the build found from the camera pictures.
    Detected,
    /// Source of a structure or a fact the owner gave.
    Owner,
    /// Said for a structure whose height nothing bounds.
    HeightUnknown,
    /// Answer: the camera is indoors.
    Inside,
    /// Answer: the camera is outdoors.
    Outside,
    /// Neither the owner nor the build says where the camera is.
    PlaceUnknown,
    /// The legend under the toggle.
    Legend,
    /// Takes back the owner's inside-or-outside answer.
    ClearAnswer,
    /// Source of an inside-or-outside call the app worked out itself.
    Estimated,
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
        Word::Toggle => "Map view",
        Word::Flat => "Flat",
        Word::Iso => "3D",
        Word::Empty => "This map has no walls or heights yet. Build the map again to see it in 3D.",
        Word::Building => "Building",
        Word::Wall => "Wall",
        Word::Detected => "found by the cameras",
        Word::Owner => "set by you",
        Word::HeightUnknown => "height unknown",
        Word::Inside => "Inside",
        Word::Outside => "Outside",
        Word::PlaceUnknown => "inside or outside not known",
        Word::Legend => {
            "Blue = found by the cameras. Grey = set by you. Solid block = sure height. Dashed outline = could be taller. Striped ground = no camera sees it."
        }
        Word::ClearAnswer => "Clear answer",
        Word::Estimated => "estimated by the app",
    }
}

fn vi(word: Word) -> &'static str {
    match word {
        Word::Toggle => "Kiểu bản đồ",
        Word::Flat => "Phẳng",
        Word::Iso => "3D",
        Word::Empty => "Bản đồ này chưa có tường và độ cao. Hãy tạo lại bản đồ để xem dạng 3D.",
        Word::Building => "Nhà",
        Word::Wall => "Tường",
        Word::Detected => "do camera tìm ra",
        Word::Owner => "do bạn đặt",
        Word::HeightUnknown => "chưa rõ độ cao",
        Word::Inside => "Trong nhà",
        Word::Outside => "Ngoài trời",
        Word::PlaceUnknown => "chưa rõ trong hay ngoài",
        Word::Legend => {
            "Xanh = do camera tìm ra. Xám = do bạn đặt. Khối đặc = độ cao chắc chắn. Viền nét đứt = có thể cao hơn. Nền kẻ sọc = không camera nào thấy."
        }
        Word::ClearAnswer => "Xoá câu trả lời",
        Word::Estimated => "ứng dụng ước đoán",
    }
}

/// How high a structure is: "2.5 to 4 m high", "at least 2.5 m high", "could be up to 4 m high". The
/// numbers come already formatted.
pub fn height(min: Option<&str>, max: Option<&str>) -> String {
    height_in(current(), min, max)
}

/// Same as [`height`], in a chosen language.
pub fn height_in(lang: Lang, min: Option<&str>, max: Option<&str>) -> String {
    match (lang, min, max) {
        (_, None, None) => t_in(lang, Word::HeightUnknown).to_owned(),
        (Lang::En, Some(a), Some(b)) if a == b => format!("{a} m high"),
        (Lang::En, Some(a), Some(b)) => format!("{a} to {b} m high"),
        (Lang::En, Some(a), None) => format!("at least {a} m high"),
        (Lang::En, None, Some(b)) => format!("could be up to {b} m high"),
        (Lang::Vi, Some(a), Some(b)) if a == b => format!("cao {a} m"),
        (Lang::Vi, Some(a), Some(b)) => format!("cao {a} đến {b} m"),
        (Lang::Vi, Some(a), None) => format!("cao ít nhất {a} m"),
        (Lang::Vi, None, Some(b)) => format!("có thể cao tối đa {b} m"),
    }
}

/// "Gate, 3 m above ground, tilted 30° down": where a camera sits in the 3D view.
pub fn camera(name: &str, height: &str, tilt: &str) -> String {
    camera_in(current(), name, height, tilt)
}

/// Same as [`camera`], in a chosen language.
pub fn camera_in(lang: Lang, name: &str, height: &str, tilt: &str) -> String {
    match lang {
        Lang::En => format!("{name}, {height} m above ground, tilted {tilt}° down"),
        Lang::Vi => format!("{name}, cao {height} m so với mặt đất, nghiêng xuống {tilt}°"),
    }
}

/// "Is Gate inside or outside?": the one question the 3D view asks.
pub fn question(camera: &str) -> String {
    question_in(current(), camera)
}

/// Same as [`question`], in a chosen language.
pub fn question_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Is {camera} inside or outside?"),
        Lang::Vi => format!("{camera} ở trong nhà hay ngoài trời?"),
    }
}

/// "Gate: you said inside.": the owner's answer, shown with a way to change it. `place` is
/// [`Word::Inside`] or [`Word::Outside`].
pub fn answered(camera: &str, place: Word) -> String {
    answered_in(current(), camera, place)
}

/// Same as [`answered`], in a chosen language.
pub fn answered_in(lang: Lang, camera: &str, place: Word) -> String {
    let place = t_in(lang, place).to_lowercase();
    match lang {
        Lang::En => format!("{camera}: you said {place}."),
        Lang::Vi => format!("{camera}: bạn đã chọn {place}."),
    }
}

/// "Gate: the app estimates outside. Correct it if it is wrong.": the app's own call, shown with
/// a way to correct it. `place` is [`Word::Inside`] or [`Word::Outside`].
pub fn estimated(camera: &str, place: Word) -> String {
    estimated_in(current(), camera, place)
}

/// Same as [`estimated`], in a chosen language.
pub fn estimated_in(lang: Lang, camera: &str, place: Word) -> String {
    let place = t_in(lang, place).to_lowercase();
    match lang {
        Lang::En => format!("{camera}: the app estimates {place}. Correct it if it is wrong."),
        Lang::Vi => format!("{camera}: ứng dụng đoán {place}. Hãy sửa nếu chưa đúng."),
    }
}

/// "3D map. Buildings: 1. Walls: 1. Cameras: Gate, Yard.": the canvas name for a screen reader.
pub fn canvas(buildings: usize, walls: usize, cameras: &str) -> String {
    canvas_in(current(), buildings, walls, cameras)
}

/// Same as [`canvas`], in a chosen language.
pub fn canvas_in(lang: Lang, buildings: usize, walls: usize, cameras: &str) -> String {
    match lang {
        Lang::En => {
            format!("3D map. Buildings: {buildings}. Walls: {walls}. Cameras: {cameras}.")
        }
        Lang::Vi => format!("Bản đồ 3D. Nhà: {buildings}. Tường: {walls}. Camera: {cameras}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Word; 15] = [
        Word::Toggle,
        Word::Flat,
        Word::Iso,
        Word::Empty,
        Word::Building,
        Word::Wall,
        Word::Detected,
        Word::Owner,
        Word::HeightUnknown,
        Word::Inside,
        Word::Outside,
        Word::PlaceUnknown,
        Word::Legend,
        Word::ClearAnswer,
        Word::Estimated,
    ];

    #[test]
    fn every_word_is_said_in_both_languages() {
        for word in ALL {
            assert!(!t_in(Lang::En, word).is_empty(), "{word:?}");
            assert!(!t_in(Lang::Vi, word).is_empty(), "{word:?}");
        }
        assert_eq!(t_in(Lang::En, Word::Detected), "found by the cameras");
        assert_eq!(t_in(Lang::Vi, Word::Owner), "do bạn đặt");
    }

    #[test]
    fn heights_read_as_a_range() {
        assert_eq!(
            height_in(Lang::En, Some("2.5"), Some("4")),
            "2.5 to 4 m high"
        );
        assert_eq!(height_in(Lang::En, Some("3"), Some("3")), "3 m high");
        assert_eq!(height_in(Lang::En, Some("2"), None), "at least 2 m high");
        assert_eq!(
            height_in(Lang::En, None, Some("4")),
            "could be up to 4 m high"
        );
        assert_eq!(
            height_in(Lang::Vi, None, Some("4")),
            "có thể cao tối đa 4 m"
        );
        assert_eq!(height_in(Lang::En, None, None), "height unknown");
        assert_eq!(height_in(Lang::Vi, None, None), "chưa rõ độ cao");
    }

    #[test]
    fn the_question_and_the_camera_read_in_both_languages() {
        assert_eq!(question_in(Lang::En, "Gate"), "Is Gate inside or outside?");
        assert_eq!(
            question_in(Lang::Vi, "Gate"),
            "Gate ở trong nhà hay ngoài trời?"
        );
        assert_eq!(
            camera_in(Lang::En, "Gate", "3", "30"),
            "Gate, 3 m above ground, tilted 30° down"
        );
        assert_eq!(
            camera_in(Lang::Vi, "Gate", "3", "30"),
            "Gate, cao 3 m so với mặt đất, nghiêng xuống 30°"
        );
        assert_eq!(
            answered_in(Lang::En, "Gate", Word::Inside),
            "Gate: you said inside."
        );
        assert_eq!(
            answered_in(Lang::Vi, "Gate", Word::Outside),
            "Gate: bạn đã chọn ngoài trời."
        );
        assert_eq!(
            estimated_in(Lang::En, "Gate", Word::Outside),
            "Gate: the app estimates outside. Correct it if it is wrong."
        );
        assert_eq!(
            estimated_in(Lang::Vi, "Gate", Word::Inside),
            "Gate: ứng dụng đoán trong nhà. Hãy sửa nếu chưa đúng."
        );
        assert_eq!(
            canvas_in(Lang::En, 1, 2, "Gate"),
            "3D map. Buildings: 1. Walls: 2. Cameras: Gate."
        );
    }
}
