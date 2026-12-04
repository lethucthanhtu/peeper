//! Contract Records and Enums exposed over UniFFI.

use crate::tile::TileState;

/// Source of the camera.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraSource {
    Lan,
    Ezviz,
    Imou,
}

/// H.264 or H.265.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
}

/// Sub or Main stream.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveQuality {
    Sub,
    Main,
}

/// Why a live stream ended (mapped from bridge StreamEndReason / media layer).
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamEnd {
    Stopped,
    Offline,
    AuthFailed,
    Unsupported,
    Error,
}

/// Video stream parameters sent to the shell's decoder before the first access unit.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    /// H.264: [SPS, PPS]; H.265: [VPS, SPS, PPS]. Raw NAL units, no start codes.
    pub parameter_sets: Vec<Vec<u8>>,
}

/// One access unit (frame + metadata). Annex B (00 00 00 01 start codes), parameter sets
/// repeated before each keyframe.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AccessUnit {
    pub data: Vec<u8>,
    /// Presentation time in microseconds, monotonic per stream.
    pub pts_us: i64,
    pub keyframe: bool,
}

/// Kinds of notifications the engine forwards.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationKind {
    Person,
    Motion,
    Sound,
    LowBattery,
    Offline,
    Other,
}

/// One notification item (newest first in the returned list).
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct NotificationItem {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub kind: NotificationKind,
    /// Unix seconds.
    pub at: i64,
    pub read: bool,
    /// JPEG thumbnail if the provider gave one.
    pub picture: Option<Vec<u8>>,
}

/// Brand of cloud account (EZVIZ or Imou).
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudBrand {
    Ezviz,
    Imou,
}

/// Input to the cloud sign-in flow.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CloudSignInInput {
    pub brand: CloudBrand,
    /// EZVIZ: account + password + region. Imou: app_id + app_secret + region.
    pub account: String,
    pub secret: String,
    pub region: String,
}

/// Result of cloud sign-in.
#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum CloudSignInResult {
    Done {
        account_id: String,
        cameras_added: u32,
    },
    NeedsCode {
        challenge_id: String,
    },
}

/// Cloud account summary.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CloudAccountInfo {
    pub id: String,
    pub brand: CloudBrand,
    pub label: String,
    pub cameras: u32,
}

/// User input for adding a LAN camera.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct LanCameraInput {
    pub name: String,
    pub host: String,
    pub rtsp_port: u16,
    pub onvif_port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    /// Optional explicit RTSP paths; ONVIF/presets fill them when None.
    pub main_path: Option<String>,
    pub sub_path: Option<String>,
}

/// Discovered camera from ONVIF WS-Discovery.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredCamera {
    pub host: String,
    pub onvif_port: u16,
    pub name: String,
}

/// Camera summary shown in the grid.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CameraInfo {
    pub id: String,
    pub name: String,
    pub source: CameraSource,
    /// Brand/model text for the subtitle, e.g. "ONVIF", "EZVIZ H8c". Never a serial or IP.
    pub model: String,
    pub state: TileState,
    pub has_ptz: bool,
    pub has_live: bool,
}

/// The live stream object returned by `start_live`.
#[derive(uniffi::Object)]
pub struct LiveStream;

#[uniffi::export]
impl LiveStream {
    /// Idempotent. After it returns the sink gets no more calls.
    pub fn stop(&self) {
        // Phase 1 stub: live video is another lane's work.
    }
}

/// Callback trait implemented by the shell to receive video frames.
#[uniffi::export(with_foreign)]
pub trait VideoSink: Send + Sync {
    /// Before the first access unit and whenever the stream parameters change.
    fn on_format(&self, format: VideoFormat);
    fn on_access_unit(&self, au: AccessUnit);
    fn on_end(&self, reason: StreamEnd);
}

/// Callback trait implemented by the shell to receive engine events.
#[uniffi::export(with_foreign)]
pub trait EngineListener: Send + Sync {
    /// The list of cameras changed (add/remove/rename).
    fn on_cameras_changed(&self);
    /// A camera's tile state changed.
    fn on_tile_state(&self, camera_id: String, state: TileState, detail: Option<String>);
    /// A new notification arrived.
    fn on_notification(&self, item: NotificationItem);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_info_defaults() {
        let info = CameraInfo {
            id: "lan:test".into(),
            name: "Test".into(),
            source: CameraSource::Lan,
            model: "ONVIF".into(),
            state: TileState::Offline,
            has_ptz: false,
            has_live: false,
        };
        assert_eq!(info.source, CameraSource::Lan);
        assert!(!info.has_ptz);
    }
}
