//! The top of the Map screen (ADR-0070, ADR-0078 S1): the header actions, the new-area bar and
//! the area suggestions above the site map. The area sketch that used to live here is retired;
//! the module keeps its path so `UiState` and the tests still find `Map2dState`.
//!
//! Design and accessibility rules (`docs/design/ui-dna.md`, `DESIGN.md`):
//! - Every colour, spacing, radius and font comes from `theme` tokens (zero literals).
//! - Zero idle repaints and zero looping animations.
//! - Every control exposes a clear AccessKit role and name, and shows the standard 2 px accent
//!   focus ring when focused.

use std::collections::HashSet;

use camdeck_config::areas::AreaSuggestion;
use camdeck_core::ids::DeviceId;
use eframe::egui;

use crate::state::{AppState, Msg};
use crate::ui::theme::space;

use new_area::{NewAreaDraft, show_new_area_bar};
use suggestions::show_suggestions_strip;

mod header;
pub(crate) mod name;
mod new_area;
mod suggestions;

/// Transient UI state for the top of the Map screen. Owned by `UiState`.
#[derive(Debug, Default)]
pub struct Map2dState {
    creating_area: Option<NewAreaDraft>,
    /// Lower-cased suggestion names dismissed in this session.
    pub dismissed_suggestions: HashSet<String>,
    focus_target: Option<MapFocus>,
    next_focus: Option<MapFocus>,
    open_area_settings: bool,
    return_focus_on_close: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MapFocus {
    NewAreaButton,
    SuggestionIgnore(String),
    SuggestionAccept(String),
}

impl Map2dState {
    /// Returns and clears whether the user asked to open Settings > Areas from the map header.
    pub fn take_open_area_settings(&mut self) -> bool {
        std::mem::take(&mut self.open_area_settings)
    }

    /// Returns and clears whether closing the map requested returning keyboard focus to the
    /// sidebar "Map" button (when visible) or the fallback sidebar toggle button.
    pub fn take_return_focus_on_close(&mut self) -> bool {
        std::mem::take(&mut self.return_focus_on_close)
    }

    /// Gives `resp` the keyboard focus when it is the pending target `me`, once.
    fn focus_if(&mut self, me: &MapFocus, resp: &egui::Response) {
        if self.focus_target.as_ref() == Some(me) {
            self.focus_target = None;
            resp.request_focus();
        }
    }

    fn schedule_focus(&mut self, ctx: &egui::Context, target: MapFocus) {
        self.next_focus = Some(target);
        ctx.request_repaint();
    }
}

/// The per-frame bookkeeping, called first: takes the next focus target and handles Escape.
/// Returns `false` when Escape closed the map (it pushed [`Msg::CloseMap`]); draw nothing more.
pub(crate) fn begin(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut Map2dState,
    number_editor_open: bool,
    msgs: &mut Vec<Msg>,
) -> bool {
    if let Some(target) = mem.next_focus.take() {
        mem.focus_target = Some(target);
    }

    // Escape cancels the new area draft, or closes the map when idle. A focused field other than
    // the draft's own name field, or an open popup, keeps its Escape.
    let own = mem.creating_area.as_ref().and_then(|d| d.field);
    let editor_blocks_map = super::escape::editor_blocks_map(ui.ctx(), own, number_editor_open);
    let escape =
        state.dialogs.open.is_none() && !editor_blocks_map && super::escape::take(ui.ctx(), own);
    if escape {
        if mem.creating_area.take().is_some() {
            mem.focus_target = Some(MapFocus::NewAreaButton);
        } else {
            mem.return_focus_on_close = true;
            mem.focus_target = None;
            msgs.push(Msg::CloseMap);
            return false;
        }
    }
    true
}

/// The New area / Manage areas / Back buttons, drawn in the header after [`begin`].
pub(crate) use header::actions;

/// Below the header: the optional new-area bar and the suggestions strip (never applied
/// silently), where `extra` (areas suggested from where cameras sit on the map) joins the usual
/// ones. Called last each frame: it clears any unconsumed one-shot focus target.
pub(crate) fn below(
    ui: &mut egui::Ui,
    state: &AppState,
    extra: Vec<AreaSuggestion>,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    show_below(ui, state, extra, mem, msgs);
    // Clear any unconsumed one-shot focus target so it never leaks to later frames.
    mem.focus_target = None;
}

fn show_below(
    ui: &mut egui::Ui,
    state: &AppState,
    extra: Vec<AreaSuggestion>,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    if mem.creating_area.is_some() {
        show_new_area_bar(ui, state, mem, msgs);
        ui.add_space(space::SM);
    }

    let mut suggestions = state.area_suggestions();
    for s in extra {
        if !suggestions
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case(&s.name))
        {
            suggestions.push(s);
        }
    }
    suggestions.retain(|s| !mem.dismissed_suggestions.contains(&s.name.to_lowercase()));
    if suggestions.is_empty() {
        return;
    }
    let label_of = |id: &DeviceId| state.display_name(id);
    show_suggestions_strip(ui, &suggestions, &label_of, mem, msgs);
    ui.add_space(space::SM);
}
