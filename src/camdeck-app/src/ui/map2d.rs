//! 2D area sketch map view (ADR-0060 addendum).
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

use camdeck_config::areas::{
    AreaSuggestion, MAP_AREA_HEADER_H, MAP_MIN_AREA_H, MAP_MIN_AREA_W, MAP_WORLD_H, MAP_WORLD_W,
    MAX_AREA_NAME_CHARS, MapPoint, MapRect, ResolvedAreaRect, area_at_point, clean_area_name,
};
use camdeck_core::ids::DeviceId;
use eframe::egui::accesskit::{Action, Live, Role};
use eframe::egui::{
    self, Align, CornerRadius, Layout, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use crate::camera_label::camera_labels_for;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};
use crate::ui::tile::{self, TileState};

/// World-unit step for keyboard arrow movement and resizing.
const KEY_STEP: f32 = 25.0;
/// Fine world-unit step for `Shift + Arrow` camera nudging.
const KEY_STEP_FINE: f32 = 10.0;
/// Coarse world-unit step for `Ctrl + Arrow` camera jumping across areas.
const KEY_STEP_COARSE: f32 = 75.0;
/// Pointer travel in logical pixels before a click becomes a drag.
const DRAG_THRESHOLD_PX: f32 = 4.0;
/// Height of a camera marker pill on the 2D sketch map (>= 24 px WCAG 2.5.8).
const MARKER_H: f32 = 34.0;
/// Minimum and maximum width of a camera marker pill.
const MARKER_MIN_W: f32 = 104.0;
const MARKER_MAX_W: f32 = 176.0;
/// Hit target size for the bottom-right area resize handle (>= 24 px WCAG 2.5.8).
const RESIZE_HANDLE_SIZE: f32 = 24.0;
/// World-unit spacing for the subtle architectural dot grid.
const GRID_STEP_WORLD: f32 = 50.0;

/// Transient UI state for the 2D area sketch map view. Owned by `UiState`.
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

#[derive(Clone, Debug)]
enum ActiveDrag {
    Camera {
        id: DeviceId,
        current_world: MapPoint,
        origin_screen: Pos2,
        moved: bool,
    },
    MoveArea {
        id: String,
        start_rect: MapRect,
        current_rect: MapRect,
        origin_screen: Pos2,
        moved: bool,
    },
    ResizeArea {
        id: String,
        start_rect: MapRect,
        current_rect: MapRect,
        origin_screen: Pos2,
        moved: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameError {
    Empty,
    Duplicate,
}

#[derive(Clone, Debug)]
struct InlineRename {
    area_id: String,
    draft: String,
    error: Option<NameError>,
    focus_input: bool,
}

#[derive(Clone, Debug)]
struct NewAreaDraft {
    draft: String,
    error: Option<NameError>,
    focus_input: bool,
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
    /// sidebar "Area map" button (when visible) or the fallback sidebar toggle button.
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

    fn schedule_focus(&mut self, ctx: &egui::Context, target: MapFocus) {
        self.next_focus = Some(target);
        ctx.request_repaint();
    }
}

/// Bidirectional aspect-preserving transform between logical world coordinates and screen pixels.
#[derive(Clone, Copy, Debug)]
struct MapTransform {
    origin: Pos2,
    scale: f32,
}

impl MapTransform {
    fn fit(canvas: Rect) -> Self {
        let pad = space::MD;
        let inner = canvas.shrink(pad);
        let sx = (inner.width() / MAP_WORLD_W).max(0.1);
        let sy = (inner.height() / MAP_WORLD_H).max(0.1);
        let scale = sx.min(sy);
        let used_w = MAP_WORLD_W * scale;
        let used_h = MAP_WORLD_H * scale;
        let origin = Pos2::new(
            inner.left() + (inner.width() - used_w) * 0.5,
            inner.top() + (inner.height() - used_h) * 0.5,
        );
        MapTransform { origin, scale }
    }

    fn world_to_screen(self, p: MapPoint) -> Pos2 {
        Pos2::new(
            self.origin.x + p.x * self.scale,
            self.origin.y + p.y * self.scale,
        )
    }

    fn screen_to_world(self, p: Pos2) -> MapPoint {
        MapPoint {
            x: (p.x - self.origin.x) / self.scale,
            y: (p.y - self.origin.y) / self.scale,
        }
    }

    fn rect_to_screen(self, r: MapRect) -> Rect {
        Rect::from_min_max(
            self.world_to_screen(MapPoint { x: r.x, y: r.y }),
            self.world_to_screen(MapPoint {
                x: r.right(),
                y: r.bottom(),
            }),
        )
    }

    fn delta_to_world(self, d: Vec2) -> (f32, f32) {
        (d.x / self.scale, d.y / self.scale)
    }
}

fn validate_name(
    state: &AppState,
    raw: &str,
    ignore_id: Option<&str>,
) -> Result<String, NameError> {
    let Some(clean) = clean_area_name(raw) else {
        return Err(NameError::Empty);
    };
    if state.area_name_taken(&clean, ignore_id) {
        return Err(NameError::Duplicate);
    }
    Ok(clean)
}

fn name_error_text(err: NameError) -> &'static str {
    match err {
        NameError::Empty => i18n::t(Key::AreasNameEmpty),
        NameError::Duplicate => i18n::t(Key::AreasNameDuplicate),
    }
}

fn consume_arrow_delta(ctx: &egui::Context) -> Option<(f32, f32, bool, bool)> {
    ctx.input_mut(|i| {
        let shift = i.modifiers.shift;
        let ctrl = i.modifiers.ctrl || i.modifiers.command;
        let mut dx = 0.0_f32;
        let mut dy = 0.0_f32;
        if i.consume_key(i.modifiers, egui::Key::ArrowLeft) {
            dx -= 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowRight) {
            dx += 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowUp) {
            dy -= 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowDown) {
            dy += 1.0;
        }
        (dx != 0.0 || dy != 0.0).then_some((dx, dy, shift, ctrl))
    })
}

fn consume_key(ctx: &egui::Context, key: egui::Key) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

fn lock_arrows(ui: &egui::Ui, id: egui::Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
}

fn set_a11y(ui: &egui::Ui, resp: &egui::Response, role: Role, label: &str, desc: Option<&str>) {
    if role == Role::Button {
        resp.widget_info(|| egui::WidgetInfo::labeled(role, true, label));
    }
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(role);
        node.set_label(label.to_owned());
        if let Some(d) = desc {
            node.set_description(d.to_owned());
        }
    });
}

/// Draws the 2D area sketch map view inside the central panel.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut Map2dState,
) -> Vec<Msg> {
    let pal = theme::palette();
    let mut msgs = Vec::new();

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

    // Escape cancels drag -> inline rename -> new area draft -> closes map when idle.
    if state.dialogs.open.is_none() && consume_key(ui.ctx(), egui::Key::Escape) {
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
            return msgs;
        }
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

    // 1. Header bar
    show_header(ui, state, canonical.len(), mem, &mut msgs);
    ui.add_space(space::SM);

    // 2. Optional inline "New area" draft row
    if mem.creating_area.is_some() {
        show_new_area_bar(ui, state, mem, &mut msgs);
        ui.add_space(space::SM);
    }

    // 3. Optional local auto-grouping suggestions strip (never applied silently)
    let suggestions: Vec<AreaSuggestion> = state
        .area_suggestions()
        .into_iter()
        .filter(|s| !mem.dismissed_suggestions.contains(&s.name.to_lowercase()))
        .collect();
    if !suggestions.is_empty() {
        show_suggestions_strip(ui, &suggestions, &label_of, mem, &mut msgs);
        ui.add_space(space::SM);
    }

    // 4. Empty state when no areas exist yet (explains areas, offers Create area and, above,
    //    local ADR-0060 suggestions when available; never applies suggestions silently).
    if state.areas().is_empty() {
        show_empty_state(
            ui,
            !canonical.is_empty(),
            !suggestions.is_empty(),
            mem,
            &mut msgs,
        );
        mem.focus_target = None;
        return msgs;
    }

    // 5. 2D Sketch Map Canvas (fills remaining central space above the rename error slot + footer)
    let rename_err_h = if mem.renaming.is_some() { 26.0 } else { 0.0 };
    let footer_h = 26.0;
    let canvas_h = (ui.available_height() - rename_err_h - footer_h - space::SM).max(220.0);
    let canvas_w = ui.available_width().max(260.0);
    let (canvas_rect, _canvas_resp) =
        ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), Sense::hover());

    // Paint calm canvas surface + architectural dot grid.
    let painter = ui.painter_at(canvas_rect);
    painter.rect(
        canvas_rect,
        CornerRadius::same(radius::TILE),
        pal.bg_panel,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let xform = MapTransform::fit(canvas_rect);
    paint_grid(&painter, xform);

    let layout = state.map_layout();

    // Compute live area rects (incorporating any active area move/resize drag).
    let live_areas: Vec<ResolvedAreaRect> = layout
        .areas
        .iter()
        .map(|a| {
            let rect = match &mem.drag {
                Some(ActiveDrag::MoveArea {
                    id, current_rect, ..
                })
                | Some(ActiveDrag::ResizeArea {
                    id, current_rect, ..
                }) if id == &a.id => *current_rect,
                _ => a.rect,
            };
            ResolvedAreaRect {
                id: a.id.clone(),
                rect,
                is_custom: a.is_custom,
            }
        })
        .collect();

    // Determine currently hovered drop target area while dragging a camera.
    let dragging_cam_target: Option<String> = match &mem.drag {
        Some(ActiveDrag::Camera {
            current_world,
            moved: true,
            ..
        }) => area_at_point(&live_areas, *current_world).map(ToOwned::to_owned),
        _ => None,
    };

    // Paint unassigned band guide when present.
    if let Some(band) = layout.unassigned_band {
        let band_rect = xform.rect_to_screen(band);
        painter.rect(
            band_rect,
            CornerRadius::same(radius::CONTROL),
            pal.bg_app,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            band_rect.left_top() + Vec2::new(space::MD, space::SM),
            egui::Align2::LEFT_TOP,
            i18n::t(Key::MapUnassignedBand),
            theme::font_semibold(text::CAPTION),
            pal.text_muted,
        );
    }

    // Build name/count lookups for areas.
    let area_summaries = state.area_groups();
    let area_info: HashMap<&str, (&str, usize)> = area_summaries
        .iter()
        .map(|s| (s.id.as_str(), (s.name.as_str(), s.cameras.len())))
        .collect();

    // Render areas and camera markers inside a detached child Ui bound to `canvas_rect` so
    // positioned child widgets (inline rename, Edit icon) never rewind the parent `ui` cursor.
    let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));

    // Render area regions (background, title bar, drag-to-move, inline rename, resize handle).
    for area in &live_areas {
        let (area_name, cam_count) = area_info.get(area.id.as_str()).copied().unwrap_or(("", 0));
        let is_drop_target = dragging_cam_target.as_deref() == Some(area.id.as_str());
        show_area_region(
            &mut canvas_ui,
            state,
            xform,
            area,
            area_name,
            cam_count,
            is_drop_target,
            mem,
            &mut msgs,
        );
    }

    // Render camera markers on top of areas.
    let area_names: HashMap<&str, &str> = area_summaries
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str()))
        .collect();
    for cam in &layout.cameras {
        let cam_name = label_of(&cam.id);
        let tile_state = TileState::of(tile::view_now(state, tiles, &cam.id).as_ref(), false);
        let current_area_name = cam
            .area_id
            .as_deref()
            .and_then(|aid| area_names.get(aid).copied());
        show_camera_marker(
            &mut canvas_ui,
            xform,
            &live_areas,
            &area_names,
            cam.id.clone(),
            &cam_name,
            tile_state,
            cam.pos,
            cam.area_id.as_deref(),
            current_area_name,
            mem,
            &mut msgs,
        );
    }

    // 5b. Inline-rename validation error strip (real label + assertive live region, outside the
    // canvas so camera markers can never cover it).
    if let Some(ren) = &mem.renaming {
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S6;
            if let Some(err) = ren.error {
                icons::glyph(ui, Icon::Warning, 14.0, pal.danger);
                let err_lbl = ui.label(
                    RichText::new(name_error_text(err))
                        .font(theme::font(text::BODY_SM))
                        .color(pal.danger),
                );
                ui.ctx().accesskit_node_builder(err_lbl.id, |node| {
                    node.set_live(Live::Assertive);
                });
            } else {
                // Keep the assertive live region mounted while inline rename is open so screen
                // readers announce the first validation error immediately when text appears.
                let placeholder = ui.label(
                    RichText::new("")
                        .font(theme::font(text::BODY_SM))
                        .color(pal.danger),
                );
                ui.ctx().accesskit_node_builder(placeholder.id, |node| {
                    node.set_live(Live::Assertive);
                });
            }
        });
    }

    // 6. Calm footer: keyboard guide + polite live status / drag hint.
    ui.add_space(space::SM);
    let drag_hint = match &mem.drag {
        Some(ActiveDrag::Camera { moved: true, .. }) => match dragging_cam_target.as_deref() {
            Some(aid) => area_names
                .get(aid)
                .map(|n| i18n::map_drop_in_area(n))
                .unwrap_or_default(),
            None => i18n::t(Key::MapDropUnassigned).to_owned(),
        },
        _ => String::new(),
    };
    let live_text = if !drag_hint.is_empty() {
        drag_hint
    } else {
        mem.status_announcement.clone()
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(i18n::t(Key::MapFooterHelp))
                .font(theme::font(text::CAPTION))
                .color(pal.text_muted),
        );
        // Always mount the polite live region node from frame 1 (even when empty) so screen
        // readers observe every subsequent status update and repeated announcements.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lbl = ui.push_id("camdeck.map2d.live_status", |ui| {
                ui.label(
                    RichText::new(&live_text)
                        .font(theme::font_semibold(text::CAPTION))
                        .color(pal.accent),
                )
            });
            ui.ctx().accesskit_node_builder(lbl.inner.id, |node| {
                node.set_role(Role::Status);
                node.set_live(Live::Polite);
                node.set_label(live_text.clone());
            });
        });
    });

    // Clear any unconsumed one-shot focus target so it never leaks to later frames.
    mem.focus_target = None;

    msgs
}

fn paint_grid(painter: &egui::Painter, xform: MapTransform) {
    let pal = theme::palette();
    let dot_minor = pal.border;
    let dot_major = pal.border_strong.gamma_multiply(0.35);
    let cols = (MAP_WORLD_W / GRID_STEP_WORLD) as i32;
    let rows = (MAP_WORLD_H / GRID_STEP_WORLD) as i32;
    for col in 0..=cols {
        let wx = col as f32 * GRID_STEP_WORLD;
        for row in 0..=rows {
            let wy = row as f32 * GRID_STEP_WORLD;
            let pos = xform.world_to_screen(MapPoint { x: wx, y: wy });
            let major = col % 4 == 0 && row % 4 == 0;
            painter.circle_filled(
                pos,
                if major { 1.6 } else { 1.0 },
                if major { dot_major } else { dot_minor },
            );
        }
    }
}

fn show_header(
    ui: &mut egui::Ui,
    state: &AppState,
    camera_count: usize,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::XXS;
            ui.label(
                RichText::new(i18n::t(Key::MapTitle))
                    .font(theme::font_semibold(text::HEADING))
                    .color(pal.text),
            );
            ui.label(
                RichText::new(i18n::map_summary(state.areas().len(), camera_count))
                    .font(theme::font(text::CAPTION))
                    .color(pal.text_muted),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;

                let new_btn =
                    theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::MapNewArea), true);
                if mem.focus_target == Some(MapFocus::NewAreaButton) {
                    mem.focus_target = None;
                    new_btn.request_focus();
                }
                if new_btn.clicked() {
                    if mem.creating_area.is_some() {
                        mem.creating_area = None;
                    } else {
                        mem.renaming = None;
                        mem.creating_area = Some(NewAreaDraft {
                            draft: String::new(),
                            error: None,
                            focus_input: true,
                        });
                    }
                }

                let has_custom = state.has_custom_map_positions();
                let arrange_btn = theme::add_button(
                    ui,
                    ButtonKind::Ghost,
                    i18n::t(Key::MapAutoArrange),
                    has_custom,
                )
                .on_hover_text(i18n::t(Key::MapAutoArrangeTip));
                if arrange_btn.clicked() {
                    msgs.push(Msg::ResetMapLayout);
                }

                let manage_btn =
                    theme::add_button(ui, ButtonKind::Ghost, i18n::t(Key::MapManageAreas), true);
                if manage_btn.clicked() {
                    mem.open_area_settings = true;
                }

                let back_btn =
                    theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::MapBackToGrid), true);
                if back_btn.clicked() {
                    mem.return_focus_on_close = true;
                    msgs.push(Msg::CloseMap);
                }
            });
        });
    });
}

fn show_new_area_bar(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let Some(mut draft) = mem.creating_area.take() else {
        return;
    };
    let mut keep = true;
    theme::settings_group(ui, |ui| {
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let lbl = ui.label(
                RichText::new(i18n::t(Key::AreasNewLabel))
                    .font(theme::font_semibold(text::BODY_SM))
                    .color(pal.text),
            );
            let edit = ui.add(
                egui::TextEdit::singleline(&mut draft.draft)
                    .id_salt("camdeck.map2d.new_area")
                    .hint_text(i18n::t(Key::AreasNewPlaceholder))
                    .char_limit(MAX_AREA_NAME_CHARS)
                    .desired_width(220.0)
                    .min_size(Vec2::new(140.0, size::INPUT_H_SM)),
            );
            let edit = edit.labelled_by(lbl.id);
            if std::mem::take(&mut draft.focus_input) {
                edit.request_focus();
            }
            if edit.changed() {
                draft.error = None;
            }
            let submitted = theme::text_edit_enter(ui, &edit);
            let validation = validate_name(state, &draft.draft, None);
            let can_create = validation.is_ok();
            let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
            if cancel.clicked() {
                keep = false;
                mem.schedule_focus(ui.ctx(), MapFocus::NewAreaButton);
            }
            let kind = if can_create {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let create = theme::add_button(ui, kind, i18n::t(Key::AreasCreate), can_create);
            if create.clicked() || submitted {
                match validate_name(state, &draft.draft, None) {
                    Ok(clean) => {
                        mem.dismissed_suggestions.remove(&clean.to_lowercase());
                        msgs.push(Msg::CreateArea { name: clean });
                        keep = false;
                        mem.schedule_focus(ui.ctx(), MapFocus::NewAreaButton);
                    }
                    Err(err) => {
                        draft.error = Some(err);
                    }
                }
            }
        });
        if let Some(err) = draft.error {
            ui.add_space(space::XS);
            let err_lbl = ui.label(
                RichText::new(name_error_text(err))
                    .font(theme::font(text::BODY_SM))
                    .color(pal.danger),
            );
            ui.ctx().accesskit_node_builder(err_lbl.id, |node| {
                node.set_live(Live::Assertive);
            });
        }
        ui.add_space(space::XS);
    });
    if keep {
        mem.creating_area = Some(draft);
    }
}

fn show_suggestions_strip(
    ui: &mut egui::Ui,
    suggestions: &[AreaSuggestion],
    label_of: &impl Fn(&DeviceId) -> String,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    egui::Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(radius::CONTROL))
        .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(i18n::t(Key::AreasSuggestionsTitle))
                    .font(theme::font_semibold(text::BODY_SM))
                    .color(pal.text),
            );
            ui.add_space(space::XS);
            for (idx, s) in suggestions.iter().enumerate() {
                if idx > 0 {
                    theme::settings_divider(ui);
                }
                let cams = s
                    .cameras
                    .iter()
                    .map(label_of)
                    .collect::<Vec<_>>()
                    .join(", ");
                let reason = i18n::areas_suggestion_reason(s.reason);
                let summary = format!("{} · {reason} · {cams}", s.name);
                let ignore_a11y = i18n::areas_ignore_a11y(&s.name);
                let accept_a11y = i18n::areas_accept_a11y(&s.name);
                ui.push_id(("map2d.sugg", &s.name), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        ui.label(
                            RichText::new(&summary)
                                .font(theme::font(text::BODY_SM))
                                .color(pal.text_muted),
                        );
                        let ignore = theme::add_button(
                            ui,
                            ButtonKind::Ghost,
                            i18n::t(Key::AreasIgnore),
                            true,
                        );
                        set_a11y(ui, &ignore, Role::Button, &ignore_a11y, None);
                        if mem.focus_target.as_ref()
                            == Some(&MapFocus::SuggestionIgnore(s.name.clone()))
                        {
                            mem.focus_target = None;
                            ignore.request_focus();
                        }
                        if ignore.clicked() {
                            mem.dismissed_suggestions.insert(s.name.to_lowercase());
                            let next = suggestions
                                .get(idx + 1)
                                .or_else(|| idx.checked_sub(1).and_then(|p| suggestions.get(p)));
                            mem.schedule_focus(
                                ui.ctx(),
                                match next {
                                    Some(other) => MapFocus::SuggestionIgnore(other.name.clone()),
                                    None => MapFocus::NewAreaButton,
                                },
                            );
                        }
                        let accept = theme::add_button(
                            ui,
                            ButtonKind::Secondary,
                            i18n::t(Key::AreasAccept),
                            true,
                        );
                        set_a11y(ui, &accept, Role::Button, &accept_a11y, None);
                        if mem.focus_target.as_ref()
                            == Some(&MapFocus::SuggestionAccept(s.name.clone()))
                        {
                            mem.focus_target = None;
                            accept.request_focus();
                        }
                        if accept.clicked() {
                            let next = suggestions
                                .get(idx + 1)
                                .or_else(|| idx.checked_sub(1).and_then(|p| suggestions.get(p)));
                            mem.schedule_focus(
                                ui.ctx(),
                                match next {
                                    Some(other) => MapFocus::SuggestionAccept(other.name.clone()),
                                    None => MapFocus::NewAreaButton,
                                },
                            );
                            msgs.push(Msg::AcceptAreaSuggestion {
                                name: s.name.clone(),
                                cameras: s.cameras.clone(),
                            });
                        }
                    });
                });
            }
        });
}

fn open_new_area_draft(mem: &mut Map2dState) {
    mem.renaming = None;
    if let Some(draft) = mem.creating_area.as_mut() {
        draft.focus_input = true;
    } else {
        mem.creating_area = Some(NewAreaDraft {
            draft: String::new(),
            error: None,
            focus_input: true,
        });
    }
}

fn show_empty_state(
    ui: &mut egui::Ui,
    has_cameras: bool,
    has_suggestions: bool,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    egui::ScrollArea::vertical()
        .id_salt("camdeck.map2d.empty")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let card_w = 460.0_f32.min(avail_w).max(220.0);
            let top_pad = ((ui.available_height() - 260.0) * 0.35).max(space::LG);
            ui.add_space(top_pad);
            let side_pad = ((avail_w - card_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                if side_pad > 0.0 {
                    ui.add_space(side_pad);
                }
                ui.allocate_ui(Vec2::new(card_w, 0.0), |ui| {
                    theme::settings_group(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(space::MD);
                            icons::glyph(ui, Icon::Areas, 28.0, pal.text_muted);
                            ui.add_space(space::SM);
                            let title = i18n::t(Key::MapEmptyAreasTitle);
                            let heading = ui.label(
                                RichText::new(title)
                                    .font(theme::font_semibold(text::TITLE))
                                    .color(pal.text),
                            );
                            ui.ctx().accesskit_node_builder(heading.id, |node| {
                                node.set_role(Role::Heading);
                                node.set_label(title);
                            });
                            ui.add_space(space::XS);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(i18n::t(Key::MapEmptyAreasDesc))
                                        .font(theme::font(text::BODY))
                                        .color(pal.text_muted),
                                )
                                .halign(Align::Center)
                                .wrap(),
                            );
                            if has_cameras {
                                if has_suggestions {
                                    ui.add_space(space::XS);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(i18n::t(Key::MapEmptyAreasSuggestHint))
                                                .font(theme::font(text::BODY_SM))
                                                .color(pal.text_muted),
                                        )
                                        .halign(Align::Center)
                                        .wrap(),
                                    );
                                }
                                ui.add_space(space::MD);
                                if theme::add_button(
                                    ui,
                                    ButtonKind::Primary,
                                    i18n::t(Key::MapEmptyCreateArea),
                                    true,
                                )
                                .clicked()
                                {
                                    open_new_area_draft(mem);
                                }
                            } else {
                                ui.add_space(space::XS);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::t(Key::MapEmptyCameras))
                                            .font(theme::font(text::BODY_SM))
                                            .color(pal.text_muted),
                                    )
                                    .halign(Align::Center)
                                    .wrap(),
                                );
                                ui.add_space(space::MD);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = space::SM;
                                    ui.add_space(
                                        ((ui.available_width() - mem.empty_row_width) * 0.5)
                                            .max(0.0),
                                    );
                                    let start = ui.cursor().left();
                                    if theme::add_button(
                                        ui,
                                        ButtonKind::Secondary,
                                        i18n::t(Key::MapEmptyCreateArea),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        open_new_area_draft(mem);
                                    }
                                    if theme::add_button(
                                        ui,
                                        ButtonKind::Primary,
                                        i18n::add_camera(),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        msgs.push(Msg::OpenAddCamera);
                                    }
                                    mem.empty_row_width = ui.min_rect().right() - start;
                                });
                            }
                            ui.add_space(space::MD);
                        });
                    });
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn show_area_region(
    ui: &mut egui::Ui,
    state: &AppState,
    xform: MapTransform,
    area: &ResolvedAreaRect,
    name: &str,
    cam_count: usize,
    is_drop_target: bool,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let screen_rect = xform.rect_to_screen(area.rect);
    let header_h = (MAP_AREA_HEADER_H * xform.scale).clamp(28.0, 44.0);
    let header_rect =
        Rect::from_min_size(screen_rect.min, Vec2::new(screen_rect.width(), header_h));

    let is_renaming = mem.renaming.as_ref().is_some_and(|r| r.area_id == area.id);
    let is_dragging_this = matches!(
        &mem.drag,
        Some(ActiveDrag::MoveArea { id, moved: true, .. })
            | Some(ActiveDrag::ResizeArea { id, moved: true, .. })
            if id == &area.id
    );

    // Reserve top-right corner for the inline Rename icon button when not renaming.
    let rename_btn_side = 24.0;
    let rename_btn_rect = Rect::from_min_size(
        Pos2::new(
            header_rect.right() - space::SM - rename_btn_side,
            header_rect.center().y - rename_btn_side * 0.5,
        ),
        Vec2::splat(rename_btn_side),
    );

    let handle_rect = if is_renaming {
        header_rect
    } else {
        Rect::from_min_max(
            header_rect.min,
            Pos2::new(
                (rename_btn_rect.left() - space::XS).max(header_rect.left() + 24.0),
                header_rect.bottom(),
            ),
        )
    };

    // Area drag/keyboard focus handle on the header bar (when not inline-renaming).
    let area_resp = if !is_renaming {
        let resp = ui.interact(
            handle_rect,
            ui.make_persistent_id(("map2d.area", &area.id)),
            Sense::click_and_drag(),
        );
        let a11y_label = i18n::map_area_a11y(name, cam_count);
        set_a11y(
            ui,
            &resp,
            Role::Button,
            &a11y_label,
            Some(i18n::t(Key::MapAreaDesc)),
        );
        if mem.focus_target.as_ref() == Some(&MapFocus::Area(area.id.clone())) {
            mem.focus_target = None;
            resp.request_focus();
        }
        Some(resp)
    } else {
        None
    };

    let area_focused = area_resp.as_ref().is_some_and(egui::Response::has_focus);
    let area_hovered = area_resp.as_ref().is_some_and(egui::Response::hovered);

    // Paint the rounded area region.
    let fill = if is_drop_target || is_dragging_this || area_focused {
        pal.accent_soft
    } else if area_hovered {
        pal.bg_hover
    } else {
        pal.bg_card
    };
    let stroke = if is_drop_target || is_dragging_this || area_focused {
        Stroke::new(2.0, pal.accent)
    } else if area_hovered {
        Stroke::new(1.5, pal.border_strong)
    } else {
        Stroke::new(1.0, pal.border_strong)
    };
    let cr = CornerRadius::same(radius::MODAL);
    ui.painter()
        .rect(screen_rect, cr, fill, stroke, egui::StrokeKind::Inside);

    // Subtle header separator hairline.
    ui.painter().line_segment(
        [
            Pos2::new(screen_rect.left() + space::MD, header_rect.bottom()),
            Pos2::new(screen_rect.right() - space::MD, header_rect.bottom()),
        ],
        Stroke::new(1.0, pal.border),
    );

    if let Some(resp) = area_resp.as_ref()
        && resp.has_focus()
    {
        theme::paint_focus_ring(ui, resp, radius::MODAL);
    }

    // Inline rename editor OR title + camera count + Rename icon button.
    if is_renaming {
        show_inline_rename(ui, state, header_rect, area, name, mem, msgs);
    } else {
        let title_left = header_rect.left() + space::MD;
        let count_text = i18n::areas_camera_count(cam_count);
        let count_galley =
            ui.painter()
                .layout_no_wrap(count_text, theme::font(text::CAPTION), pal.text_muted);
        let max_title_w =
            (handle_rect.right() - title_left - count_galley.size().x - space::SM).max(32.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            name.to_owned(),
            theme::font_semibold(text::BODY),
            pal.text,
        );
        title_job.wrap.max_width = max_title_w;
        title_job.wrap.max_rows = 1;
        title_job.wrap.break_anywhere = true;
        let title_galley = ui.painter().layout_job(title_job);
        let title_pos = Pos2::new(
            title_left,
            header_rect.center().y - title_galley.size().y * 0.5,
        );
        let title_w = title_galley.size().x;
        ui.painter().galley(title_pos, title_galley, pal.text);
        let count_pos = Pos2::new(
            (title_left + title_w + space::SM).min(handle_rect.right() - count_galley.size().x),
            header_rect.center().y - count_galley.size().y * 0.5,
        );
        if count_pos.x >= title_left + 16.0 {
            ui.painter().galley(count_pos, count_galley, pal.text_muted);
        }

        // Rename icon button in the top-right of the area header.
        let rename_tip = i18n::areas_rename_a11y(name);
        let rename_resp = ui
            .scope_builder(egui::UiBuilder::new().max_rect(rename_btn_rect), |ui| {
                icons::button_sized(ui, Icon::Edit, &rename_tip, true, false, rename_btn_side)
            })
            .inner;
        if rename_resp.clicked() {
            mem.creating_area = None;
            mem.renaming = Some(InlineRename {
                area_id: area.id.clone(),
                draft: name.to_owned(),
                error: None,
                focus_input: true,
            });
        }
    }

    // Handle drag, double-click, AccessKit Click, F2, Enter/Space, and arrow keys on the area
    // handle.
    if let Some(resp) = area_resp {
        let accesskit_clicked =
            ui.input(|i| i.has_accesskit_action_request(resp.id, Action::Click));
        let mut open_rename = resp.double_clicked() || accesskit_clicked;
        if resp.has_focus() {
            lock_arrows(ui, resp.id);
            if consume_key(ui.ctx(), egui::Key::F2)
                || consume_key(ui.ctx(), egui::Key::Enter)
                || consume_key(ui.ctx(), egui::Key::Space)
            {
                open_rename = true;
            } else if let Some((dx, dy, shift, _)) = consume_arrow_delta(ui.ctx()) {
                if shift {
                    let next = area
                        .rect
                        .resize(area.rect.w + dx * KEY_STEP, area.rect.h + dy * KEY_STEP);
                    msgs.push(Msg::ResizeArea {
                        id: area.id.clone(),
                        rect: next,
                    });
                    mem.announce(i18n::map_status_resized_area(name));
                } else {
                    let (next, _, _) = area.rect.translate(dx * KEY_STEP, dy * KEY_STEP);
                    msgs.push(Msg::MoveArea {
                        id: area.id.clone(),
                        rect: next,
                    });
                    mem.announce(i18n::map_status_moved_area(name));
                }
            }
        }
        if open_rename {
            mem.creating_area = None;
            mem.renaming = Some(InlineRename {
                area_id: area.id.clone(),
                draft: name.to_owned(),
                error: None,
                focus_input: true,
            });
        }
        if resp.drag_started()
            && let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
        {
            mem.drag = Some(ActiveDrag::MoveArea {
                id: area.id.clone(),
                start_rect: area.rect,
                current_rect: area.rect,
                origin_screen: origin,
                moved: false,
            });
        }
        if resp.dragged()
            && let Some(ActiveDrag::MoveArea {
                id,
                start_rect,
                current_rect,
                origin_screen,
                moved,
            }) = &mut mem.drag
            && id == &area.id
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let delta = pos - *origin_screen;
            if delta.length() >= DRAG_THRESHOLD_PX {
                *moved = true;
            }
            if *moved {
                let (wx, wy) = xform.delta_to_world(delta);
                let (next, _, _) = start_rect.translate(wx, wy);
                *current_rect = next;
            }
        }
        if resp.drag_stopped()
            && let Some(ActiveDrag::MoveArea {
                id,
                start_rect,
                mut current_rect,
                origin_screen,
                mut moved,
            }) = mem.drag.take()
            && id == area.id
        {
            if let Some(pos) = resp.interact_pointer_pos() {
                let delta = pos - origin_screen;
                if delta.length() >= DRAG_THRESHOLD_PX {
                    moved = true;
                    let (wx, wy) = xform.delta_to_world(delta);
                    let (next, _, _) = start_rect.translate(wx, wy);
                    current_rect = next;
                }
            }
            if moved {
                msgs.push(Msg::MoveArea {
                    id: area.id.clone(),
                    rect: current_rect,
                });
                mem.announce(i18n::map_status_moved_area(name));
            }
        }
    }

    // Bottom-right resize handle (pointer drag + keyboard arrows + Enter/Space/AccessKit Click).
    //
    // Accessibility role choice: we expose this 2D corner grip as `Role::Button` rather than
    // `Role::Splitter`. On Windows UIA (NVDA and Narrator), `Role::Button` reliably exposes name,
    // description (`HelpText`), keyboard focus, and `InvokePattern`, whereas `Role::Splitter`
    // models a 1D separator with a single orientation and range value that cannot accurately
    // represent simultaneous width + height resizing. To honor `Role::Button` semantics, Enter,
    // Space, and AccessKit `Action::Click` step-expand the area (wrapping cleanly to minimum size
    // at the canvas boundary) while arrow keys resize each axis independently.
    let handle = Rect::from_min_size(
        Pos2::new(
            screen_rect.right() - RESIZE_HANDLE_SIZE,
            screen_rect.bottom() - RESIZE_HANDLE_SIZE,
        ),
        Vec2::splat(RESIZE_HANDLE_SIZE),
    );
    let resize_resp = ui.interact(
        handle,
        ui.make_persistent_id(("map2d.resize", &area.id)),
        Sense::click_and_drag(),
    );
    let resize_label = i18n::map_resize_a11y(name);
    set_a11y(
        ui,
        &resize_resp,
        Role::Button,
        &resize_label,
        Some(i18n::t(Key::MapResizeDesc)),
    );
    let grip_color = if resize_resp.hovered() || resize_resp.has_focus() || resize_resp.dragged() {
        pal.accent
    } else {
        pal.text_muted
    };
    let p = ui.painter();
    let rb = handle.right_bottom() - Vec2::splat(5.0);
    p.line_segment(
        [rb - Vec2::new(8.0, 0.0), rb - Vec2::new(0.0, 8.0)],
        Stroke::new(1.5, grip_color),
    );
    p.line_segment(
        [rb - Vec2::new(4.0, 0.0), rb - Vec2::new(0.0, 4.0)],
        Stroke::new(1.5, grip_color),
    );
    let mut step_expand =
        ui.input(|i| i.has_accesskit_action_request(resize_resp.id, Action::Click));
    if resize_resp.has_focus() {
        lock_arrows(ui, resize_resp.id);
        theme::paint_focus_ring(ui, &resize_resp, radius::MD);
        if consume_key(ui.ctx(), egui::Key::Enter) || consume_key(ui.ctx(), egui::Key::Space) {
            step_expand = true;
        } else if let Some((dx, dy, _, _)) = consume_arrow_delta(ui.ctx()) {
            let next = area
                .rect
                .resize(area.rect.w + dx * KEY_STEP, area.rect.h + dy * KEY_STEP);
            msgs.push(Msg::ResizeArea {
                id: area.id.clone(),
                rect: next,
            });
            mem.announce(i18n::map_status_resized_area(name));
        }
    }
    if step_expand {
        let grown = area
            .rect
            .resize(area.rect.w + KEY_STEP, area.rect.h + KEY_STEP);
        let next = if (grown.w - area.rect.w).abs() < 0.5 && (grown.h - area.rect.h).abs() < 0.5 {
            area.rect.resize(MAP_MIN_AREA_W, MAP_MIN_AREA_H)
        } else {
            grown
        };
        msgs.push(Msg::ResizeArea {
            id: area.id.clone(),
            rect: next,
        });
        mem.announce(i18n::map_status_resized_area(name));
    }
    if resize_resp.drag_started()
        && let Some(origin) = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| resize_resp.interact_pointer_pos())
    {
        mem.drag = Some(ActiveDrag::ResizeArea {
            id: area.id.clone(),
            start_rect: area.rect,
            current_rect: area.rect,
            origin_screen: origin,
            moved: false,
        });
    }
    if resize_resp.dragged()
        && let Some(ActiveDrag::ResizeArea {
            id,
            start_rect,
            current_rect,
            origin_screen,
            moved,
        }) = &mut mem.drag
        && id == &area.id
        && let Some(pos) = resize_resp.interact_pointer_pos()
    {
        let delta = pos - *origin_screen;
        if delta.length() >= DRAG_THRESHOLD_PX {
            *moved = true;
        }
        if *moved {
            let (dw, dh) = xform.delta_to_world(delta);
            *current_rect = start_rect.resize(
                (start_rect.w + dw).max(MAP_MIN_AREA_W),
                (start_rect.h + dh).max(MAP_MIN_AREA_H),
            );
        }
    }
    if resize_resp.drag_stopped()
        && let Some(ActiveDrag::ResizeArea {
            id,
            start_rect,
            mut current_rect,
            origin_screen,
            mut moved,
        }) = mem.drag.take()
        && id == area.id
    {
        if let Some(pos) = resize_resp.interact_pointer_pos() {
            let delta = pos - origin_screen;
            if delta.length() >= DRAG_THRESHOLD_PX {
                moved = true;
                let (dw, dh) = xform.delta_to_world(delta);
                current_rect = start_rect.resize(
                    (start_rect.w + dw).max(MAP_MIN_AREA_W),
                    (start_rect.h + dh).max(MAP_MIN_AREA_H),
                );
            }
        }
        if moved {
            msgs.push(Msg::ResizeArea {
                id: area.id.clone(),
                rect: current_rect,
            });
            mem.announce(i18n::map_status_resized_area(name));
        }
    }
}

fn show_inline_rename(
    ui: &mut egui::Ui,
    state: &AppState,
    header_rect: Rect,
    area: &ResolvedAreaRect,
    current_name: &str,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let Some(mut ren) = mem.renaming.take() else {
        return;
    };
    let mut keep = true;
    let rename_a11y = i18n::areas_rename_a11y(current_name);
    let inner = header_rect.shrink2(Vec2::new(space::SM, space::XS));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let edit_w = (inner.width() - 120.0).max(80.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut ren.draft)
                    .id_salt(("map2d.rename", &area.id))
                    .char_limit(MAX_AREA_NAME_CHARS)
                    .desired_width(edit_w)
                    .min_size(Vec2::new(60.0, size::INPUT_H_SM)),
            );
            set_a11y(ui, &edit, Role::TextInput, &rename_a11y, None);
            if std::mem::take(&mut ren.focus_input) {
                edit.request_focus();
            }
            if edit.changed() {
                ren.error = None;
            }
            let submitted = theme::text_edit_enter(ui, &edit);
            let validation = validate_name(state, &ren.draft, Some(&area.id));
            let can_save = validation.is_ok();
            let save_btn = ui.add_enabled(
                can_save,
                egui::Button::new(
                    RichText::new(i18n::t(Key::Save))
                        .font(theme::font_semibold(text::CAPTION))
                        .color(if can_save {
                            pal.on_accent
                        } else {
                            pal.text_muted
                        }),
                )
                .fill(if can_save {
                    pal.accent_fill
                } else {
                    pal.bg_hover
                })
                .corner_radius(CornerRadius::same(radius::MD)),
            );
            if save_btn.clicked() || submitted {
                match validate_name(state, &ren.draft, Some(&area.id)) {
                    Ok(clean) => {
                        if clean != current_name {
                            mem.announce(i18n::map_status_renamed_area(&clean));
                            msgs.push(Msg::RenameArea {
                                id: area.id.clone(),
                                name: clean,
                            });
                        }
                        keep = false;
                        mem.schedule_focus(ui.ctx(), MapFocus::Area(area.id.clone()));
                    }
                    Err(err) => {
                        ren.error = Some(err);
                    }
                }
            }
        });
    });
    if keep {
        mem.renaming = Some(ren);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_camera_marker(
    ui: &mut egui::Ui,
    xform: MapTransform,
    live_areas: &[ResolvedAreaRect],
    area_names: &HashMap<&str, &str>,
    cam_id: DeviceId,
    cam_name: &str,
    tile_state: TileState,
    resolved_pos: MapPoint,
    current_area_id: Option<&str>,
    area_name: Option<&str>,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let is_dragging = matches!(
        &mem.drag,
        Some(ActiveDrag::Camera { id, moved: true, .. }) if id == &cam_id
    );
    let world_pos = match &mem.drag {
        Some(ActiveDrag::Camera {
            id,
            current_world,
            moved: true,
            ..
        }) if id == &cam_id => *current_world,
        _ => resolved_pos,
    };

    let screen_center = xform.world_to_screen(world_pos);
    let galley_probe = ui.painter().layout_no_wrap(
        cam_name.to_owned(),
        theme::font_semibold(text::BODY_SM),
        pal.text,
    );
    // 10 (left pad) + 8 (dot) + 6 + 14 (camera icon) + 6 + text + 12 (right pad).
    let marker_w = (galley_probe.size().x + 56.0).clamp(MARKER_MIN_W, MARKER_MAX_W);
    let rect = Rect::from_center_size(screen_center, Vec2::new(marker_w, MARKER_H));

    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("map2d.camera", cam_id.as_str())),
        Sense::click_and_drag(),
    );
    let state_word = tile_state.label();
    let a11y_label = i18n::map_camera_a11y(cam_name, state_word, area_name);
    set_a11y(
        ui,
        &resp,
        Role::Button,
        &a11y_label,
        Some(i18n::t(Key::MapCameraDesc)),
    );
    if mem.focus_target.as_ref() == Some(&MapFocus::Camera(cam_id.clone())) {
        mem.focus_target = None;
        resp.request_focus();
    }

    let fill = if is_dragging || resp.has_focus() {
        pal.accent_soft
    } else if resp.hovered() {
        pal.bg_hover
    } else {
        pal.bg_raised
    };
    let stroke = if is_dragging || resp.has_focus() {
        Stroke::new(2.0, pal.accent)
    } else {
        Stroke::new(1.0, pal.border_strong)
    };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(radius::CONTROL),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    if resp.has_focus() {
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }

    // Status shape + colour (UI DNA: never colour alone — shape + accessible state word).
    let dot_center = Pos2::new(rect.left() + space::MD, rect.center().y);
    match tile_state {
        TileState::Live => {
            p.circle_filled(dot_center, 3.8, pal.success);
        }
        TileState::Connecting | TileState::Waking => {
            p.circle_stroke(dot_center, 3.4, Stroke::new(1.5, pal.warning));
        }
        TileState::Failed | TileState::Alarm => {
            p.circle_filled(dot_center, 4.0, pal.danger);
        }
        TileState::Offline | TileState::Paused => {
            p.circle_stroke(dot_center, 3.4, Stroke::new(1.5, pal.offline));
        }
    }

    let icon_rect = Rect::from_center_size(
        Pos2::new(dot_center.x + 14.0, rect.center().y),
        Vec2::splat(14.0),
    );
    icons::paint(
        p,
        icon_rect,
        Icon::Camera,
        if resp.hovered() || resp.has_focus() || is_dragging {
            pal.text
        } else {
            pal.text_muted
        },
    );

    let text_left = icon_rect.right() + space::S6;
    let max_text_w = (rect.right() - space::SM - text_left).max(20.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        cam_name.to_owned(),
        theme::font_semibold(text::BODY_SM),
        pal.text,
    );
    job.wrap.max_width = max_text_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    p.galley(
        Pos2::new(text_left, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text,
    );

    let tip = match area_name {
        Some(a) => format!("{cam_name} · {state_word} · {a}"),
        None => format!("{cam_name} · {state_word}"),
    };
    let resp = resp.on_hover_text(tip);

    // Keyboard path when focused: Arrow keys move, Enter/Space opens camera.
    if resp.has_focus() {
        lock_arrows(ui, resp.id);
        if let Some((dx, dy, shift, ctrl)) = consume_arrow_delta(ui.ctx()) {
            let step = if ctrl {
                KEY_STEP_COARSE
            } else if shift {
                KEY_STEP_FINE
            } else {
                KEY_STEP
            };
            let candidate = world_pos.translated(dx * step, dy * step);
            let hit_area = area_at_point(live_areas, candidate);
            // An arrow move that would leave all areas stops at the current area's edge instead
            // of silently unassigning the camera.
            let target_area = match (current_area_id, hit_area) {
                (_, Some(hit)) => Some(hit.to_owned()),
                (Some(cur), None) => Some(cur.to_owned()),
                (None, None) => None,
            };
            let next_pos = if let Some(ref tid) = target_area {
                live_areas
                    .iter()
                    .find(|a| a.id == *tid)
                    .map(|a| a.rect.clamp_point_inside(candidate))
                    .unwrap_or(candidate)
            } else {
                candidate
            };
            let target_name = target_area
                .as_deref()
                .and_then(|aid| area_names.get(aid).copied());
            mem.announce(i18n::map_status_moved_cam(cam_name, target_name));
            msgs.push(Msg::MoveCameraOnMap {
                camera: cam_id.clone(),
                pos: next_pos,
                area_id: target_area,
            });
        } else if consume_key(ui.ctx(), egui::Key::Enter) || consume_key(ui.ctx(), egui::Key::Space)
        {
            msgs.push(Msg::OpenCameraFromMap(cam_id.clone()));
            return;
        }
    }

    // Pointer drag to move camera to another area or position.
    if resp.drag_started()
        && let Some(origin) = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| resp.interact_pointer_pos())
    {
        mem.drag = Some(ActiveDrag::Camera {
            id: cam_id.clone(),
            current_world: resolved_pos,
            origin_screen: origin,
            moved: false,
        });
    }
    if resp.dragged()
        && let Some(ActiveDrag::Camera {
            id,
            current_world,
            origin_screen,
            moved,
        }) = &mut mem.drag
        && id == &cam_id
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if (pos - *origin_screen).length() >= DRAG_THRESHOLD_PX {
            *moved = true;
        }
        if *moved {
            let next = xform.screen_to_world(pos);
            if let Some(clean) = next.sanitize() {
                *current_world = clean;
            }
        }
    }
    if resp.drag_stopped()
        && let Some(ActiveDrag::Camera {
            id,
            mut current_world,
            origin_screen,
            mut moved,
        }) = mem.drag.take()
        && id == cam_id
    {
        if let Some(pos) = resp.interact_pointer_pos()
            && (pos - origin_screen).length() >= DRAG_THRESHOLD_PX
        {
            moved = true;
            if let Some(clean) = xform.screen_to_world(pos).sanitize() {
                current_world = clean;
            }
        }
        if moved {
            let target_area = area_at_point(live_areas, current_world).map(ToOwned::to_owned);
            let target_name = target_area
                .as_deref()
                .and_then(|aid| area_names.get(aid).copied());
            mem.announce(i18n::map_status_moved_cam(cam_name, target_name));
            msgs.push(Msg::MoveCameraOnMap {
                camera: cam_id.clone(),
                pos: current_world,
                area_id: target_area,
            });
            return;
        }
    }

    // Plain click (not a drag) opens the camera.
    if resp.clicked() {
        msgs.push(Msg::OpenCameraFromMap(cam_id));
    }
}
