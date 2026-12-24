//! Words of the 2D map for what a PTZ camera can turn over, and for a scan that runs over a map
//! already there.

use crate::i18n::{Lang, current};

words!(
    /// Legend: the hatched wedge of a PTZ camera.
    sweep_range,
    sweep_range_in,
    "PTZ sweep range",
    "Phạm vi xoay (PTZ)"
);
words!(
    /// Fact row of a PTZ camera: how far it turns.
    turning_range,
    turning_range_in,
    "Turning range",
    "Phạm vi xoay"
);
words!(
    /// The value of that row when no scan measured it well enough.
    range_unknown,
    range_unknown_in,
    "unknown",
    "chưa rõ"
);
words!(
    /// Why the range is shown.
    why_range,
    why_range_in,
    "What the camera saw while it turned in the last scan, edge to edge.",
    "Vùng camera nhìn thấy khi xoay trong lần quét gần nhất, từ mép này sang mép kia."
);
words!(
    /// Why the range is unknown.
    why_range_unknown,
    why_range_unknown_in,
    "No scan has measured it well enough to draw.",
    "Chưa có lần quét nào đo đủ rõ để vẽ."
);
words!(
    /// Said after the name of a camera that can turn.
    spoken_ptz,
    spoken_ptz_in,
    ", PTZ",
    ", PTZ"
);
words!(
    /// While a scan runs over a saved map.
    kept_while_scanning,
    kept_while_scanning_in,
    "The saved map stays until the new one is ready. It cannot be changed during the scan.",
    "Bản đồ đã lưu vẫn hiện đến khi có bản đồ mới. Không sửa được trong lúc quét."
);
words!(
    /// "Scan interrupted" over a saved map.
    kept_after_failure,
    kept_after_failure_in,
    "This scan made no new map. The map shown is the last saved one.",
    "Lần quét này không tạo được bản đồ mới. Bản đồ đang hiện là bản đã lưu gần nhất."
);

/// "about 180°": the width of a range, `deg` rounded by the caller.
pub fn about(deg: u32) -> String {
    match current() {
        Lang::En => format!("about {deg}°"),
        Lang::Vi => format!("khoảng {deg}°"),
    }
}
