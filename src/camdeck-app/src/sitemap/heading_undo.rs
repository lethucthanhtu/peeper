//! Undo of a heading the owner just set by hand. The estimate from before comes back exactly, with
//! its source: sending the old number as a new edit would turn the app's guess into the owner's.

use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::{OwnerEdit, SiteFile};

use super::SitemapState;
use super::update::{redraw, writable};
use crate::state::Effect;

/// What it takes to undo one heading, noted when the owner set it.
#[derive(Clone, Debug)]
pub struct HeadingUndo {
    /// The view whose heading was set.
    pub view: ViewKey,
    /// The heading the owner set, as the map holds it.
    pub set: f32,
    /// The estimate from before.
    pub was: Estimate<f32>,
    /// `built_at` of the map it was set on. The estimate means nothing on a newer one.
    pub built_at: u64,
}

impl HeadingUndo {
    /// Whether `site` is still the map the heading was set on, and still holds it as the owner's.
    pub fn applies(&self, site: &SiteFile) -> bool {
        let recorded = site
            .edits
            .get(&self.view)
            .is_some_and(|edits| edits.contains(&OwnerEdit::CameraYaw(self.set)));
        let shown = site.cameras.get(&self.view).is_some_and(|pose| {
            pose.yaw_deg.source == Source::OwnerSet && pose.yaw_deg.value == self.set
        });
        site.built_at == self.built_at && recorded && shown
    }
}

/// Puts the estimate from before back and saves; does nothing when `undo` no longer applies.
pub(super) fn undo(s: &mut SitemapState, undo: HeadingUndo) -> Vec<Effect> {
    let HeadingUndo { view, was, .. } = &undo;
    let Some(site) = writable(s).filter(|site| undo.applies(site)) else {
        return Vec::new();
    };
    if !was.value.is_finite() || !was.cov.is_finite() {
        return Vec::new();
    }
    if was.source == Source::OwnerSet {
        site.set_edit(view.clone(), OwnerEdit::CameraYaw(was.value));
    } else if let Some(edits) = site.edits.get_mut(view) {
        edits.retain(|e| !matches!(e, OwnerEdit::CameraYaw(_)));
        if edits.is_empty() {
            site.edits.remove(view);
        }
    }
    if let Some(pose) = site.cameras.get_mut(view) {
        pose.yaw_deg = *was;
    }
    redraw(s, view)
}
