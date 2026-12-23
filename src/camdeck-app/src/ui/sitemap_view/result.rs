//! How the last build ended, in plain words: how many cameras were placed and why the others
//! were not, a hint for cameras that gave no picture, and the "Try again in daylight" offer.

use eframe::egui;

use camdeck_sitemap::build::Summary;

use super::panels::{button, note};
use super::sweep;
use crate::i18n::{self, Key};
use crate::sitemap::{DAYLIGHT_HOUR, SitemapMsg};
use crate::state::{AppState, Msg};
use crate::ui::story_card::text::fill;
use crate::ui::theme::{ButtonKind, space};

/// The result of the last build and what the owner can do about the cameras it missed.
/// Shows nothing before the first build of the session.
pub fn show(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    show_any(ui, state, msgs);
}

/// [`show`], for a caller with its own words for "nothing to say": returns whether it drew
/// anything.
pub(crate) fn show_any(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) -> bool {
    let mut drew = state.sitemap.sweep.note().is_some();
    let summary = state.sitemap.build.summary();
    let waiting = state.sitemap.retry.waiting;
    sweep::fallback_note(ui, state);
    if summary.total() == 0 && !waiting {
        return drew;
    }
    ui.add_space(space::SM);
    if summary.total() > 0 {
        drew = true;
        note(ui, &line(&summary));
    }
    if summary.no_picture > 0 {
        note(ui, i18n::t(Key::SmOpenOnce));
    }
    if state.sitemap.read_only {
        return drew;
    }
    if waiting {
        drew = true;
        note(
            ui,
            &fill(Key::SmRetryWaiting, &[("hour", &DAYLIGHT_HOUR.to_string())]),
        );
        if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
            msgs.push(Msg::Sitemap(SitemapMsg::CancelRetry));
        }
    } else if summary.night > 0
        && button(ui, ButtonKind::Secondary, i18n::t(Key::SmRetryDaylight)).clicked()
    {
        msgs.push(Msg::Sitemap(SitemapMsg::RetryInDaylight));
    }
    drew
}

/// "Placed 2 of 6 cameras. 3 had night pictures, 1 gave no picture."
pub fn line(s: &Summary) -> String {
    let total = s.total().to_string();
    let placed = s.placed.to_string();
    let head = if s.total() == 1 {
        Key::SmResultPlacedOne
    } else {
        Key::SmResultPlaced
    };
    let mut out = fill(head, &[("n", &placed), ("total", &total)]);
    let mut missed: Vec<String> = Vec::new();
    if s.offline > 0 {
        missed.push(i18n::offline::skipped(s.offline));
    }
    let rest = [
        (s.night, Key::SmResultNight),
        (s.no_picture, Key::SmResultNoPicture),
        (s.no_ground, Key::SmResultNoGround),
    ];
    for (n, key) in rest {
        if n > 0 {
            missed.push(fill(key, &[("n", &n.to_string())]));
        }
    }
    if !missed.is_empty() {
        out.push(' ');
        out.push_str(&missed.join(", "));
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests;
