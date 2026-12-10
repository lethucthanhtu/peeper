//! The equirectangular panorama grid: one pixel is a fixed number of degrees in both axes.
//! Click-to-point turns a click on the panorama into the yaw and pitch to look at (ADR-0046
//! section 5).

/// Placement of a panorama picture on the viewing sphere. The picture covers
/// `yaw_min..yaw_max` left to right and `pitch_max..pitch_min` top to bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Equirect {
    pub width: u32,
    pub height: u32,
    pub yaw_min_deg: f64,
    pub yaw_max_deg: f64,
    pub pitch_min_deg: f64,
    pub pitch_max_deg: f64,
}

impl Equirect {
    /// Degrees per pixel along yaw.
    pub fn deg_per_px_x(&self) -> f64 {
        (self.yaw_max_deg - self.yaw_min_deg) / f64::from(self.width)
    }

    /// Degrees per pixel along pitch.
    pub fn deg_per_px_y(&self) -> f64 {
        (self.pitch_max_deg - self.pitch_min_deg) / f64::from(self.height)
    }
}

/// The yaw and pitch of pixel `(px, py)` (fractional pixels allowed). Yaw is wrapped to
/// `-180..180`.
pub fn equirect_to_angles(e: &Equirect, px: f64, py: f64) -> (f64, f64) {
    let yaw = e.yaw_min_deg + px * e.deg_per_px_x();
    let pitch = e.pitch_max_deg - py * e.deg_per_px_y();
    (wrap_deg(yaw), pitch)
}

/// The pixel showing `(yaw, pitch)`, or `None` when it is outside the covered area. A yaw outside
/// the stored range is tried one turn either way, so a panorama that wraps through 180 degrees
/// still answers.
pub fn angles_to_equirect(e: &Equirect, yaw: f64, pitch: f64) -> Option<(f64, f64)> {
    if pitch > e.pitch_max_deg || pitch < e.pitch_min_deg {
        return None;
    }
    let yaw = (-1..=1)
        .map(|turn| yaw + 360.0 * f64::from(turn))
        .find(|y| *y >= e.yaw_min_deg && *y <= e.yaw_max_deg)?;
    Some((
        (yaw - e.yaw_min_deg) / e.deg_per_px_x(),
        (e.pitch_max_deg - pitch) / e.deg_per_px_y(),
    ))
}

/// Wraps degrees into `-180..180`.
pub fn wrap_deg(deg: f64) -> f64 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

#[cfg(test)]
mod tests;
