//! How the last build ended, in plain words: how many cameras were placed and why the others
//! were not, a hint for cameras that gave no picture, and the "Try again in daylight" offer.

use eframe::egui;

use camdeck_sitemap::build::Summary;

use super::panels::{button, note};
use crate::i18n::{self, Key};
use crate::sitemap::{DAYLIGHT_HOUR, SitemapMsg};
use crate::state::{AppState, Msg};
use crate::ui::story_card::text::fill;
use crate::ui::theme::{ButtonKind, space};

/// The result of the last build and what the owner can do about the cameras it missed.
/// Shows nothing before the first build of the session.
pub fn show(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let summary = state.sitemap.build.summary();
    let waiting = state.sitemap.retry.waiting;
    if summary.total() == 0 && !waiting {
        return;
    }
    ui.add_space(space::SM);
    if summary.total() > 0 {
        note(ui, &line(&summary));
    }
    if summary.no_picture > 0 {
        note(ui, i18n::t(Key::SmOpenOnce));
    }
    if state.sitemap.read_only {
        return;
    }
    if waiting {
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
    let offline = if s.offline == 1 {
        Key::SmResultOfflineOne
    } else {
        Key::SmResultOffline
    };
    let missed: Vec<String> = [
        (s.offline, offline),
        (s.night, Key::SmResultNight),
        (s.no_picture, Key::SmResultNoPicture),
        (s.no_ground, Key::SmResultNoGround),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, key)| fill(key, &[("n", &n.to_string())]))
    .collect();
    if !missed.is_empty() {
        out.push(' ');
        out.push_str(&missed.join(", "));
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests;
