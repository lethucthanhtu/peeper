//! The area sketch of the Map screen (ADR-0060 addendum, ADR-0070), and the header and
//! suggestions both Map screen phases share.
//!
//! Displays camera areas as labelled rounded regions and canonical cameras as interactive
//! markers auto-placed deterministically inside their area. Users can:
//! - click a camera (or press `Enter`/`Space` when focused) to open it,
//! - drag a camera onto another area or position (or move it with arrow keys),
//! - drag or resize an area (or move with arrow keys / resize with `Shift+Arrows`),
//! - rename an area inline (click Edit, double-click header, or press `F2`),
//! - accept or ignore local multi-signal area suggestions (never applied silently).
//!
//! Design and accessibility rules (`docs/design/ui-dna.md`, `DESIGN.md`):
//! - Every colour, spacing, radius and font comes from `theme` tokens (zero literals).
//! - Zero idle repaints and zero looping animations.
//! - Every interactive region, handle, and marker exposes a clear AccessKit role, name, and
//!   description, and shows the standard 2 px accent focus ring when focused.

use std::collections::{HashMap, HashSet};

use camdeck_config::areas::AreaSuggestion;
use camdeck_core::ids::DeviceId;
use eframe::egui;

use crate::camera_label::camera_labels_for;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::theme::space;

use canvas::show_canvas;
use drag::ActiveDrag;
use empty::show_empty_state;
use footer::show_footer;
use header::show_header;
use keys::consume_key;
use new_area::{NewAreaDraft, show_new_area_bar};
use rename::{InlineRename, show_error_strip};
use suggestions::show_suggestions_strip;

mod area_region;
mod canvas;
mod drag;
mod empty;
mod footer;
mod grid;
mod header;
mod help;
mod keys;
mod marker;
pub(crate) mod name;
mod new_area;
mod rename;
mod suggestions;
mod transform;

/// Transient UI state for the area sketch on the Map screen. Owned by `UiState`.
#[derive(Debug, Default)]
pub struct Map2dState {
    drag: Option<ActiveDrag>,
    renaming: Option<InlineRename>,
    creating_area: Option<NewAreaDraft>,
    /// Lower-cased suggestion names dismissed in this session.
    pub dismissed_suggestions: HashSet<String>,
    /// One-frame action summary exposed in a pre-existing polite live region for screen readers.
    pub status_announcement: String,
    announce_nonce: bool,
    announcement_ttl: u8,
    focus_target: Option<MapFocus>,
    next_focus: Option<MapFocus>,
    open_area_settings: bool,
    return_focus_on_close: bool,
    empty_row_width: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MapFocus {
    Area(String),
    Camera(DeviceId),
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

    fn announce(&mut self, msg: String) {
        self.announce_nonce = !self.announce_nonce;
        self.status_announcement = if self.announce_nonce {
            format!("{msg}\u{200B}")
        } else {
            msg
        };
        // Survives the paired KeyUp frame, then clears on the following frame.
        self.announcement_ttl = 2;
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

/// Draws the Map screen before a build: the header, the suggestions and the area sketch.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut Map2dState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if !begin_frame(ui, state, mem, &mut msgs) {
        return msgs;
    }
    let canonical = state.canonical_cameras();
    let labels_vec = camera_labels_for(state, &canonical);
    let cam_labels: HashMap<DeviceId, String> = canonical.iter().cloned().zip(labels_vec).collect();
    let label_of = |id: &DeviceId| -> String {
        cam_labels
            .get(id)
            .cloned()
            .unwrap_or_else(|| state.display_name(id))
    };
    let shown = show_top(ui, state, true, Vec::new(), &label_of, mem, &mut msgs);

    // Empty state when no areas exist yet (explains areas, offers Create area and, above,
    // local ADR-0060 suggestions when available; never applies suggestions silently).
    if state.areas().is_empty() {
        show_empty_state(ui, !canonical.is_empty(), shown, mem, &mut msgs);
        mem.focus_target = None;
        return msgs;
    }

    // The sketch canvas, then the inline-rename error strip and the calm footer.
    let drag_hint = show_canvas(ui, state, tiles, &label_of, mem, &mut msgs);
    show_error_strip(ui, mem);
    show_footer(ui, mem, drag_hint);

    // Clear any unconsumed one-shot focus target so it never leaks to later frames.
    mem.focus_target = None;
    msgs
}

/// Draws the top of the Map screen above a built map: the header, the new-area bar and the
/// suggestions, where `extra` (areas suggested from where cameras sit on the map) joins the
/// usual ones. The built map itself is drawn by the caller.
pub fn show_above_map(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut Map2dState,
    extra: Vec<AreaSuggestion>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if !begin_frame(ui, state, mem, &mut msgs) {
        return msgs;
    }
    let label_of = |id: &DeviceId| state.display_name(id);
    show_top(ui, state, false, extra, &label_of, mem, &mut msgs);
    show_error_strip(ui, mem);
    mem.focus_target = None;
    msgs
}

/// The per-frame bookkeeping: ages the announcement, takes the next focus target, drops a stale
/// rename and handles Escape. Returns `false` when Escape closed the map.
fn begin_frame(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) -> bool {
    // Clear a previously announced status after it has survived the immediate layout-settle pass.
    if mem.announcement_ttl > 0 {
        mem.announcement_ttl -= 1;
        if mem.announcement_ttl == 0 {
            mem.status_announcement.clear();
        }
    } else if !mem.status_announcement.is_empty() {
        mem.status_announcement.clear();
    }

    if let Some(target) = mem.next_focus.take() {
        mem.focus_target = Some(target);
    }

    // Prune stale inline rename if the area disappeared.
    if mem
        .renaming
        .as_ref()
        .is_some_and(|r| !state.areas().iter().any(|a| a.id == r.area_id))
    {
        mem.renaming = None;
    }

    // Escape cancels drag -> inline rename -> new area draft -> closes map when idle. Idle, a
    // focused field or an open popup elsewhere on the screen keeps its Escape.
    let busy = mem.drag.is_some() || mem.renaming.is_some() || mem.creating_area.is_some();
    let escape = state.dialogs.open.is_none()
        && if busy {
            consume_key(ui.ctx(), egui::Key::Escape)
        } else {
            super::escape::take(ui.ctx(), None)
        };
    if escape {
        if mem.drag.take().is_some() {
            // Cancelled in-flight drag.
        } else if let Some(ren) = mem.renaming.take() {
            mem.focus_target = Some(MapFocus::Area(ren.area_id));
        } else if mem.creating_area.take().is_some() {
            mem.focus_target = Some(MapFocus::NewAreaButton);
        } else {
            mem.return_focus_on_close = true;
            msgs.push(Msg::CloseMap);
            mem.focus_target = None;
            return false;
        }
    }
    true
}

/// The header, the optional new-area bar and the suggestions strip (never applied silently).
/// Returns whether any suggestion is shown.
fn show_top(
    ui: &mut egui::Ui,
    state: &AppState,
    sketch: bool,
    extra: Vec<AreaSuggestion>,
    label_of: &impl Fn(&DeviceId) -> String,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) -> bool {
    show_header(
        ui,
        state,
        state.canonical_cameras().len(),
        sketch,
        mem,
        msgs,
    );
    ui.add_space(space::SM);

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
        return false;
    }
    show_suggestions_strip(ui, &suggestions, label_of, mem, msgs);
    ui.add_space(space::SM);
    true
}
