//! Seeded picture fixtures for sky and light evals (ADR-0078, M2D-32).
//!
//! [`render`] makes a day or night frame of an outdoor scene, an indoor room, or an indoor room
//! with a window that shows open sky; [`notification_jpeg`] shrinks that frame to the size of a
//! notification picture and encodes it as a JPEG. Everything comes from [`Shot::seed`] and
//! [`Shot::yaw_deg`]: on one platform the same shot always gives the same pixels and the same
//! bytes (the float maths may round differently on another). It reads no real pictures, no camera, no clock and no network, and the app build never links it (feature
//! `fixture`).

mod indoor;
mod outdoor;
mod sensor;
mod sky;
mod window;

use image::RgbImage;
use image::imageops::{FilterType, resize};

/// Width and height of a notification picture: at most this size.
pub const NOTIFICATION_SIZE: (u32, u32) = (364, 180);

/// Width and height of a full frame from [`render`].
pub const FRAME_SIZE: (u32, u32) = (728, 360);

/// JPEG quality of a notification picture.
const NOTIFICATION_QUALITY: u8 = 80;

/// Time of day: sets the exposure and the sensor noise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// Bright daylight.
    Day,
    /// Dark and noisy: no sky is bright or blue enough to count as sky.
    Night,
}

/// Where the camera stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Outside: ground below the horizon, open sky above it.
    Outdoor,
    /// Inside a room: walls, ceiling and floor, no sky.
    Indoor,
    /// Inside a room with a window in the top third that shows the outdoor scene and its sky.
    IndoorWindowSky,
}

/// One picture to make. The same shot always gives the same picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// Seed of the scene, the room and the sensor noise.
    pub seed: u64,
    /// Outdoor, indoor, or indoor with a sky window.
    pub place: Place,
    /// Day or night.
    pub light: Light,
    /// Camera pan in degrees; it moves the scene sideways.
    pub yaw_deg: f64,
}

/// Why a fixture picture could not be made.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// The JPEG encoder failed.
    #[error("jpeg encoding failed: {0}")]
    Encode(#[from] image::ImageError),
}

/// Renders the full frame, [`FRAME_SIZE`] pixels.
pub fn render(shot: &Shot) -> RgbImage {
    let mut frame = match shot.place {
        Place::Outdoor => outdoor::outdoor(shot.seed, shot.yaw_deg),
        Place::Indoor => indoor::indoor(shot.seed, shot.yaw_deg),
        Place::IndoorWindowSky => {
            let mut room = indoor::indoor(shot.seed, shot.yaw_deg);
            window::paste(
                &mut room,
                &outdoor::outdoor(shot.seed, shot.yaw_deg),
                shot.seed,
            );
            room
        }
    };
    sensor::expose(&mut frame, shot);
    frame
}

/// A notification picture: the frame shrunk to [`NOTIFICATION_SIZE`], as a JPEG of quality 80.
pub fn notification_jpeg(shot: &Shot) -> Result<Vec<u8>, FixtureError> {
    let small = resize(
        &render(shot),
        NOTIFICATION_SIZE.0,
        NOTIFICATION_SIZE.1,
        FilterType::Triangle,
    );
    Ok(crate::jpeg::encode(&small, NOTIFICATION_QUALITY)?)
}

#[cfg(test)]
mod tests;
