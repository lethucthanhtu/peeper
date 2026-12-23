//! Words for the PTZ panorama scan (ADR-0046).
//!
//! Kept out of the big per-language tables, which may not grow.

use super::{Lang, current};
use crate::state::scan::{PlanError, ScanPhase, StartError};

/// The tag on a notification that came from a camera while it was scanned or just after.
pub fn during_scan() -> &'static str {
    during_scan_in(current())
}

/// Same as [`during_scan`], in a chosen language.
pub fn during_scan_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "During scan",
        Lang::Vi => "Trong lúc quét",
    }
}

mod sweep;
pub use sweep::*;

words!(
    /// The presets popup entry that opens the scan dialog.
    scan_entry,
    scan_entry_in,
    "Scan panorama…",
    "Quét toàn cảnh…"
);
words!(
    /// Hover text of the entry while another camera is being scanned.
    scan_entry_busy,
    scan_entry_busy_in,
    "Another camera is being scanned",
    "Đang quét một camera khác"
);
words!(
    /// Title of the scan dialog.
    scan_title,
    scan_title_in,
    "Scan panorama",
    "Quét toàn cảnh"
);
words!(
    /// Caption of the mode choice.
    scan_mode,
    scan_mode_in,
    "How to scan",
    "Cách quét"
);
words!(
    /// Mode that visits saved positions.
    scan_mode_presets,
    scan_mode_presets_in,
    "Visit saved positions",
    "Đi qua các vị trí đã lưu"
);
words!(
    /// Mode that turns the camera step by step.
    scan_mode_sweep,
    scan_mode_sweep_in,
    "Turn step by step",
    "Xoay từng bước một vòng"
);
words!(
    /// Caption of the home position picker.
    scan_home,
    scan_home_in,
    "Start and finish at",
    "Bắt đầu và kết thúc tại"
);
words!(
    /// Caption of the rows choice of the sweep.
    scan_rows,
    scan_rows_in,
    "Rows",
    "Số hàng"
);
words!(
    /// Caption of the steps to leave out of a sweep.
    scan_skip,
    scan_skip_in,
    "Steps to leave out, for example 3, 4",
    "Bước bỏ qua, ví dụ 3, 4"
);
words!(
    /// Heading of the approval text.
    scan_approval_title,
    scan_approval_title_in,
    "Before the camera moves by itself",
    "Trước khi camera tự quay"
);
words!(
    /// First approval point.
    scan_approval_moves,
    scan_approval_moves_in,
    "The camera will turn on its own and then go back to the position you chose.",
    "Camera sẽ tự quay rồi trở về vị trí bạn đã chọn."
);
words!(
    /// Second approval point: what this app cannot switch off.
    scan_approval_vendor,
    scan_approval_vendor_in,
    "This app cannot turn off the camera maker's own alerts on your phone or its recording to the SD card.",
    "Ứng dụng này không tắt được cảnh báo trên điện thoại của hãng camera và việc ghi vào thẻ nhớ."
);
words!(
    /// Third approval point.
    scan_approval_manual,
    scan_approval_manual_in,
    "If you move the camera yourself, the scan stops.",
    "Nếu bạn tự điều khiển camera, lần quét sẽ dừng."
);
words!(
    /// The button that approves scanning for this session.
    scan_approve,
    scan_approve_in,
    "I understand, allow scanning",
    "Tôi hiểu, cho phép quét"
);
words!(
    /// Shown instead of the approval text once approved.
    scan_approved,
    scan_approved_in,
    "Scanning is allowed until you close the app.",
    "Đã cho phép quét cho đến khi bạn đóng ứng dụng."
);
words!(
    /// The primary button of the dialog.
    scan_start,
    scan_start_in,
    "Start scan",
    "Bắt đầu quét"
);
words!(
    /// The banner on a scanned tile.
    scan_banner,
    scan_banner_in,
    "Scanning: manual controls will cancel",
    "Đang quét: điều khiển tay sẽ dừng lần quét"
);
words!(
    /// The Stop button of the banner.
    scan_stop,
    scan_stop_in,
    "Stop scan",
    "Dừng quét"
);
words!(
    /// Dialog line: the last scan ended well.
    scan_last_done,
    scan_last_done_in,
    "The last scan finished.",
    "Lần quét trước đã xong."
);
words!(
    /// Dialog line: the last scan was stopped.
    scan_last_stopped,
    scan_last_stopped_in,
    "The last scan was stopped before the end.",
    "Lần quét trước đã dừng giữa chừng."
);
words!(
    /// Dialog line: the last scan failed.
    scan_last_failed,
    scan_last_failed_in,
    "The last scan did not work.",
    "Lần quét trước không thành công."
);
words!(
    /// Dialog warning: after the last scan the park command failed, or a picture showed the camera
    /// away from its home position.
    scan_park_failed,
    scan_park_failed_in,
    "The camera may not be back at its home position.",
    "Camera có thể chưa về lại vị trí gốc."
);
words!(
    /// Dialog line: the camera answered the return, but no picture could confirm it.
    scan_park_unchecked,
    scan_park_unchecked_in,
    "The camera answered the return command, but it could not be checked that it is back.",
    "Camera đã nhận lệnh về vị trí gốc, nhưng chưa kiểm tra được là đã về."
);

/// What the scan is doing, in words.
pub fn scan_phase(phase: ScanPhase) -> &'static str {
    scan_phase_in(current(), phase)
}

/// Same as [`scan_phase`], in a chosen language.
pub fn scan_phase_in(lang: Lang, phase: ScanPhase) -> &'static str {
    match (lang, phase) {
        (Lang::En, ScanPhase::Moving) => "Turning the camera",
        (Lang::En, ScanPhase::Capturing) => "Taking a picture",
        (Lang::En, ScanPhase::Saving) => "Saving a picture",
        (Lang::En, ScanPhase::CoolingDown) => "Letting the camera rest",
        (Lang::En, ScanPhase::Parking) => "Going back to the start",
        (Lang::En, ScanPhase::Stitching) => "Joining the pictures",
        (Lang::En, ScanPhase::Checking) => "Checking that the camera is back",
        (Lang::Vi, ScanPhase::Moving) => "Đang xoay camera",
        (Lang::Vi, ScanPhase::Capturing) => "Đang chụp ảnh",
        (Lang::Vi, ScanPhase::Saving) => "Đang lưu ảnh",
        (Lang::Vi, ScanPhase::CoolingDown) => "Đang cho camera nghỉ",
        (Lang::Vi, ScanPhase::Parking) => "Đang quay về vị trí đầu",
        (Lang::Vi, ScanPhase::Stitching) => "Đang ghép ảnh",
        (Lang::Vi, ScanPhase::Checking) => "Đang kiểm tra camera đã về chưa",
    }
}

/// Moves and pictures so far.
pub fn scan_progress(moves: u32, frames: u32) -> String {
    scan_progress_in(current(), moves, frames)
}

/// Same as [`scan_progress`], in a chosen language.
pub fn scan_progress_in(lang: Lang, moves: u32, frames: u32) -> String {
    match lang {
        Lang::En => format!("{moves} moves, {frames} pictures"),
        Lang::Vi => format!("{moves} lần xoay, {frames} ảnh"),
    }
}

/// How far the joining of the pictures is.
pub fn scan_stitch(done: u32, total: u32) -> String {
    scan_stitch_in(current(), done, total)
}

/// Same as [`scan_stitch`], in a chosen language.
pub fn scan_stitch_in(lang: Lang, done: u32, total: u32) -> String {
    match lang {
        Lang::En => format!("Joined {done} of {total}"),
        Lang::Vi => format!("Đã ghép {done}/{total}"),
    }
}

/// Caption of the positions list, with the most that can be ticked.
pub fn scan_stops(max: usize) -> String {
    scan_stops_in(current(), max)
}

/// Same as [`scan_stops`], in a chosen language.
pub fn scan_stops_in(lang: Lang, max: usize) -> String {
    match lang {
        Lang::En => format!("Positions to visit, up to {max}"),
        Lang::Vi => format!("Vị trí cần đi qua, tối đa {max}"),
    }
}

/// Label of one choice of the row count.
pub fn scan_rows_option(rows: u8) -> String {
    scan_rows_option_in(current(), rows)
}

/// Same as [`scan_rows_option`], in a chosen language.
pub fn scan_rows_option_in(lang: Lang, rows: u8) -> String {
    match lang {
        Lang::En if rows == 1 => "1 row".to_owned(),
        Lang::En => format!("{rows} rows"),
        Lang::Vi => format!("{rows} hàng"),
    }
}

/// The live summary of a plan: moves, time, and where the camera parks.
pub fn scan_summary(moves: u32, secs: u32, home: u32) -> String {
    scan_summary_in(current(), moves, secs, home)
}

/// Same as [`scan_summary`], in a chosen language.
pub fn scan_summary_in(lang: Lang, moves: u32, secs: u32, home: u32) -> String {
    match lang {
        Lang::En => {
            format!("{moves} moves, about {secs} s, camera will park at preset {home}")
        }
        Lang::Vi => {
            format!("Camera xoay {moves} lần, mất khoảng {secs} giây, rồi về vị trí {home}")
        }
    }
}

/// Note that the plan holds fewer positions than were ticked.
pub fn scan_truncated(kept: usize) -> String {
    scan_truncated_in(current(), kept)
}

/// Same as [`scan_truncated`], in a chosen language.
pub fn scan_truncated_in(lang: Lang, kept: usize) -> String {
    match lang {
        Lang::En => format!("Too many positions ticked: only {kept} will be visited."),
        Lang::Vi => format!("Đã chọn quá nhiều vị trí: chỉ đi qua {kept} vị trí."),
    }
}

/// Why no plan can be made, in words.
pub fn scan_plan_error(e: &PlanError) -> &'static str {
    scan_plan_error_in(current(), e)
}

/// Same as [`scan_plan_error`], in a chosen language.
pub fn scan_plan_error_in(lang: Lang, e: &PlanError) -> &'static str {
    match (lang, e) {
        (Lang::En, PlanError::NoPresets) => "This camera has no saved positions to start from.",
        (Lang::En, PlanError::HomeMissing) => "Pick the position to start and finish at.",
        (Lang::En, PlanError::StopMissing) => "A ticked position is not on this camera any more.",
        (Lang::En, PlanError::NoStops) => "Tick at least one position.",
        (Lang::En, PlanError::NoContinuous) => "This camera cannot turn step by step.",
        (Lang::En, PlanError::BadRows) => "Choose one or two rows.",
        (Lang::Vi, PlanError::NoPresets) => "Camera này chưa có vị trí nào đã lưu để bắt đầu.",
        (Lang::Vi, PlanError::HomeMissing) => "Hãy chọn vị trí bắt đầu và kết thúc.",
        (Lang::Vi, PlanError::StopMissing) => "Một vị trí đã chọn không còn trên camera này.",
        (Lang::Vi, PlanError::NoStops) => "Hãy chọn ít nhất một vị trí.",
        (Lang::Vi, PlanError::NoContinuous) => "Camera này không xoay từng bước được.",
        (Lang::Vi, PlanError::BadRows) => "Hãy chọn một hoặc hai hàng.",
    }
}

/// Why a start was refused, in words.
pub fn scan_start_error(e: &StartError) -> &'static str {
    scan_start_error_in(current(), e)
}

/// Same as [`scan_start_error`], in a chosen language.
pub fn scan_start_error_in(lang: Lang, e: &StartError) -> &'static str {
    match (lang, e) {
        (Lang::En, StartError::Busy) => "Another scan is running.",
        (Lang::En, StartError::BudgetExhausted) => {
            "The camera has moved enough for now. Try again later."
        }
        (Lang::En, StartError::NotApproved) => "Allow scanning first.",
        (Lang::En, StartError::UnknownCamera) => "This camera is not in the list any more.",
        (Lang::En, StartError::Recording) => "The camera is recording an event.",
        (Lang::En, StartError::Eco) => {
            "Turn Eco mode off first: it stops the picture in the background."
        }
        (Lang::En, StartError::NotLive) => "Wait until the camera's picture is live.",
        (Lang::En, StartError::CannotScan) => "This camera cannot be scanned.",
        (Lang::Vi, StartError::Busy) => "Đang có một lần quét khác.",
        (Lang::Vi, StartError::BudgetExhausted) => "Camera đã xoay khá nhiều. Hãy thử lại sau.",
        (Lang::Vi, StartError::NotApproved) => "Hãy cho phép quét trước.",
        (Lang::Vi, StartError::UnknownCamera) => "Camera này không còn trong danh sách.",
        (Lang::Vi, StartError::Recording) => "Camera đang ghi một sự kiện.",
        (Lang::Vi, StartError::Eco) => "Hãy tắt chế độ Eco trước: nó dừng hình khi chạy nền.",
        (Lang::Vi, StartError::NotLive) => "Hãy đợi đến khi hình của camera hiện trực tiếp.",
        (Lang::Vi, StartError::CannotScan) => "Không thể quét camera này.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every string of the scan UI in one language.
    fn all(lang: Lang) -> Vec<String> {
        let mut out: Vec<String> = [
            during_scan_in(lang),
            scan_entry_in(lang),
            scan_entry_busy_in(lang),
            scan_title_in(lang),
            scan_mode_in(lang),
            scan_mode_presets_in(lang),
            scan_mode_sweep_in(lang),
            scan_home_in(lang),
            scan_rows_in(lang),
            scan_skip_in(lang),
            scan_approval_title_in(lang),
            scan_approval_moves_in(lang),
            scan_approval_vendor_in(lang),
            scan_approval_manual_in(lang),
            scan_approve_in(lang),
            scan_approved_in(lang),
            scan_start_in(lang),
            scan_banner_in(lang),
            scan_stop_in(lang),
            scan_last_done_in(lang),
            scan_last_stopped_in(lang),
            scan_park_failed_in(lang),
            scan_park_unchecked_in(lang),
            scan_last_failed_in(lang),
        ]
        .map(str::to_owned)
        .to_vec();
        for phase in [
            ScanPhase::Moving,
            ScanPhase::Capturing,
            ScanPhase::Saving,
            ScanPhase::CoolingDown,
            ScanPhase::Parking,
            ScanPhase::Stitching,
            ScanPhase::Checking,
        ] {
            out.push(scan_phase_in(lang, phase).to_owned());
        }
        out.push(scan_progress_in(lang, 3, 2));
        out.push(scan_stitch_in(lang, 1, 4));
        out.push(scan_stops_in(lang, 11));
        out.push(scan_rows_option_in(lang, 1));
        out.push(scan_rows_option_in(lang, 2));
        out.push(scan_summary_in(lang, 12, 90, 1));
        out.push(scan_truncated_in(lang, 11));
        for e in [
            PlanError::NoPresets,
            PlanError::HomeMissing,
            PlanError::StopMissing,
            PlanError::NoStops,
            PlanError::NoContinuous,
            PlanError::BadRows,
        ] {
            out.push(scan_plan_error_in(lang, &e).to_owned());
        }
        for e in [
            StartError::Busy,
            StartError::BudgetExhausted,
            StartError::NotApproved,
            StartError::UnknownCamera,
            StartError::Recording,
            StartError::Eco,
            StartError::NotLive,
            StartError::CannotScan,
        ] {
            out.push(scan_start_error_in(lang, &e).to_owned());
        }
        out
    }

    #[test]
    fn both_languages_tag_an_alarm_during_a_scan() {
        assert_eq!(during_scan_in(Lang::En), "During scan");
        assert_eq!(during_scan_in(Lang::Vi), "Trong lúc quét");
    }

    #[test]
    fn both_languages_have_every_scan_string() {
        let (en, vi) = (all(Lang::En), all(Lang::Vi));
        assert_eq!(en.len(), vi.len());
        for (e, v) in en.iter().zip(&vi) {
            assert!(!e.trim().is_empty() && !v.trim().is_empty(), "{e} / {v}");
            assert_ne!(e, v, "the Vietnamese is still the English: {e}");
        }
    }

    #[test]
    fn the_numbers_reach_the_formatted_lines() {
        let line = scan_summary_in(Lang::En, 12, 90, 1);
        assert_eq!(line, "12 moves, about 90 s, camera will park at preset 1");
        assert!(scan_summary_in(Lang::Vi, 12, 90, 3).contains("12"));
        assert!(scan_stitch_in(Lang::Vi, 2, 5).contains("2/5"));
    }
}
