use std::time::Instant;

use camdeck_config::model::DetectMode;
use camdeck_core::ids::DeviceId;

/// The result of analysing one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub id: DeviceId,
    /// Time the result became available; story retention is measured from here.
    pub at: Instant,
    pub mode: DetectMode,
    pub detections: Vec<super::Detection>,
    /// A small copy of the analysed frame for the toast, only when something was found.
    pub preview: Option<crate::notify_toast::Preview>,
    pub scene_jump: bool,
    pub story: Option<crate::story::Feed>,
}
