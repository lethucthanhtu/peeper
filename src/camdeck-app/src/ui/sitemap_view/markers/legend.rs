//! Which legend entries the map shows: only the marks that are drawn on it right now.

use eframe::egui::Color32;

use camdeck_sitemap::model::Placement;

use super::Ctx;
use crate::i18n::map::iso::{self as iso_say, Word as IsoWord};
use crate::i18n::map::map2d_canvas as say;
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

/// The legend of the map in `cx`, in reading order: cones, inside, outside, an unsure reach, an
/// unknown direction, a drawn blind spot. An entry is listed only when the map draws it.
pub fn entries(cx: &Ctx) -> Vec<Entry> {
    let p = theme::palette();
    let on_map: Vec<_> = cx
        .site
        .cameras
        .iter()
        .filter(|(view, pose)| cx.on_map(view, pose))
        .collect();
    let has = |side| on_map.iter().any(|(v, _)| cx.place(&v.camera).side == side);
    let mut out = vec![Entry {
        swatch: Swatch::Cone(p.accent),
        words: say::field_of_view(),
    }];
    if has(Placement::Inside) {
        let (colour, square) = chip(Placement::Inside, true);
        out.push(Entry {
            swatch: Swatch::Chip { colour, square },
            words: iso_say::t(IsoWord::Inside),
        });
    }
    if has(Placement::Outside) {
        let (colour, square) = chip(Placement::Outside, true);
        out.push(Entry {
            swatch: Swatch::Chip { colour, square },
            words: iso_say::t(IsoWord::Outside),
        });
    }
    if on_map.iter().any(|(_, pose)| canvas::unsure(cx.site, pose)) {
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
