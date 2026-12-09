//! The uncertain values of a built map, handed to the one-question picker.

use camdeck_geo::{Estimate, Source};

use super::site::SiteFile;
use crate::build::QuestionInputs;
use crate::key::CameraKey;
use crate::pose::CameraPose;

impl SiteFile {
    /// Heights of every camera, distances between every pair of cameras and the headings that
    /// are only guessed, each as an estimate (a camera with several views is represented by its
    /// first view).
    pub fn question_inputs(&self) -> QuestionInputs {
        let mut cams: Vec<(&CameraKey, &CameraPose)> = Vec::new();
        for (view, pose) in &self.cameras {
            if cams.last().is_none_or(|(c, _)| **c != view.camera) {
                cams.push((&view.camera, pose));
            }
        }
        let heights = cams
            .iter()
            .map(|(cam, pose)| ((*cam).clone(), pose.height_m))
            .collect();
        let mut distances = Vec::new();
        for (i, (a, pa)) in cams.iter().enumerate() {
            for (b, pb) in &cams[i + 1..] {
                distances.push(((*a).clone(), (*b).clone(), distance(&pa.xy, &pb.xy)));
            }
        }
        QuestionInputs {
            heights,
            distances,
            headings: self.guessed_headings(),
        }
    }
}

/// Distance between two positions with the variance propagated along the connecting line.
fn distance(a: &Estimate<[f32; 2]>, b: &Estimate<[f32; 2]>) -> Estimate<f32> {
    let d = [a.value[0] - b.value[0], a.value[1] - b.value[1]];
    let length = d[0].hypot(d[1]);
    let sum = |i: usize, j: usize| a.cov[i][j] + b.cov[i][j];
    let cov = if length > 0.0 {
        let u = [d[0] / length, d[1] / length];
        u[0] * u[0] * sum(0, 0) + 2.0 * u[0] * u[1] * sum(0, 1) + u[1] * u[1] * sum(1, 1)
    } else {
        sum(0, 0) + sum(1, 1)
    };
    Estimate {
        value: length,
        cov,
        source: combined(a.source, b.source),
    }
}

/// Source of a value derived from two: owner-set only when both are, else the automatic one.
fn combined(a: Source, b: Source) -> Source {
    match (a, b) {
        (Source::OwnerSet, Source::OwnerSet) => Source::OwnerSet,
        (auto @ Source::Auto(_), _) | (_, auto @ Source::Auto(_)) => auto,
        _ => Source::Default,
    }
}
