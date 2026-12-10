//! The `stitch` job: scan folder in, panorama files and the manifest's `stitch` section out.

use std::path::Path;

use image::RgbImage;
use image::imageops::{self, FilterType};

use super::StitchError;
use super::budget::{Budget, Progress};
use super::register::{extract_features, match_all_pairs};
use super::render::{Placed, plan_layout, render};
use super::scan_io::{MANIFEST_FILE, ScanDir};
use super::solve::{components, solve};
use crate::geom::Pose;
use crate::manifest::{FramePose, ScanManifest, StitchResult, StitchStatus};

/// Most frames a scan may hold (ADR-0046 section 3).
pub const MAX_FRAMES: usize = 14;
/// Width of `panorama_preview.jpg`.
const PREVIEW_WIDTH: u32 = 4096;
const FULL_QUALITY: u8 = 90;
const PREVIEW_QUALITY: u8 = 85;

/// Stitches the scan in `dir`: writes `panorama.jpg`, `panorama_preview.jpg` and the `stitch`
/// section of `scan.json`, and returns that section.
///
/// Frames that match nothing are listed as unregistered. If the matched frames fall into two or
/// more separate groups of at least two, the order of the groups is unknown and the job fails
/// with [`StitchError::ChainBroken`].
pub fn stitch_scan(
    dir: &Path,
    budget: &Budget,
    progress: Progress,
) -> Result<StitchResult, StitchError> {
    let scan = ScanDir::open(dir)?;
    let mut manifest = scan.manifest()?;
    let (images, indices) = load_frames(&scan, &manifest)?;
    let masks: Vec<&[crate::manifest::MaskBox]> =
        manifest.frames.iter().map(|f| f.masks.as_slice()).collect();
    let hfov = manifest.hfov_prior_deg;
    let reg = extract_features(&images, &masks, hfov, budget, progress)?;
    let all_pairs = match_all_pairs(&reg.features, budget, progress)?;

    let groups = components(images.len(), &all_pairs);
    let big: Vec<&Vec<usize>> = groups.iter().filter(|g| g.len() >= 2).collect();
    if big.len() != 1 {
        let named = big_or_all(&groups, &indices);
        return Err(StitchError::ChainBroken { groups: named });
    }
    let members = big[0].clone();
    let unregistered: Vec<u32> = groups
        .iter()
        .filter(|g| g.len() < 2)
        .flatten()
        .map(|&k| indices[k])
        .collect();

    progress("solving", 0, 1);
    let local = |k: usize| members.iter().position(|&m| m == k);
    let pairs: Vec<_> = all_pairs
        .iter()
        .filter_map(|p| {
            let (i, j) = (local(p.i)?, local(p.j)?);
            Some(super::pairs::PairMatch { i, j, ..p.clone() })
        })
        .collect();
    let solution = solve(members.len(), &pairs, reg.prior_focal)?;
    progress("solving", 1, 1);

    let full_focal = solution.focal / reg.scale;
    let (w, h) = (images[0].width(), images[0].height());
    let eq = plan_layout(&solution.rotations, w, h, full_focal);
    let placed: Vec<Placed<'_>> = members
        .iter()
        .zip(&solution.rotations)
        .map(|(&k, r)| Placed {
            image: &images[k],
            rotation: *r,
            focal: full_focal,
        })
        .collect();
    progress("render", 0, 1);
    let pano = render(&placed, &eq, &manifest.exclusions.pano_rects_deg, budget)?;
    progress("render", 1, 1);

    write_outputs(&scan, &pano)?;
    let poses = members
        .iter()
        .zip(&solution.rotations)
        .zip(&solution.confidence)
        .map(|((&k, r), &confidence)| {
            let p = Pose::from_rotation(r);
            FramePose {
                index: indices[k],
                yaw: p.yaw,
                pitch: p.pitch,
                roll: p.roll,
                confidence,
            }
        })
        .collect();
    let result = StitchResult {
        status: StitchStatus::Ok,
        focal_px: full_focal,
        width: eq.width,
        height: eq.height,
        yaw_range_deg: [eq.yaw_min_deg, eq.yaw_max_deg],
        pitch_range_deg: [eq.pitch_min_deg, eq.pitch_max_deg],
        poses,
        unregistered,
    };
    manifest.stitch = Some(result.clone());
    scan.write_atomic(MANIFEST_FILE, manifest.to_json()?.as_bytes())?;
    Ok(result)
}

/// Reads every frame picture; all must be the same size. Returns the pictures and the manifest
/// index of each.
fn load_frames(
    scan: &ScanDir,
    manifest: &ScanManifest,
) -> Result<(Vec<RgbImage>, Vec<u32>), StitchError> {
    let found = manifest.frames.len();
    if found < 2 {
        return Err(StitchError::TooFewFrames { found });
    }
    if found > MAX_FRAMES {
        return Err(StitchError::TooManyFrames {
            found,
            max: MAX_FRAMES,
        });
    }
    let mut images: Vec<RgbImage> = Vec::with_capacity(found);
    for f in &manifest.frames {
        let img = scan.read_image(&f.file)?;
        if images
            .first()
            .is_some_and(|a| a.dimensions() != img.dimensions())
        {
            return Err(StitchError::BadScan("frames differ in size".into()));
        }
        images.push(img);
    }
    Ok((images, manifest.frames.iter().map(|f| f.index).collect()))
}

/// The groups as manifest indices, for the error message.
fn big_or_all(groups: &[Vec<usize>], indices: &[u32]) -> Vec<Vec<u32>> {
    groups
        .iter()
        .map(|g| g.iter().map(|&k| indices[k]).collect())
        .collect()
}

fn write_outputs(scan: &ScanDir, pano: &RgbImage) -> Result<(), StitchError> {
    scan.write_atomic("panorama.jpg", &crate::jpeg::encode(pano, FULL_QUALITY)?)?;
    let preview = if pano.width() > PREVIEW_WIDTH {
        let h = (u64::from(pano.height()) * u64::from(PREVIEW_WIDTH) / u64::from(pano.width()))
            .max(1) as u32;
        imageops::resize(pano, PREVIEW_WIDTH, h, FilterType::Triangle)
    } else {
        pano.clone()
    };
    scan.write_atomic(
        "panorama_preview.jpg",
        &crate::jpeg::encode(&preview, PREVIEW_QUALITY)?,
    )?;
    Ok(())
}
