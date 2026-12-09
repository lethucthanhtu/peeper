//! The owner's headings as hard constraints on the solve, and what each solved heading rests on
//! (ADR-0068).
//!
//! A heading the owner set (in the camera panel, or by answering the heading question) is fed to
//! the solve as exact, so the cameras placed through that camera follow it. It survives every
//! later Build map because it is an owner edit; it is dropped only when the owner changes it or
//! the camera moved (`SiteFile::forget_heading`).

use std::collections::BTreeSet;

use camdeck_geo::solve::{FixedHeading, Heading};
use camdeck_geo::{Method, Source};
use camdeck_sitemap::build::{Confirmed, Question};
use camdeck_sitemap::model::{OwnerEdit, SiteFile};
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::{CameraKey, View};

use super::SitemapState;

/// The owner's headings for the cameras in solve order: kept edits from `previous`, then the
/// answer just given in `confirmed` (the solve lets the last one win).
pub(super) fn fixed_headings(
    cams: &[&CameraKey],
    previous: Option<&SiteFile>,
    confirmed: Option<&Confirmed>,
) -> Vec<FixedHeading> {
    let kept = cams.iter().enumerate().filter_map(|(i, cam)| {
        let deg = owner_heading(previous?, cam)?;
        Some(fixed(i, deg))
    });
    let answered = confirmed.and_then(|c| match &c.question {
        Question::CameraHeading { cam, .. } => {
            let i = cams.iter().position(|k| *k == cam)?;
            Some(fixed(i, c.value))
        }
        Question::CameraHeight { .. } | Question::KnownDistance { .. } => None,
    });
    kept.chain(answered).collect()
}

/// Where a solved heading came from, as the map records it.
pub(super) fn yaw_source(heading: Heading) -> Source {
    match heading {
        Heading::Reference => Source::Default,
        Heading::Overlap => Source::Auto(Method::SharedFeatures),
        Heading::Owner => Source::OwnerSet,
        Heading::HandOff => Source::Auto(Method::Transit),
    }
}

/// The owner's heading of `cam` in degrees: the home view's edit first, else any other view's.
fn owner_heading(site: &SiteFile, cam: &CameraKey) -> Option<f32> {
    let yaw_of = |home: bool| {
        site.edits
            .iter()
            .filter(|(view, _)| view.camera == *cam && (view.view == View::Home) == home)
            .flat_map(|(_, edits)| edits.iter())
            .find_map(|e| match e {
                OwnerEdit::CameraYaw(deg) => Some(*deg),
                _ => None,
            })
    };
    yaw_of(true).or_else(|| yaw_of(false))
}

/// Drops the owner's heading of every camera that moved to a view no stored pose matches
/// (`PoseState::Unknown`), so the next build places it from evidence again.
pub(super) fn forget_moved_headings(s: &mut SitemapState) {
    let Some(site) = s.site.as_mut() else {
        return;
    };
    let moved = s
        .poses
        .iter()
        .filter(|(_, state)| matches!(state, PoseState::Unknown { .. }))
        .map(|(view, _)| &view.camera)
        .collect::<BTreeSet<_>>();
    for cam in moved {
        site.forget_heading(cam);
    }
}

fn fixed(cam: usize, deg: f32) -> FixedHeading {
    FixedHeading {
        cam,
        yaw: deg.to_radians(),
    }
}

#[cfg(test)]
mod tests;
