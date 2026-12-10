//! The result line of a build, in English. Counts only.

use camdeck_sitemap::build::Summary;

use super::line;
use crate::i18n;

fn summary(placed: usize, night: usize, no_picture: usize, no_ground: usize) -> Summary {
    Summary {
        placed,
        night,
        no_picture,
        no_ground,
        ..Summary::default()
    }
}

#[test]
fn every_way_a_camera_can_end_is_named() {
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(
        line(&summary(2, 3, 1, 1)),
        "Placed 2 of 7 cameras. 3 had night pictures, 1 gave no picture, 1 did not show enough ground."
    );
}

#[test]
fn a_full_build_says_only_how_many_were_placed() {
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(line(&summary(4, 0, 0, 0)), "Placed 4 of 4 cameras.");
}

#[test]
fn one_camera_is_not_called_cameras() {
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(
        line(&summary(0, 1, 0, 0)),
        "Placed 0 of 1 camera. 1 had night pictures."
    );
}

#[test]
fn vietnamese_has_its_own_words() {
    i18n::set_lang(i18n::Lang::Vi);
    let text = line(&summary(1, 1, 0, 0));
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(text, "Đã đặt 1/2 camera. 1 camera có ảnh ban đêm.");
}

fn with_offline(mut s: Summary, offline: usize) -> Summary {
    s.offline = offline;
    s
}

#[test]
fn an_offline_camera_is_said_to_be_skipped() {
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(
        line(&with_offline(summary(2, 0, 0, 0), 1)),
        "Placed 2 of 3 cameras. 1 was offline and was skipped."
    );
}

#[test]
fn several_offline_cameras_use_the_plural() {
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(
        line(&with_offline(summary(2, 0, 1, 0), 3)),
        "Placed 2 of 6 cameras. 3 were offline and were skipped, 1 gave no picture."
    );
}

#[test]
fn vietnamese_says_offline_cameras_were_skipped() {
    i18n::set_lang(i18n::Lang::Vi);
    let text = line(&with_offline(summary(1, 0, 0, 0), 2));
    i18n::set_lang(i18n::Lang::En);
    assert_eq!(
        text,
        "Đã đặt 1/3 camera. 2 camera ngoại tuyến nên bị bỏ qua."
    );
}
