//! The `locate` job: where does one new picture look, relative to a stitched scan?

use std::path::Path;

use super::StitchError;
use super::budget::{Budget, Progress};
use super::job::MAX_FRAMES;
use super::pairs::register_pair;
use super::register::extract_features;
use super::scan_io::ScanDir;
use super::solve::relative_rotation;
use crate::geom::Pose;
use crate::geom::mat3;
use crate::manifest::StitchStatus;

/// Where a picture looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub yaw: f64,
    pub pitch: f64,
    /// Inliers of the pair that placed it.
    pub inliers: u32,
}

/// Places `frame_file` (a path inside the scan folder) against the stitched frames of the scan.
/// Uses the best-supported pair; `NoMatch` when no stitched frame shares enough with it.
pub fn locate_frame(
    dir: &Path,
    frame_file: &str,
    budget: &Budget,
    progress: Progress,
) -> Result<Location, StitchError> {
    let scan = ScanDir::open(dir)?;
    let manifest = scan.manifest()?;
    let stitch = manifest
        .stitch
        .as_ref()
        .ok_or_else(|| StitchError::BadScan("the scan has not been stitched".into()))?;
    if stitch.status != StitchStatus::Ok {
        return Err(StitchError::BadScan("the scan did not stitch".into()));
    }
    if !(stitch.focal_px.is_finite() && stitch.focal_px > 0.0) {
        return Err(StitchError::BadScan(
            "the scan has no usable focal length".into(),
        ));
    }
    if stitch.poses.len() > MAX_FRAMES {
        return Err(StitchError::TooManyFrames {
            found: stitch.poses.len(),
            max: MAX_FRAMES,
        });
    }
    let mut images = vec![scan.read_image(frame_file)?];
    let mut anchors = Vec::new();
    for pose in &stitch.poses {
        let record = manifest
            .frames
            .iter()
            .find(|f| f.index == pose.index)
            .ok_or_else(|| StitchError::BadScan("a solved pose has no frame".into()))?;
        let img = scan.read_image(&record.file)?;
        if img.dimensions() != images[0].dimensions() {
            return Err(StitchError::BadScan(
                "the picture differs in size from the scan frames".into(),
            ));
        }
        images.push(img);
        anchors.push(Pose {
            yaw: pose.yaw,
            pitch: pose.pitch,
            roll: pose.roll,
        });
    }
    let masks: Vec<&[crate::manifest::MaskBox]> = std::iter::once(&[][..])
        .chain(stitch.poses.iter().map(|p| {
            manifest
                .frames
                .iter()
                .find(|f| f.index == p.index)
                .map_or(&[][..], |f| f.masks.as_slice())
        }))
        .collect();
    let reg = extract_features(&images, &masks, manifest.hfov_prior_deg, budget, progress)?;
    let focal = stitch.focal_px * reg.scale;
    let mut best: Option<(usize, Pose, usize)> = None;
    for (k, anchor) in anchors.iter().enumerate() {
        budget.check()?;
        let Some(pair) = register_pair(k + 1, &reg.features[k + 1], 0, &reg.features[0], k as u64)
        else {
            continue;
        };
        let Some(rel) = relative_rotation(&pair, focal) else {
            continue;
        };
        // rel = R_new^T R_anchor, so R_new = R_anchor rel^T.
        let rotation = mat3::mul(&anchor.rotation(), &mat3::transpose(&rel));
        if best.is_none_or(|(n, ..)| pair.points.len() > n) {
            best = Some((pair.points.len(), Pose::from_rotation(&rotation), k));
        }
    }
    let (inliers, pose, _) = best.ok_or(StitchError::NoMatch)?;
    Ok(Location {
        yaw: pose.yaw,
        pitch: pose.pitch,
        inliers: inliers as u32,
    })
}

#[cfg(test)]
mod tests;
