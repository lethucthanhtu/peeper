//! Words for the rebuilt 2D Map screen (`ui/map/view`).
//!
//! Kept out of the big per-language tables, which may not grow. Each lane of the rebuild appends
//! its words in its own section below, named after the part of the screen (`title`, `scan_*`,
//! `err_*`, ...); one spelling of each word ("Hủy", never "Huỷ").

use crate::i18n::{Lang, current};

// Lane A: header, toolbar, zone strip, empty / scanning / failed cards.

words!(
    /// The screen title in the header.
    title,
    title_in,
    "2D map",
    "Bản đồ 2D"
);

words!(
    /// The muted line beside the title: the map has no real-world origin.
    subtitle,
    subtitle_in,
    "Relative coordinates",
    "Tọa độ tương đối"
);

words!(
    /// The toolbar button that builds the map again from the cameras.
    rescan,
    rescan_in,
    "Re-scan",
    "Quét lại"
);

/// One area chip: "Yard · 2 cameras".
pub fn zone_chip(name: &str, count: usize) -> String {
    format!("{name} · {}", crate::i18n::areas_camera_count(count))
}

words!(
    /// The heading over the empty canvas.
    empty_title,
    empty_title_in,
    "No camera on the map yet",
    "Chưa có camera nào trên bản đồ"
);

words!(
    /// What the scan reads, under the headline of the empty map.
    empty_body,
    empty_body_in,
    "Peeper reads pictures from your cameras to guess their position and heading. While the map is open, turning (PTZ) cameras may turn by themselves for a while.",
    "Peeper quét ảnh từ các camera để đoán vị trí và hướng nhìn. Khi bản đồ đang mở, camera xoay (PTZ) có thể tự xoay một lúc."
);

words!(
    /// The panel card on the empty map: how the build works.
    how_title,
    how_title_in,
    "How the map is built",
    "Cách dựng bản đồ"
);

words!(
    /// A line of the "How the map is built" card.
    how_auto,
    how_auto_in,
    "Starts by itself when a camera is live",
    "Tự bắt đầu khi có camera đang phát"
);

words!(
    /// A line of the "How the map is built" card.
    how_local,
    how_local_in,
    "Pictures stay on this PC",
    "Ảnh chụp ở lại máy này"
);

words!(
    /// The title of the scanning card.
    scan_title,
    scan_title_in,
    "Scanning",
    "Đang quét"
);

/// How many cameras the scan has looked at: "3 of 7 cameras".
pub fn scan_count(done: usize, of: usize) -> String {
    scan_count_in(current(), done, of)
}

/// Same as [`scan_count`], in a chosen language.
pub fn scan_count_in(lang: Lang, done: usize, of: usize) -> String {
    match lang {
        Lang::En => format!("{done} of {of} cameras"),
        Lang::Vi => format!("{done}/{of} camera"),
    }
}

/// The scan progress bar for a screen reader: "Scan progress, 3 of 7 cameras".
pub fn scan_bar_a11y(done: usize, of: usize) -> String {
    match current() {
        Lang::En => format!("Scan progress, {}", scan_count_in(Lang::En, done, of)),
        Lang::Vi => format!("Tiến độ quét, {}", scan_count_in(Lang::Vi, done, of)),
    }
}

words!(
    /// The muted line on the canvas while the scan runs.
    scan_canvas,
    scan_canvas_in,
    "The map appears when the scan is done.",
    "Bản đồ hiện ra khi quét xong."
);

words!(
    /// The button that stops a running scan.
    scan_stop,
    scan_stop_in,
    "Stop scan",
    "Dừng quét"
);

words!(
    /// The banner over the canvas when a scan stopped with no map.
    err_scan_stopped,
    err_scan_stopped_in,
    "Scan stopped: the map could not be built. Try again in a moment.",
    "Quét dừng: chưa dựng được bản đồ. Hãy thử lại sau ít phút."
);

words!(
    /// The button in the failure banner that starts the scan again.
    err_retry,
    err_retry_in,
    "Retry",
    "Thử lại"
);

words!(
    /// The title of the panel card after a failed scan.
    failed_title,
    failed_title_in,
    "Scan interrupted",
    "Quét bị gián đoạn"
);

words!(
    /// The body of the "Scan interrupted" card.
    failed_body,
    failed_body_in,
    "This scan made no map yet.",
    "Lần quét này chưa tạo được bản đồ."
);

words!(
    /// The title of the panel card that tells what the last scan did.
    what_happened,
    what_happened_in,
    "What happened",
    "Chuyện gì đã xảy ra"
);

words!(
    /// Under [`what_happened`] when a failed scan left no count of its cameras.
    no_result,
    no_result_in,
    "No camera was placed on the map. Peeper has no details about each camera from this scan.",
    "Chưa có camera nào được đặt lên bản đồ. Peeper không có chi tiết về từng camera trong lần quét này."
);

// Lanes B, C and D: append your words below, in your own section.

// Slice S1b: the toolbar action that wipes what the map learned about walking paths.

words!(
    /// The toolbar button that deletes the learned walking paths.
    forget,
    forget_in,
    "Forget learned paths",
    "Quên các lối đi đã học"
);

words!(
    /// The hover text of the "Forget learned paths" button.
    forget_tip,
    forget_tip_in,
    "Delete what the map learned about how people walk between cameras",
    "Xóa những gì bản đồ đã học về cách mọi người đi giữa các camera"
);

words!(
    /// The question the "Forget learned paths" button asks in place, read out when it opens. It
    /// stays short: it shares the 44 px header row with the other actions.
    forget_ask,
    forget_ask_in,
    "Delete what the map learned?",
    "Xóa những gì bản đồ đã học?"
);

words!(
    /// The confirm button that answers [`forget_ask`].
    forget_yes,
    forget_yes_in,
    "Forget",
    "Quên"
);
