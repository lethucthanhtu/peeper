//! The resolution chip of a tile (UX-28).
//!
//! The decoder hands the tile a picture scaled to what the tile shows, so its size says
//! nothing about the stream (a "121p" chip on a 1080p camera). The chip names the stream's own
//! size from the camera's capabilities, and is hidden while that size is unknown.

use camdeck_core::caps::{Capabilities, StreamId, StreamInfo};

/// `1080p` for 1080 lines, `2K` from 1440, `4K` from 2160.
pub fn lines_label(lines: u32) -> String {
    if lines >= 2160 {
        "4K".to_owned()
    } else if lines >= 1440 {
        "2K".to_owned()
    } else {
        format!("{lines}p")
    }
}

/// The lines of one stream: the short side when both sides are known (a portrait camera is
/// named by its width, like a landscape one by its height), else the reported height.
fn lines_of(info: &StreamInfo) -> Option<u32> {
    let lines = match (info.width, info.height) {
        (Some(w), Some(h)) => w.min(h),
        (None, Some(h)) => h,
        _ => return None,
    };
    (lines > 1).then_some(lines)
}

/// The chip text for the stream `stream` of a camera, or `None` when its size is unknown.
pub fn stream_label(caps: Option<&Capabilities>, stream: &StreamId) -> Option<String> {
    let live = caps?.live.as_ref()?;
    let info = live.streams.iter().find(|s| &s.id == stream)?;
    lines_of(info).map(lines_label)
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::LiveCaps;

    use super::*;

    fn caps(streams: Vec<StreamInfo>) -> Capabilities {
        Capabilities {
            live: Some(LiveCaps { streams }),
            ..Capabilities::default()
        }
    }

    fn info(id: StreamId, w: Option<u32>, h: Option<u32>) -> StreamInfo {
        StreamInfo {
            id,
            codec: None,
            width: w,
            height: h,
        }
    }

    #[test]
    fn lines_are_named_like_the_cameras_name_them() {
        assert_eq!(lines_label(720), "720p");
        assert_eq!(lines_label(1080), "1080p");
        assert_eq!(lines_label(1440), "2K");
        assert_eq!(lines_label(2160), "4K");
    }

    #[test]
    fn the_chip_shows_the_stream_size_not_the_render_size() {
        let c = caps(vec![info(StreamId::Main, Some(1920), Some(1080))]);
        assert_eq!(
            stream_label(Some(&c), &StreamId::Main).as_deref(),
            Some("1080p")
        );
    }

    #[test]
    fn the_chip_follows_the_stream_the_tile_plays() {
        let c = caps(vec![
            info(StreamId::Main, Some(2560), Some(1440)),
            info(StreamId::Sub, Some(640), Some(360)),
        ]);
        assert_eq!(
            stream_label(Some(&c), &StreamId::Sub).as_deref(),
            Some("360p")
        );
        assert_eq!(
            stream_label(Some(&c), &StreamId::Main).as_deref(),
            Some("2K")
        );
    }

    #[test]
    fn a_height_alone_is_enough() {
        let c = caps(vec![info(StreamId::Main, None, Some(720))]);
        assert_eq!(
            stream_label(Some(&c), &StreamId::Main).as_deref(),
            Some("720p")
        );
    }

    #[test]
    fn an_unknown_size_hides_the_chip() {
        assert_eq!(stream_label(None, &StreamId::Main), None);
        assert_eq!(
            stream_label(Some(&Capabilities::default()), &StreamId::Main),
            None
        );
        let none = caps(vec![info(StreamId::Main, None, None)]);
        assert_eq!(stream_label(Some(&none), &StreamId::Main), None);
        let width_only = caps(vec![info(StreamId::Main, Some(1920), None)]);
        assert_eq!(stream_label(Some(&width_only), &StreamId::Main), None);
        let other_stream = caps(vec![info(StreamId::Sub, Some(640), Some(360))]);
        assert_eq!(stream_label(Some(&other_stream), &StreamId::Main), None);
        let zero = caps(vec![info(StreamId::Main, Some(0), Some(0))]);
        assert_eq!(stream_label(Some(&zero), &StreamId::Main), None);
    }
}
