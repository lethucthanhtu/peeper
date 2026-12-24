//! What the low-confidence card says about the map as it is drawn: whether far parts are dashed and
//! which cameras are the least sure.

use camdeck_geo::ConfidenceLabel;

use crate::i18n::map::map2d_cards as say;
use crate::ui::sitemap_view::markers::Ctx;
use crate::ui::sitemap_view::{canvas, mark};

/// The body of the card for the map in `cx`. Only cameras with a cone on the map are named, and
/// only those whose own height is rough: how far they see is the least sure.
pub(super) fn body(cx: &Ctx) -> String {
    let dashed: Vec<_> = cx
        .site
        .cameras
        .iter()
        .filter(|(view, pose)| cx.on_map(view, pose) && mark::cone(cx, view, pose).is_some())
        .filter(|(_, pose)| canvas::unsure(cx.site, pose))
        .collect();
    let names: Vec<String> = dashed
        .iter()
        .filter(|(_, pose)| pose.height_m.label() == ConfidenceLabel::Low)
        .map(|(view, _)| cx.name(&view.camera))
        .collect();
    say::low_body(!dashed.is_empty(), &names)
}
