//! The inside-or-outside guess of each camera on the built map, read from the map as shown: the
//! saved map with where the owner put each camera on the 2D sketch read into its mount estimates.
//!
//! - `place` has the guess and the sketch placements it reads.

use std::collections::BTreeMap;

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::mount::{self, SketchCue};

use crate::state::AppState;

mod place;

pub use place::{From as PlaceFrom, Place};

/// What the guess remembers between frames.
#[derive(Debug, Default)]
pub struct IsoState {
    /// The last map seen and the map as shown.
    cache: Option<Cache>,
    /// Where the owner put each camera on the flat map, kept while the layout does not change.
    sketches: place::Sketches,
}

/// The map last seen and the map as shown, worked out from it.
#[derive(Debug)]
struct Cache {
    site: SiteFile,
    /// The sketch placements `shown` was worked out with.
    sketch: BTreeMap<CameraKey, SketchCue>,
    /// The map with the sketch added to its mount estimates: what the guess reads, never saved.
    shown: SiteFile,
}

/// The cache for `site` seen with the owner's `sketch`: `cache` when neither changed, else a new
/// one. The key is the map itself, not a revision number: the map is changed in several places
/// across the app, and a missed bump would show a stale guess. Comparing is a walk over plain
/// data with no allocation, once a frame.
fn sync(cache: Option<Cache>, site: &SiteFile, sketch: &BTreeMap<CameraKey, SketchCue>) -> Cache {
    match cache {
        Some(cache) if cache.site == *site && cache.sketch == *sketch => cache,
        _ => {
            let mut shown = site.clone();
            mount::apply_sketch(&mut shown, sketch);
            Cache {
                site: site.clone(),
                sketch: sketch.clone(),
                shown,
            }
        }
    }
}

/// The inside-or-outside guess of every camera on `site`, read from the map as shown.
pub fn places(state: &AppState, site: &SiteFile, mem: &mut IsoState) -> BTreeMap<CameraKey, Place> {
    let sketch = mem.sketches.of(state);
    let cache = sync(mem.cache.take(), site, sketch);
    let shown = &mem.cache.insert(cache).shown;
    shown
        .cameras
        .keys()
        .map(|v| (v.camera.clone(), place::guess(shown, &v.camera)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use camdeck_sitemap::model::{Mount, Placement, SiteFile};

    use super::{Cache, PlaceFrom, place, sync};
    use crate::ui::sitemap_view::tests::iso::{spatial_map, yard};

    fn site() -> SiteFile {
        let Some(site) = spatial_map().sitemap.site else {
            panic!("a built map");
        };
        site
    }

    #[test]
    fn the_shown_map_is_kept_until_the_map_changes() {
        let mut site = site();
        let mut cache: Cache = sync(None, &site, &BTreeMap::new());
        cache.shown.cameras.clear();
        let mut cache = sync(Some(cache), &site, &BTreeMap::new());
        assert!(cache.shown.cameras.is_empty(), "an unchanged map is kept");
        cache.shown.cameras.clear();
        if let Some(pose) = site.cameras.values_mut().next() {
            pose.xy.value[0] += 1.0;
        }
        let cache = sync(Some(cache), &site, &BTreeMap::new());
        assert!(
            !cache.shown.cameras.is_empty(),
            "a moved camera works it out again"
        );
    }

    #[test]
    fn an_owner_fact_is_the_guess_until_it_is_cleared() {
        let mut site = site();
        if let Some(spatial) = site.spatial.as_mut() {
            spatial.set_mount_fact(yard(), Mount::Outdoor);
        }
        let guess = place::guess(&site, &yard());
        assert_eq!(guess.side, Placement::Outside);
        assert_eq!(guess.from, Some(PlaceFrom::Owner));
        if let Some(spatial) = site.spatial.as_mut() {
            spatial.set_mount_fact(yard(), Mount::Unknown);
        }
        assert_ne!(place::guess(&site, &yard()).from, Some(PlaceFrom::Owner));
    }
}
