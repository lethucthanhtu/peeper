//! The rows of the camera card about what a camera sees: the way it looks, how wide and how far.

use camdeck_geo::{ConfidenceLabel, Source};
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::facing::{Facing, FacingSource};
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::pose::CameraPose;

use super::facts::{Effect, Row, action, fact};
use crate::i18n::map::badge::{self as say, Word};
use crate::i18n::map::camera_facts as words;
use crate::sitemap::SitemapMsg;
use crate::ui::sitemap_view::bearing::{self, Compass};
use crate::ui::sitemap_view::facing::compass_word;
use crate::ui::sitemap_view::markers::Ctx;
use crate::ui::sitemap_view::words::num;
use crate::ui::sitemap_view::{canvas, mark};

/// "Heading: East · 90° · Low · Auto", with Confirm while the map's own heading is not the
/// owner's. A camera that moved says its heading is unsure. `None` when the map has no heading.
pub(super) fn heading(cx: &Ctx, view: &ViewKey, pose: &CameraPose) -> Option<Row> {
    let (yaw, stored, guessed) = match mark::of(cx, view) {
        Some(Facing::Known(h)) => (h.yaw_deg, h.source == FacingSource::Stored, h.guessed),
        Some(Facing::Unknown) => {
            let value = Some(say::t(Word::Unsure).to_owned());
            let why = words::why_moved();
            return Some((fact(words::heading(), value, None, why), Vec::new()));
        }
        None if cx.known(view) => (pose.yaw_deg.value, true, false),
        None => return None,
    };
    // A heading read from the camera or a preset is the app's, whatever the stored one was.
    let from = if stored {
        source(pose.yaw_deg.source)
    } else {
        Word::Auto
    };
    let why = if guessed && from != Word::Owner {
        words::why_guess()
    } else {
        why(from)
    };
    let point = capitalised(compass_word(Compass::of(yaw)));
    let value = format!("{point} · {}°", bearing::shown_deg(yaw));
    let badge = Some((level(from, guessed), Some(from)));
    let mut fact = fact(words::heading(), Some(value), badge, why);
    let mut effects = Vec::new();
    if stored && from != Word::Owner {
        let name = words::confirm_heading(&cx.name(&view.camera));
        fact.actions.push(action(Word::Confirm, name));
        let edit = SitemapMsg::Edit(view.clone(), OwnerEdit::CameraYaw(yaw));
        effects.push(Effect::Send(edit));
    }
    Some((fact, effects))
}

/// "Field of view: 76° · Fair · Default". Good only when the owner set it.
pub(super) fn field_of_view(pose: &CameraPose) -> Row {
    let hfov = &pose.hfov_deg;
    let from = source(hfov.source);
    let rough = hfov.label() == ConfidenceLabel::Low;
    let value = Some(format!("{}°", hfov.value.round()));
    let badge = Some((level(from, rough), Some(from)));
    let fact = fact(words::field_of_view(), value, badge, why(from));
    (fact, Vec::new())
}

/// "Reach: 7.9 m · Fair": the length of the drawn cone. The map holds no source for it. `None`
/// while the scale is too rough to give metres.
pub(super) fn reach(cx: &Ctx, pose: &CameraPose) -> Option<Row> {
    if cx.site.scale.label() == ConfidenceLabel::Low {
        return None;
    }
    let rough = canvas::unsure(cx.site, pose) || pose.hfov_deg.label() == ConfidenceLabel::Low;
    let value = Some(format!("{} m", num(crate::sitemap::reach_m(pose))));
    // The map cannot say where it is from, so it is never more than Fair.
    let badge = Some((level(Word::Auto, rough), None));
    let fact = fact(words::reach(), value, badge, words::why_reach());
    Some((fact, Vec::new()))
}

/// How sure a fact is: Good only when the owner set it, Low when it is `rough`.
fn level(source: Word, rough: bool) -> ConfidenceLabel {
    match source {
        Word::Owner => ConfidenceLabel::Good,
        _ if rough => ConfidenceLabel::Low,
        _ => ConfidenceLabel::Fair,
    }
}

fn source(source: Source) -> Word {
    match source {
        Source::OwnerSet => Word::Owner,
        Source::Default => Word::Default,
        Source::Auto(_) => Word::Auto,
    }
}

fn why(source: Word) -> &'static str {
    match source {
        Word::Owner => words::why_owner(),
        Word::Default => words::why_default(),
        _ => words::why_auto(),
    }
}

/// `word` with a capital first letter.
fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
