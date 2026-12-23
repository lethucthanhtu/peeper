//! The value types inside the manifest.

use serde::{Deserialize, Serialize};

/// How the stops of a scan were planned (ADR-0046 section 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    /// Visits user-chosen presets.
    Preset,
    /// Absolute pan/tilt grid.
    Absolute,
    /// Open-loop timed sweep; the only way to place frames is the images themselves.
    Relative,
}

/// What started a scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartOrigin {
    /// The user's scan dialog.
    Dialog,
    /// The 2D map, by itself.
    Map,
}

/// How the scan ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Aborted,
    Failed,
}

/// One open-loop move: a velocity held for a time. Velocities are the `-1..=1` axes of the PTZ
/// API.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pulse {
    pub pan: f32,
    pub tilt: f32,
    pub millis: u32,
}

/// Where the camera was told to go for a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// A preset number.
    Preset(u32),
    /// An absolute position in the device's own pan/tilt/zoom units (degrees for pan and tilt).
    Absolute { pan: f64, tilt: f64, zoom: f64 },
    /// Replay `list` from the `from` anchor.
    Pulses { from: Box<Anchor>, list: Vec<Pulse> },
}

/// What class a masked rectangle hid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskClass {
    Person,
    Vehicle,
}

/// A rectangle filled grey before the frame was saved, in fractions of the frame size. The
/// stitcher finds no features inside it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaskBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub class: MaskClass,
}

impl MaskBox {
    /// Whether the normalised point `(x, y)` lies inside the rectangle.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

/// How far a frame moved against the previous one, measured on thumbnails, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShiftPx {
    pub dx: f64,
    pub dy: f64,
}

/// An area to leave out, in degrees. In `sectors_deg` the axes are the device's pan and tilt;
/// in `pano_rects_deg` they are panorama yaw and pitch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AngleRect {
    pub yaw_min: f64,
    pub yaw_max: f64,
    pub pitch_min: f64,
    pub pitch_max: f64,
}

impl AngleRect {
    /// Whether `(yaw, pitch)` is inside, with yaw compared modulo a full turn.
    pub fn contains(&self, yaw: f64, pitch: f64) -> bool {
        pitch >= self.pitch_min
            && pitch <= self.pitch_max
            && (-1..=1).any(|t| {
                let y = yaw + 360.0 * f64::from(t);
                y >= self.yaw_min && y <= self.yaw_max
            })
    }
}

/// Areas the scan keeps out of its pictures (ADR-0046 section 6).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Exclusions {
    #[serde(default)]
    pub sectors_deg: Vec<AngleRect>,
    #[serde(default)]
    pub pano_rects_deg: Vec<AngleRect>,
    #[serde(default)]
    pub skipped_steps: Vec<u32>,
}

/// One captured frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    pub index: u32,
    /// Path of the picture relative to the scan folder, for example `frames/00.jpg`.
    pub file: String,
    pub anchor: Anchor,
    pub captured: String,
    pub settle_ms: u32,
    #[serde(default)]
    pub unstable: bool,
    #[serde(default)]
    pub masks: Vec<MaskBox>,
    #[serde(default)]
    pub pulse: Option<Pulse>,
    #[serde(default)]
    pub measured_shift: Option<ShiftPx>,
}

/// Whether stitching succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StitchStatus {
    Ok,
    Failed,
}

/// Where one frame sits on the panorama, with how much the stitcher trusts it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FramePose {
    pub index: u32,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    /// `0..=1`: how well the frame agrees with its neighbours (see the stitcher).
    #[serde(default)]
    pub confidence: f64,
}

/// The outcome of the stitcher, written into the manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StitchResult {
    pub status: StitchStatus,
    /// Focal length in pixels of the stored frame files.
    pub focal_px: f64,
    /// Horizontal field of view of one camera frame in degrees, from `focal_px` and the width of
    /// a stored frame (not the panorama's width). Absent in older manifests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hfov_deg: Option<f64>,
    /// Panorama size in pixels.
    pub width: u32,
    pub height: u32,
    pub yaw_range_deg: [f64; 2],
    pub pitch_range_deg: [f64; 2],
    pub poses: Vec<FramePose>,
    /// Indices of frames that could not be placed.
    pub unregistered: Vec<u32>,
}

impl StitchResult {
    /// The panorama picture's placement on the viewing sphere, for click-to-point.
    pub fn equirect(&self) -> crate::geom::Equirect {
        crate::geom::Equirect {
            width: self.width,
            height: self.height,
            yaw_min_deg: self.yaw_range_deg[0],
            yaw_max_deg: self.yaw_range_deg[1],
            pitch_min_deg: self.pitch_range_deg[0],
            pitch_max_deg: self.pitch_range_deg[1],
        }
    }
}
