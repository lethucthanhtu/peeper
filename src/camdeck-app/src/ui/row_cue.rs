//! The "Not in grid" cue of a camera row in the list. The name already turns grey, but colour
//! alone says nothing to a screen reader or to someone who cannot tell the greys apart, so the
//! words are written on the row and into its accessible name too.

use eframe::egui;

use super::theme::{self, text};
use crate::i18n;

/// Between the status word and the cue.
const SEPARATOR: &str = " \u{b7} ";

/// The accessible name of a row: the camera, its status, and "Not in grid" when it is on no page.
pub fn accessible_name(name: &str, status: &str, in_grid: bool) -> String {
    if in_grid {
        format!("{name}, {status}")
    } else {
        format!("{name}, {status}, {}", i18n::not_in_grid())
    }
}

/// The second line of a row as drawn: the status word, then the cue when the camera is on no
/// grid page.
pub fn status_line(status: &str, in_grid: bool) -> String {
    if in_grid {
        status.to_owned()
    } else {
        format!("{status}{SEPARATOR}{}", i18n::not_in_grid())
    }
}

/// Paints the second line at `left_center`, cut with an ellipsis at `max_width` so a long
/// translation never runs over the row's edge.
pub fn paint_status(
    painter: &egui::Painter,
    left_center: egui::Pos2,
    status: &str,
    in_grid: bool,
    max_width: f32,
    color: egui::Color32,
) {
    let mut job = egui::text::LayoutJob::single_section(
        status_line(status, in_grid),
        egui::TextFormat::simple(theme::font(text::CAPTION), color),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(0.0));
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(left_center.x, left_center.y - galley.size().y / 2.0),
        galley,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_in_the_grid_reads_as_before() {
        assert_eq!(accessible_name("Front", "Live", true), "Front, Live");
        assert_eq!(status_line("Live", true), "Live");
    }

    #[test]
    fn a_camera_on_no_page_says_so_in_words() {
        let cue = i18n::not_in_grid();
        let name = accessible_name("Front", "Live", false);
        assert!(name.starts_with("Front, Live"), "{name}");
        assert!(name.ends_with(cue), "{name}");
        let line = status_line("Live", false);
        assert!(line.starts_with("Live"), "{line}");
        assert!(line.ends_with(cue), "{line}");
    }
}
