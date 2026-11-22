//! Process and tile metrics.
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

/// Per-tile counters shared by the RTSP pump, the decode thread and the UI.
#[derive(Default, Debug)]
pub struct TileStats {
    pub aus_received: AtomicU64,
    pub aus_skipped: AtomicU64,
    pub frames_decoded: AtomicU64,
    pub frames_dropped_slot: AtomicU64,
    pub frames_dropped_nobuf: AtomicU64,
    pub decode_errors: AtomicU64,
    pub copy_nanos: AtomicU64,
    pub first_frame_at: OnceLock<Instant>,
}
