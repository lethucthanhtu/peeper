//! Which legend entries the map shows: only the marks that are drawn on it right now.

use eframe::egui::Color32;

use camdeck_sitemap::model::Placement;

use super::Ctx;
use crate::i18n::map::iso::{self as iso_say, Word as IsoWord};
use crate::i18n::map::{map2d_canvas as say, map2d_sweep};
use crate::ui::map::view::frame::{Entry, Swatch};
use crate::ui::sitemap_view::{canvas, mark};
use crate::ui::theme;

/// The chip of a camera on `side`, in its colour when its direction is `shown` known: a square
/// inside, a circle otherwise.
pub fn chip(side: Placement, shown: bool) -> (Color32, bool) {
    let p = theme::palette();
    let colour = match side {
        _ if !shown => p.text_faint,
        Placement::Inside => p.success,
        Placement::Outside => p.accent,
        Placement::Unknown => p.text_muted,
    };
    (colour, side == Placement::Inside)
}

/// The legend of the map in `cx`, in reading order: a whole cone, a turning range (`ranges`: one is
/// drawn), inside, outside, side unknown, an unsure reach, an unknown direction, a drawn blind
/// spot. An entry is listed only when the map draws its mark: a camera whose direction is unknown
/// is grey whatever its side.
pub fn entries(cx: &Ctx, ranges: bool) -> Vec<Entry> {
    let p = theme::palette();
    let on_map: Vec<_> = cx
        .site
        .cameras
        .iter()
        .filter(|(view, pose)| cx.on_map(view, pose))
        .collect();
    let has = |side| {
        on_map
            .iter()
            .any(|(v, _)| mark::shown_known(cx, v) && cx.place(&v.camera).side == side)
    };
    let cones: Vec<_> = on_map
        .iter()
        .filter(|(v, pose)| mark::cone(cx, v, pose).is_some())
        .collect();
    let whole = cones
        .iter()
        .any(|(v, pose)| mark::shown_known(cx, v) && !canvas::unsure(cx.site, pose));
    // The cone of an unknown direction is grey, but its dashes still say the reach is unsure.
    let dashed = cones.iter().any(|(_, pose)| canvas::unsure(cx.site, pose));
    let mut out = Vec::new();
    if whole {
        out.push(Entry {
            swatch: Swatch::Cone(p.accent),
            words: say::field_of_view(),
        });
    }
    if ranges {
        out.push(Entry {
            swatch: Swatch::Sweep(p.warning),
            words: map2d_sweep::sweep_range(),
        });
    }
    for (side, words) in [
        (Placement::Inside, iso_say::t(IsoWord::Inside)),
        (Placement::Outside, iso_say::t(IsoWord::Outside)),
        (Placement::Unknown, say::side_unknown()),
    ] {
        if has(side) {
            let (colour, square) = chip(side, true);
            out.push(Entry {
                swatch: Swatch::Chip { colour, square },
                words,
            });
        }
    }
    if dashed {
        out.push(Entry {
            swatch: Swatch::Dashed(p.accent),
            words: say::unsure_reach(),
        });
    }
    if on_map.iter().any(|(v, _)| !mark::shown_known(cx, v)) {
        out.push(Entry {
            swatch: Swatch::Chip {
                colour: p.text_faint,
                square: false,
            },
            words: say::direction_unknown(),
        });
    }
    if cx
        .site
        .blind_spots
        .iter()
        .any(|s| canvas::spot_name(s).is_some())
    {
        out.push(Entry {
            swatch: Swatch::Spot(p.warning),
            words: say::drawn_spot(),
        });
    }
    out
}
