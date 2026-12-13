//! The geometry stage: walls and buildings from the cues in the site file (ADR-0073).

use camdeck_geo::cues::estimate;
use camdeck_sitemap::build::{SiteCues, merge_findings};
use camdeck_sitemap::model::Spatial;
use serde_json::Value;

use super::super::BuildError;
use super::super::stage::{Stage, StageCtx};

/// The top-level site key the cues are read from.
const CUES_KEY: &str = "cues";
/// The top-level site key the structures are written to.
const SPATIAL_KEY: &str = "spatial";

/// Reads the site's top-level `"cues"` ([`SiteCues`]), runs the geometry estimator and merges
/// the walls and buildings it finds into `"spatial"` as detected structures.
///
/// A site with no `"cues"` key passes through unchanged: the stage never invents a wall.
/// Camera poses and heights in the site are left alone; the estimator's camera heights are not
/// written back. Owner structures, mounts and ground samples already in `"spatial"` are kept.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::build3d) struct Geometry;

impl Stage for Geometry {
    fn name(&self) -> &'static str {
        "geometry"
    }

    /// Version 1: walls and buildings only.
    fn version(&self) -> u32 {
        1
    }

    fn run(&self, ctx: &mut StageCtx<'_>, mut input: Value) -> Result<Value, BuildError> {
        ctx.check()?;
        let site = input
            .as_object_mut()
            .ok_or_else(|| BuildError::BadSite("not a JSON object".into()))?;
        if let Some(cues) = site.get(CUES_KEY) {
            let cues: SiteCues = serde_json::from_value(cues.clone())
                .map_err(|e| BuildError::BadSite(format!("cues: {e}")))?;
            let previous: Option<Spatial> = match site.get(SPATIAL_KEY) {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    serde_json::from_value(value.clone())
                        .map_err(|e| BuildError::BadSite(format!("spatial: {e}")))?,
                ),
            };
            ctx.check()?;
            let spatial = merge_findings(previous, &estimate(&cues.set), &cues.keys);
            let spatial = serde_json::to_value(spatial)
                .map_err(|e| BuildError::BadSite(format!("spatial: {e}")))?;
            site.insert(SPATIAL_KEY.to_owned(), spatial);
        }
        ctx.progress(1.0);
        Ok(input)
    }
}
