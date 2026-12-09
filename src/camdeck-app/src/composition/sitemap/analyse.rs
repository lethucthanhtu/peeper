//! Analyse: what one camera's stills say about how it is mounted and who walked by (spec 9.1).
//!
//! The geometry is the real `camdeck_geo::calib` code. What it needs from the pictures is found
//! by [`ImageEvidence`]: near-vertical line segments (poles, door frames, see `lines`) for the
//! tilt and roll, and whole standing people from the shipped YOLOX model (see `people`) for the
//! camera height. A camera whose stills give too little keeps the wide default values, which the
//! map shows as Rough.
//!
//! A still with exactly one person in it is also kept as a sighting. All cameras take still `n`
//! at the same moment, so one person who shows up in the same still of two cameras is evidence
//! that those cameras overlap (see `crate::sitemap::pairs`).

use camdeck_geo::Method;
use camdeck_geo::calib::{Segment, height_from_people, tilt_roll_from_lines};
use camdeck_sitemap::CameraKey;

use super::lines::vertical_segments;
use super::people::PersonFinder;
use crate::sitemap::{CameraAnalysis, Sighting, measured};

/// What the pictures of one camera show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Segments of vertical structures, in pixels.
    pub lines: Vec<Segment>,
    /// `(foot, head)` pixel pairs of standing people.
    pub people: Vec<([f32; 2], [f32; 2])>,
}

/// Finds lines and people in a picture.
pub trait Evidence: Send + Sync {
    /// Findings in one JPEG of `size` (width, height) pixels.
    fn find(&self, jpeg: &[u8], size: (u32, u32)) -> Findings;
}

/// The production evidence: decodes the still, then looks for vertical lines and standing people.
#[derive(Default)]
pub struct ImageEvidence {
    people: PersonFinder,
}

impl Evidence for ImageEvidence {
    fn find(&self, jpeg: &[u8], _size: (u32, u32)) -> Findings {
        let Ok(img) = image::load_from_memory(jpeg) else {
            return Findings::default();
        };
        let img = img.to_rgb8();
        Findings {
            lines: vertical_segments(&img),
            people: self.people.find(&img),
        }
    }
}

/// Image size of the first still that decodes, or `None` when none does.
fn size_of(stills: &[(u8, Vec<u8>)]) -> Option<(u32, u32)> {
    stills.iter().find_map(|(_, s)| {
        image::ImageReader::new(std::io::Cursor::new(s))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
            .filter(|(w, h)| *w > 0 && *h > 0)
    })
}

/// Mounting of `cam` from its numbered `stills`, and the stills with one person in them. `None`
/// when no still is a picture, so there is no ground to find.
pub fn analyse(
    cam: &CameraKey,
    stills: &[(u8, Vec<u8>)],
    evidence: &dyn Evidence,
) -> Option<CameraAnalysis> {
    let size = size_of(stills)?;
    let mut found = Findings::default();
    let mut out = CameraAnalysis::unmeasured(cam.clone());
    out.size = size;
    for (still, jpeg) in stills {
        let f = evidence.find(jpeg, size);
        if let [(foot, _)] = f.people[..] {
            out.lone.push(Sighting {
                still: *still,
                foot,
            });
        }
        found.lines.extend(f.lines);
        found.people.extend(f.people);
    }
    let Some(base) = out.pinhole() else {
        return Some(out);
    };
    if let Some((tilt, roll)) = tilt_roll_from_lines(&found.lines, &base) {
        let deg = 180.0 / std::f32::consts::PI;
        out.tilt_deg = measured(
            tilt.value * deg,
            tilt.cov * deg * deg,
            Method::VanishingPoint,
        );
        out.roll_deg = roll.value * deg;
    }
    let Some(tilted) = out.pinhole() else {
        return Some(out);
    };
    if let Some(h) = height_from_people(&tilted, &found.people) {
        out.height_m = measured(h.value, h.cov, Method::PersonHeight);
    }
    Some(out)
}
