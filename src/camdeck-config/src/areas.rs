//! User-defined camera areas (ADR-0060), multi-signal local auto-grouping, and deterministic
//! 2D sketch map layout persistence (ADR-0060 addendum).
//!
//! An [`Area`] groups cameras by physical location (for example "Garden" or "Front yard").
//! It is distinct from [`crate::model::PresetArea`] / `DetectionArea` (motion-detection grid
//! masks). Each camera belongs to at most one area, in the user's chosen order.

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

use camdeck_core::ids::DeviceId;
use serde::{Deserialize, Serialize};

use crate::map_placement::{WallPlacement, classify};

/// Maximum length of an area name in Unicode scalar values.
pub const MAX_AREA_NAME_CHARS: usize = 64;

/// Logical 2D sketch map canvas width (world units, resolution-independent).
pub const MAP_WORLD_W: f32 = 1000.0;
/// Logical 2D sketch map canvas height (world units, resolution-independent).
pub const MAP_WORLD_H: f32 = 650.0;
/// Outer margin around auto-placed regions on the 2D sketch map.
pub const MAP_PAD: f32 = 32.0;
/// Gap between auto-placed area regions.
pub const MAP_AREA_GAP: f32 = 24.0;
/// Minimum width of a resized area region on the 2D sketch map.
pub const MAP_MIN_AREA_W: f32 = 160.0;
/// Minimum height of a resized area region on the 2D sketch map.
pub const MAP_MIN_AREA_H: f32 = 112.0;
/// Top header reserve inside an area region so auto-placed markers never overlap the title.
pub const MAP_AREA_HEADER_H: f32 = 40.0;
/// Minimum margin from a marker's centre to the edge of the canvas or its area interior.
pub const MAP_MARKER_INSET: f32 = 28.0;
/// Height reserved along the bottom for auto-placed unassigned cameras.
pub const MAP_UNASSIGNED_BAND_H: f32 = 108.0;
/// Margin from the canvas edge that every saved marker point is clamped to.
pub const MAP_POINT_PAD: f32 = 16.0;

/// Saved 2D sketch map point in logical map coordinates (`0..=MAP_WORLD_W`, `0..=MAP_WORLD_H`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapPoint {
    pub x: f32,
    pub y: f32,
}

impl MapPoint {
    /// Rejects non-finite coordinates and clamps to the usable canvas bounds.
    #[must_use]
    pub fn sanitize(self) -> Option<Self> {
        if !self.x.is_finite() || !self.y.is_finite() {
            return None;
        }
        Some(MapPoint {
            x: self.x.clamp(MAP_POINT_PAD, MAP_WORLD_W - MAP_POINT_PAD),
            y: self.y.clamp(MAP_POINT_PAD, MAP_WORLD_H - MAP_POINT_PAD),
        })
    }

    /// Shifts by `(dx, dy)` and clamps within the canvas.
    #[must_use]
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        let moved = MapPoint {
            x: self.x + dx,
            y: self.y + dy,
        };
        moved.sanitize().unwrap_or(self)
    }
}

/// Saved 2D sketch map rectangle for an area in logical map coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl MapRect {
    /// Rejects non-finite values and clamps width, height, and position inside the map canvas.
    #[must_use]
    pub fn sanitize(self) -> Option<Self> {
        if !self.x.is_finite() || !self.y.is_finite() || !self.w.is_finite() || !self.h.is_finite()
        {
            return None;
        }
        let w = self.w.clamp(MAP_MIN_AREA_W, MAP_WORLD_W);
        let h = self.h.clamp(MAP_MIN_AREA_H, MAP_WORLD_H);
        let x = self.x.clamp(0.0, MAP_WORLD_W - w);
        let y = self.y.clamp(0.0, MAP_WORLD_H - h);
        Some(MapRect { x, y, w, h })
    }

    #[must_use]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    #[must_use]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    #[must_use]
    pub fn contains(self, p: MapPoint) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }

    #[must_use]
    pub fn overlaps(self, other: MapRect) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }

    /// Moves the rectangle by `(dx, dy)` inside canvas bounds; returns it and the delta applied.
    #[must_use]
    pub fn translate(self, dx: f32, dy: f32) -> (Self, f32, f32) {
        let base = self.sanitize().unwrap_or(MapRect {
            x: MAP_PAD,
            y: MAP_PAD,
            w: MAP_MIN_AREA_W,
            h: MAP_MIN_AREA_H,
        });
        let next = MapRect {
            x: (base.x + dx).clamp(0.0, MAP_WORLD_W - base.w),
            y: (base.y + dy).clamp(0.0, MAP_WORLD_H - base.h),
            w: base.w,
            h: base.h,
        };
        (next, next.x - base.x, next.y - base.y)
    }

    /// Resizes the rectangle to `(w, h)` keeping its top-left corner anchored inside bounds.
    #[must_use]
    pub fn resize(self, w: f32, h: f32) -> Self {
        let base = self.sanitize().unwrap_or(MapRect {
            x: MAP_PAD,
            y: MAP_PAD,
            w: MAP_MIN_AREA_W,
            h: MAP_MIN_AREA_H,
        });
        let max_w = (MAP_WORLD_W - base.x).max(MAP_MIN_AREA_W);
        let max_h = (MAP_WORLD_H - base.y).max(MAP_MIN_AREA_H);
        let nw = w.clamp(MAP_MIN_AREA_W, max_w);
        let nh = h.clamp(MAP_MIN_AREA_H, max_h);
        MapRect {
            x: base.x.min(MAP_WORLD_W - nw),
            y: base.y.min(MAP_WORLD_H - nh),
            w: nw,
            h: nh,
        }
    }

    /// Clamps a camera marker position into the interior below the area's title header.
    #[must_use]
    pub fn clamp_point_inside(self, p: MapPoint) -> MapPoint {
        let inset_x = MAP_MARKER_INSET.min(self.w * 0.35);
        let top = (self.y + MAP_AREA_HEADER_H).min(self.bottom() - 12.0);
        let bottom = (self.bottom() - 18.0).max(top);
        let left = (self.x + inset_x).min(self.right() - inset_x);
        let right = (self.right() - inset_x).max(left);
        MapPoint {
            x: p.x.clamp(left, right),
            y: p.y.clamp(top, bottom),
        }
    }
}

/// One user-defined camera area persisted in `<DataDir>\config.toml` (ADR-0060).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub cameras: Vec<DeviceId>,
    /// Saved sketch rectangle (v2 schema, ADR-0060 addendum); `None` auto-lays out until moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_rect: Option<MapRect>,
}

/// Cleans a user-entered area name: drops control characters, collapses interior whitespace,
/// trims leading/trailing whitespace, and caps length at [`MAX_AREA_NAME_CHARS`].
/// Returns `None` when the cleaned name is empty.
#[must_use]
pub fn clean_area_name(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed: String = out.trim().chars().take(MAX_AREA_NAME_CHARS).collect();
    let trimmed = trimmed.trim_end().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Enforces all invariants on a list of areas:
/// - blank ids and blank names are dropped,
/// - duplicate area ids keep the first entry,
/// - each `DeviceId` appears at most once across all areas (first area in order wins),
/// - camera order within each area is preserved,
/// - invalid/non-finite `map_rect` values are dropped while valid ones are clamped to bounds.
#[must_use]
pub fn sanitize_areas(areas: Vec<Area>) -> Vec<Area> {
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_cameras: HashSet<DeviceId> = HashSet::new();
    let mut out = Vec::with_capacity(areas.len());

    for area in areas {
        let id = area.id.trim().to_owned();
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }
        let Some(name) = clean_area_name(&area.name) else {
            continue;
        };
        let mut cameras = Vec::with_capacity(area.cameras.len());
        for cam in area.cameras {
            if cam.as_str().trim().is_empty() {
                continue;
            }
            if seen_cameras.insert(cam.clone()) {
                cameras.push(cam);
            }
        }
        let map_rect = area.map_rect.and_then(MapRect::sanitize);
        out.push(Area {
            id,
            name,
            cameras,
            map_rect,
        });
    }
    out
}

/// Input for one area when computing the deterministic 2D sketch map layout.
#[derive(Clone, Debug)]
pub struct AreaLayoutInput<'a> {
    pub id: &'a str,
    pub cameras: &'a [DeviceId],
    pub saved_rect: Option<MapRect>,
}

/// Resolved logical rectangle for one area on the 2D sketch map.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAreaRect {
    pub id: String,
    pub rect: MapRect,
    pub is_custom: bool,
}

/// Resolved logical position for one canonical camera marker on the 2D sketch map.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedCameraPos {
    pub id: DeviceId,
    pub area_id: Option<String>,
    pub pos: MapPoint,
    pub is_custom: bool,
}

/// Complete deterministic 2D sketch map layout in logical world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMapLayout {
    pub areas: Vec<ResolvedAreaRect>,
    pub cameras: Vec<ResolvedCameraPos>,
    pub unassigned_band: Option<MapRect>,
}

/// Computes a deterministic, non-overlapping 2D sketch map layout for areas and canonical cameras.
///
/// - Areas with a valid `saved_rect` keep their saved position and size.
/// - Areas without `saved_rect` are placed into a clean, evenly proportioned grid inside the
///   canvas, skipping grid slots that overlap already-saved areas when free slots exist.
/// - Cameras keep a valid saved [`MapPoint`] unless it lies outside their area and inside another:
///   nothing prunes markers (ADR-0078 §1a), so that one is stale from an earlier area.
/// - Cameras without a saved position are deterministically placed in an even sub-grid inside
///   their area (below the area title header), or evenly spaced along the bottom unassigned band.
#[must_use]
pub fn compute_map_layout(
    areas: &[AreaLayoutInput<'_>],
    unassigned: &[DeviceId],
    saved_cameras: &BTreeMap<String, MapPoint>,
) -> ResolvedMapLayout {
    let has_auto_unassigned = unassigned.iter().any(|id| {
        !saved_cameras
            .get(id.as_str())
            .is_some_and(|p| p.sanitize().is_some())
    });

    let unassigned_band = if has_auto_unassigned || (!unassigned.is_empty() && areas.is_empty()) {
        Some(MapRect {
            x: MAP_PAD,
            y: MAP_WORLD_H - MAP_PAD - MAP_UNASSIGNED_BAND_H,
            w: MAP_WORLD_W - 2.0 * MAP_PAD,
            h: MAP_UNASSIGNED_BAND_H,
        })
    } else {
        None
    };

    let area_top = MAP_PAD;
    let area_bottom = match unassigned_band {
        Some(band) => band.y - MAP_AREA_GAP,
        None => MAP_WORLD_H - MAP_PAD,
    };
    let avail_w = (MAP_WORLD_W - 2.0 * MAP_PAD).max(MAP_MIN_AREA_W);
    let avail_h = (area_bottom - area_top).max(MAP_MIN_AREA_H);

    // Pre-collect sanitized saved rects so auto-placed areas never overlap them.
    let fixed_rects: Vec<MapRect> = areas
        .iter()
        .filter_map(|a| a.saved_rect.and_then(MapRect::sanitize))
        .collect();
    let auto_count = areas.len().saturating_sub(fixed_rects.len());
    let auto_slots = place_auto_areas(
        areas.len(),
        auto_count,
        MAP_PAD,
        area_top,
        avail_w,
        avail_h,
        &fixed_rects,
    );

    let mut auto_iter = auto_slots.into_iter();
    let mut resolved_areas = Vec::with_capacity(areas.len());
    for area in areas {
        if let Some(saved) = area.saved_rect.and_then(MapRect::sanitize) {
            resolved_areas.push(ResolvedAreaRect {
                id: area.id.to_owned(),
                rect: saved,
                is_custom: true,
            });
        } else {
            let rect = auto_iter.next().unwrap_or(MapRect {
                x: MAP_PAD,
                y: area_top,
                w: MAP_MIN_AREA_W,
                h: MAP_MIN_AREA_H,
            });
            resolved_areas.push(ResolvedAreaRect {
                id: area.id.to_owned(),
                rect,
                is_custom: false,
            });
        }
    }

    let mut resolved_cameras = Vec::new();

    // Place cameras inside their assigned areas.
    for (area, resolved) in areas.iter().zip(&resolved_areas) {
        let stale = |p: &MapPoint| {
            classify(resolved.rect, *p) == WallPlacement::Outside
                && area_at_point(&resolved_areas, *p).is_some()
        };
        let saved: Vec<Option<MapPoint>> = area
            .cameras
            .iter()
            .map(|c| saved_cameras.get(c.as_str()).and_then(|p| p.sanitize()))
            .map(|p| p.filter(|p| !stale(p)))
            .collect();
        let auto_count = saved.iter().filter(|p| p.is_none()).count();
        let auto_cols = match auto_count {
            0..=1 => 1,
            2..=4 => 2,
            _ => (auto_count as f32).sqrt().ceil() as usize,
        };
        let auto_rows = auto_count.max(1).div_ceil(auto_cols);

        let r = resolved.rect;
        let inner_left = r.x + MAP_MARKER_INSET.min(r.w * 0.25);
        let inner_right = (r.right() - MAP_MARKER_INSET.min(r.w * 0.25)).max(inner_left);
        let inner_top = (r.y + MAP_AREA_HEADER_H + 10.0).min(r.bottom() - 16.0);
        let inner_bottom = (r.bottom() - 18.0).max(inner_top);

        let mut auto_cursor = 0usize;
        for (cam_id, saved) in area.cameras.iter().zip(saved) {
            if let Some(saved) = saved {
                resolved_cameras.push(ResolvedCameraPos {
                    id: cam_id.clone(),
                    area_id: Some(area.id.to_owned()),
                    pos: saved,
                    is_custom: true,
                });
            } else {
                let col = auto_cursor % auto_cols;
                let row = auto_cursor / auto_cols;
                auto_cursor += 1;
                let fx = (col as f32 + 0.5) / auto_cols as f32;
                let fy = (row as f32 + 0.5) / auto_rows as f32;
                let pos = MapPoint {
                    x: inner_left + fx * (inner_right - inner_left),
                    y: inner_top + fy * (inner_bottom - inner_top),
                };
                resolved_cameras.push(ResolvedCameraPos {
                    id: cam_id.clone(),
                    area_id: Some(area.id.to_owned()),
                    pos: r.clamp_point_inside(pos),
                    is_custom: false,
                });
            }
        }
    }

    // Place unassigned cameras either at their saved map point or evenly in the unassigned band.
    let band = unassigned_band.unwrap_or(MapRect {
        x: MAP_PAD,
        y: MAP_WORLD_H - MAP_PAD - MAP_UNASSIGNED_BAND_H,
        w: MAP_WORLD_W - 2.0 * MAP_PAD,
        h: MAP_UNASSIGNED_BAND_H,
    });
    let auto_unassigned_count = unassigned
        .iter()
        .filter(|id| {
            saved_cameras
                .get(id.as_str())
                .and_then(|p| p.sanitize())
                .is_none()
        })
        .count();
    let mut auto_cursor = 0usize;
    for cam_id in unassigned {
        if let Some(saved) = saved_cameras
            .get(cam_id.as_str())
            .and_then(|p| p.sanitize())
        {
            resolved_cameras.push(ResolvedCameraPos {
                id: cam_id.clone(),
                area_id: None,
                pos: saved,
                is_custom: true,
            });
        } else {
            let fx = (auto_cursor as f32 + 0.5) / auto_unassigned_count.max(1) as f32;
            auto_cursor += 1;
            let inner_left = band.x + MAP_MARKER_INSET;
            let inner_right = (band.right() - MAP_MARKER_INSET).max(inner_left);
            let pos = MapPoint {
                x: inner_left + fx * (inner_right - inner_left),
                y: band.y + MAP_AREA_HEADER_H + (band.h - MAP_AREA_HEADER_H) * 0.5,
            };
            resolved_cameras.push(ResolvedCameraPos {
                id: cam_id.clone(),
                area_id: None,
                pos: pos.sanitize().unwrap_or(pos),
                is_custom: false,
            });
        }
    }

    ResolvedMapLayout {
        areas: resolved_areas,
        cameras: resolved_cameras,
        unassigned_band,
    }
}

/// Deterministically places `auto_count` unpositioned areas inside `[left..left+avail_w]` x
/// `[top..top+avail_h]` without overlapping any `fixed_rects` or each other.
///
/// Grows the grid past the initial `(cols, rows)` when there are >9 areas or when saved areas
/// block baseline grid cells, and falls back to a deterministic free-space scan if saved areas
/// create an irregular L-shaped region.
fn place_auto_areas(
    total_areas: usize,
    auto_count: usize,
    left: f32,
    top: f32,
    avail_w: f32,
    avail_h: f32,
    fixed_rects: &[MapRect],
) -> Vec<MapRect> {
    if auto_count == 0 {
        return Vec::new();
    }

    let base_cols = match total_areas {
        0..=1 => 1,
        2..=4 => 2,
        5..=9 => 3,
        _ => (total_areas as f32).sqrt().ceil() as usize,
    };
    let base_rows = total_areas.max(1).div_ceil(base_cols);

    // Try progressively larger grids while keeping cells >= MIN_AREA when possible, then allow
    // tighter cells if an extreme number of areas exceeds the nominal minimum-size capacity.
    for enforce_min in [true, false] {
        let min_gap = if enforce_min { 8.0 } else { 4.0 };
        let max_cols = if enforce_min {
            ((avail_w + min_gap) / (MAP_MIN_AREA_W + min_gap)).floor() as usize
        } else {
            (auto_count + fixed_rects.len()).max(base_cols)
        }
        .max(1);
        let max_rows = if enforce_min {
            ((avail_h + min_gap) / (MAP_MIN_AREA_H + min_gap)).floor() as usize
        } else {
            (auto_count + fixed_rects.len()).max(base_rows)
        }
        .max(1);

        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for rows in 1..=max_rows {
            for cols in 1..=max_cols {
                if cols * rows >= auto_count {
                    candidates.push((cols, rows));
                }
            }
        }
        // Prefer the baseline (base_cols, base_rows) first, then smallest total slot count and
        // aspect ratio closest to the canvas (~1.5:1) so layouts stay balanced and deterministic.
        candidates.sort_by_key(|&(c, r)| {
            let is_base = usize::from(!(c == base_cols && r == base_rows));
            let aspect_penalty = (c as i32 * 2 - r as i32 * 3).unsigned_abs() as usize;
            (is_base, c * r, aspect_penalty, c)
        });

        for (cols, rows) in candidates {
            let free = free_grid_slots(
                cols,
                rows,
                left,
                top,
                avail_w,
                avail_h,
                min_gap,
                enforce_min,
                fixed_rects,
            );
            if free.len() >= auto_count {
                return free.into_iter().take(auto_count).collect();
            }
        }
    }

    // Fallback for heavily fragmented canvases (e.g. oversized saved areas leaving irregular gaps):
    // greedily scan free rects on a fine deterministic grid without overlapping any placed rect.
    let mut placed: Vec<MapRect> = fixed_rects.to_vec();
    let mut out = Vec::with_capacity(auto_count);
    let step = 12.0;
    let sizes = [
        (MAP_MIN_AREA_W, MAP_MIN_AREA_H),
        (120.0, 88.0),
        (96.0, 72.0),
        (64.0, 48.0),
    ];
    for _ in 0..auto_count {
        let mut chosen = None;
        'sizes: for (w, h) in sizes {
            let max_x = left + (avail_w - w).max(0.0);
            let max_y = top + (avail_h - h).max(0.0);
            let mut y = top;
            while y <= max_y + 0.5 {
                let mut x = left;
                while x <= max_x + 0.5 {
                    let cand = MapRect { x, y, w, h };
                    if !placed.iter().any(|p| p.overlaps(cand)) {
                        chosen = Some(cand);
                        break 'sizes;
                    }
                    x += step;
                }
                y += step;
            }
        }
        let rect = chosen.unwrap_or(MapRect {
            x: left,
            y: top,
            w: MAP_MIN_AREA_W,
            h: MAP_MIN_AREA_H,
        });
        placed.push(rect);
        out.push(rect);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn free_grid_slots(
    cols: usize,
    rows: usize,
    left: f32,
    top: f32,
    avail_w: f32,
    avail_h: f32,
    min_gap: f32,
    enforce_min: bool,
    fixed_rects: &[MapRect],
) -> Vec<MapRect> {
    let gap_x = if cols > 1 {
        let max_fit_gap = (avail_w - cols as f32 * MAP_MIN_AREA_W) / (cols - 1) as f32;
        if max_fit_gap >= MAP_AREA_GAP {
            MAP_AREA_GAP
        } else {
            max_fit_gap.clamp(min_gap, MAP_AREA_GAP)
        }
    } else {
        0.0
    };
    let gap_y = if rows > 1 {
        let max_fit_gap = (avail_h - rows as f32 * MAP_MIN_AREA_H) / (rows - 1) as f32;
        if max_fit_gap >= MAP_AREA_GAP {
            MAP_AREA_GAP
        } else {
            max_fit_gap.clamp(min_gap, MAP_AREA_GAP)
        }
    } else {
        0.0
    };

    let cell_w = (avail_w - gap_x * cols.saturating_sub(1) as f32) / cols as f32;
    let cell_h = (avail_h - gap_y * rows.saturating_sub(1) as f32) / rows as f32;
    if cell_w <= 0.0 || cell_h <= 0.0 {
        return Vec::new();
    }
    if enforce_min && (cell_w + 0.01 < MAP_MIN_AREA_W || cell_h + 0.01 < MAP_MIN_AREA_H) {
        return Vec::new();
    }

    let mut free = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let rect = MapRect {
                x: left + col as f32 * (cell_w + gap_x),
                y: top + row as f32 * (cell_h + gap_y),
                w: cell_w,
                h: cell_h,
            };
            if !fixed_rects.iter().any(|fixed| fixed.overlaps(rect)) {
                free.push(rect);
            }
        }
    }
    free
}

/// Returns the topmost area ID containing `point`, if any.
#[must_use]
pub fn area_at_point(areas: &[ResolvedAreaRect], point: MapPoint) -> Option<&str> {
    areas
        .iter()
        .rev()
        .find(|a| a.rect.contains(point))
        .map(|a| a.id.as_str())
}

/// Local signal that produced an [`AreaSuggestion`] (no cloud calls, no image comparison).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SuggestionReason {
    /// Two or more unassigned cameras share a saved legacy `[[camera]] group` label.
    LegacyGroup,
    /// Two or more unassigned cameras share leading place words in their camera names.
    CameraName,
    /// Two or more unassigned cameras share the same private local subnet (LAN `/24` or ULA `/64`).
    LocalNetwork,
    /// Two or more unassigned cameras belong to the same cloud bridge / account.
    SharedAccount,
    /// Two or more unassigned cameras sit close together on the built site map (never saved).
    NearOnMap,
}

/// One camera input to [`suggest_areas`]: canonical device id and display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraNameInput {
    pub id: DeviceId,
    pub name: String,
}

/// Full local-signal input for [`suggest_areas_from_signals`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraSignalInput {
    pub id: DeviceId,
    pub name: String,
    /// Legacy `[[camera]] group` string, if any.
    pub legacy_group: Option<String>,
    /// Opaque private-LAN subnet bucket key (never displayed verbatim), if known.
    pub network_key: Option<String>,
    /// Opaque cloud bridge/account bucket key, if known.
    pub account_key: Option<String>,
    /// Human-friendly non-sensitive bridge/account label (e.g. `"EZVIZ"`, `"Imou"`).
    pub account_label: Option<String>,
}

/// A suggested area derived from local signals (never applied silently).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaSuggestion {
    /// Suggested display name (e.g. `"Garden"`).
    pub name: String,
    /// Ordered canonical camera ids to place in the area (always at least 2).
    pub cameras: Vec<DeviceId>,
    /// Local signal that produced this suggestion.
    pub reason: SuggestionReason,
}

/// Extracts an opaque local-subnet grouping key from a camera's `host` when it is a private
/// or link-local IP address (RFC 1918 / link-local IPv4 `/24`, ULA / link-local IPv6 `/64`).
///
/// Returns `None` for hostnames, loopback, public IPs, and documentation ranges (e.g. `192.0.2.x`).
/// The returned key is for internal bucketing only and must never be shown verbatim to users or
/// written to logs.
#[must_use]
pub fn private_subnet_key(host: &str) -> Option<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ip_str = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next()?
    } else if trimmed.matches(':').count() == 1 {
        // IPv4 with trailing :port
        trimmed.split(':').next()?
    } else {
        trimmed
    };
    let ip: IpAddr = ip_str.parse().ok()?;
    match ip {
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => {
            let [a, b, c, _] = v4.octets();
            Some(format!("v4:{a}.{b}.{c}"))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            let is_ula = (s[0] & 0xfe00) == 0xfc00;
            let is_ll = (s[0] & 0xffc0) == 0xfe80;
            (is_ula || is_ll).then(|| format!("v6:{:x}:{:x}:{:x}:{:x}", s[0], s[1], s[2], s[3]))
        }
        _ => None,
    }
}

/// Generic camera/vendor/stream words that should never become an area name on their own,
/// and should be stripped when leading or trailing a shared camera-name prefix.
const GENERIC_WORDS: &[&str] = &[
    "cam",
    "camera",
    "cameras",
    "ipc",
    "ip",
    "ipcam",
    "ch",
    "channel",
    "dev",
    "device",
    "ezviz",
    "imou",
    "hikvision",
    "dahua",
    "onvif",
    "rtsp",
    "hd",
    "sd",
    "main",
    "sub",
    "no",
    "num",
    "new",
    "default",
];

fn is_generic_word(lower: &str) -> bool {
    GENERIC_WORDS.contains(&lower)
}

/// Tokenizes a camera name into words, splitting on non-alphanumeric characters and separating
/// trailing ASCII digits attached to a multi-letter word (e.g. `"Garden1"` -> `["Garden", "1"]`).
/// Leading generic camera words (e.g. `"Cam Garden 1"` -> `["Garden", "1"]`) are trimmed when
/// non-generic words follow.
fn tokenize_camera_name(name: &str) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            push_split_trailing_digits(&current, &mut raw);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_split_trailing_digits(&current, &mut raw);
    }

    // Drop leading generic words (e.g. "Cam Garden 1" -> "Garden 1").
    let first_non_generic = raw
        .iter()
        .position(|w| !is_generic_word(&w.to_lowercase()))
        .unwrap_or(raw.len());
    raw.drain(..first_non_generic);
    raw
}

fn push_split_trailing_digits(token: &str, out: &mut Vec<String>) {
    let split_idx = token
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .last()
        .map(|(i, _)| i);
    if let Some(idx) = split_idx
        && idx > 0
    {
        let head = &token[..idx];
        let tail = &token[idx..];
        // Split only when the prefix is purely alphabetic and at least 2 letters long,
        // so model codes like "H8c" stay intact while "Garden1" / "Sân2" split cleanly.
        if head.chars().count() >= 2 && head.chars().all(char::is_alphabetic) {
            out.push(head.to_owned());
            out.push(tail.to_owned());
            return;
        }
    }
    out.push(token.to_owned());
}

/// Trims trailing generic camera words from a candidate prefix and validates that the remaining
/// words form a meaningful area name (not empty, not purely numeric, at least 2 letters total,
/// and not made solely of generic words).
fn clean_prefix_tokens(tokens: &[String]) -> Option<&[String]> {
    let mut end = tokens.len();
    while end > 0 && is_generic_word(&tokens[end - 1].to_lowercase()) {
        end -= 1;
    }
    let slice = &tokens[..end];
    if slice.is_empty() {
        return None;
    }
    let alpha_count: usize = slice
        .iter()
        .flat_map(|w| w.chars())
        .filter(|ch| ch.is_alphabetic())
        .count();
    if alpha_count < 2 {
        return None;
    }
    if slice.iter().all(|w| is_generic_word(&w.to_lowercase())) {
        return None;
    }
    Some(slice)
}

fn normalized_key(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

fn pick_display_name(candidates: &[String]) -> String {
    // Prefer the first spelling that contains an uppercase letter (e.g. "Garden" over "garden"),
    // falling back to the earliest camera's spelling.
    candidates
        .iter()
        .find(|s| s.chars().any(char::is_uppercase))
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or_default()
}

fn unique_suggested_name(base: &str, taken: &mut HashSet<String>) -> Option<String> {
    let clean = clean_area_name(base)?;
    if taken.insert(clean.to_lowercase()) {
        return Some(clean);
    }
    for n in 2..=99 {
        let candidate = clean_area_name(&format!("{clean} {n}"))?;
        if taken.insert(candidate.to_lowercase()) {
            return Some(candidate);
        }
    }
    None
}

/// Suggests camera areas purely from shared leading words in camera names
/// (for example `"Garden 1"`, `"Garden 2"` -> `"Garden"`).
#[must_use]
pub fn suggest_areas(cameras: &[CameraNameInput], existing_areas: &[Area]) -> Vec<AreaSuggestion> {
    let signals: Vec<CameraSignalInput> = cameras
        .iter()
        .map(|c| CameraSignalInput {
            id: c.id.clone(),
            name: c.name.clone(),
            legacy_group: None,
            network_key: None,
            account_key: None,
            account_label: None,
        })
        .collect();
    suggest_areas_from_signals(&signals, existing_areas)
}

/// Suggests camera areas from all local signals already available in Peeper (no cloud calls,
/// no network scan, no image comparison; never applied silently):
///
/// 1. **Legacy saved group** (`SuggestionReason::LegacyGroup`): ≥2 unassigned cameras with the
///    same non-empty `[[camera]] group` label.
/// 2. **Shared camera-name prefix** (`SuggestionReason::CameraName`): ADR-0060 longest shared
///    valid word prefix (e.g. `"Garden 1"` + `"Garden 2"` → `"Garden"`).
/// 3. **Same local subnet** (`SuggestionReason::LocalNetwork`): ≥2 remaining unassigned cameras
///    on the same private LAN subnet, named `"Local network"` (never exposes IP addresses).
/// 4. **Same cloud account / home** (`SuggestionReason::SharedAccount`): ≥2 remaining unassigned
///    cameras under the same bridge account, named from the non-sensitive account/provider label.
///
/// Every camera appears in at most one suggestion, every suggestion contains at least 2 cameras,
/// and results are ordered deterministically by earliest camera index.
#[must_use]
pub fn suggest_areas_from_signals(
    cameras: &[CameraSignalInput],
    existing_areas: &[Area],
) -> Vec<AreaSuggestion> {
    let assigned: HashSet<&DeviceId> = existing_areas
        .iter()
        .flat_map(|a| a.cameras.iter())
        .collect();
    let mut taken_names: HashSet<String> = existing_areas
        .iter()
        .filter_map(|a| clean_area_name(&a.name).map(|n| n.to_lowercase()))
        .collect();

    let mut seen_input: HashSet<&DeviceId> = HashSet::new();
    struct Entry<'a> {
        index: usize,
        input: &'a CameraSignalInput,
        tokens: Vec<String>,
    }
    let entries: Vec<Entry<'_>> = cameras
        .iter()
        .filter(|c| !assigned.contains(&c.id) && seen_input.insert(&c.id))
        .enumerate()
        .map(|(index, input)| Entry {
            index,
            input,
            tokens: tokenize_camera_name(&input.name),
        })
        .collect();

    if entries.len() < 2 {
        return Vec::new();
    }

    let mut claimed = vec![false; entries.len()];
    let mut found: Vec<(usize, AreaSuggestion)> = Vec::new();

    // Pass 1: Shared legacy camera.group labels.
    {
        let mut buckets: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if let Some(raw) = entry.input.legacy_group.as_deref()
                && let Some(clean) = clean_area_name(raw)
            {
                let key = clean.to_lowercase();
                if !taken_names.contains(&key) {
                    buckets.entry(key).or_default().push((i, clean));
                }
            }
        }
        struct LegacyGroupBucket {
            first: usize,
            key: String,
            members: Vec<(usize, String)>,
        }
        let mut groups: Vec<LegacyGroupBucket> = buckets
            .into_iter()
            .filter(|(_, m)| m.len() >= 2)
            .map(|(key, members)| {
                let first = members
                    .iter()
                    .map(|(i, _)| entries[*i].index)
                    .min()
                    .unwrap_or(0);
                LegacyGroupBucket {
                    first,
                    key,
                    members,
                }
            })
            .collect();
        groups.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.key.cmp(&b.key)));
        for LegacyGroupBucket {
            first,
            key,
            members,
        } in groups
        {
            let free: Vec<(usize, String)> =
                members.into_iter().filter(|(i, _)| !claimed[*i]).collect();
            if free.len() < 2 || !taken_names.insert(key) {
                continue;
            }
            let spellings: Vec<String> = free.iter().map(|(_, s)| s.clone()).collect();
            let name = pick_display_name(&spellings);
            let mut cam_ids = Vec::with_capacity(free.len());
            for (i, _) in free {
                claimed[i] = true;
                cam_ids.push(entries[i].input.id.clone());
            }
            found.push((
                first,
                AreaSuggestion {
                    name,
                    cameras: cam_ids,
                    reason: SuggestionReason::LegacyGroup,
                },
            ));
        }
    }

    // Pass 2: Shared camera-name leading word prefixes (longest valid prefix first).
    let max_len = entries
        .iter()
        .enumerate()
        .filter(|(i, _)| !claimed[*i])
        .map(|(_, e)| e.tokens.len())
        .max()
        .unwrap_or(0);
    for len in (1..=max_len).rev() {
        let mut buckets: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if claimed[i] || entry.tokens.len() < len {
                continue;
            }
            let Some(prefix) = clean_prefix_tokens(&entry.tokens[..len]) else {
                continue;
            };
            if prefix.len() != len {
                continue;
            }
            let key = normalized_key(prefix);
            if taken_names.contains(&key) {
                continue;
            }
            let Some(display) = clean_area_name(&prefix.join(" ")) else {
                continue;
            };
            buckets.entry(key).or_default().push((i, display));
        }

        struct CandidateGroup {
            first: usize,
            key: String,
            members: Vec<(usize, String)>,
        }

        let mut groups: Vec<CandidateGroup> = buckets
            .into_iter()
            .filter(|(_, members)| members.len() >= 2)
            .map(|(key, members)| {
                let first = members
                    .iter()
                    .map(|(i, _)| entries[*i].index)
                    .min()
                    .unwrap_or(0);
                CandidateGroup {
                    first,
                    key,
                    members,
                }
            })
            .collect();
        groups.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.key.cmp(&b.key)));

        for CandidateGroup {
            first,
            key,
            members,
        } in groups
        {
            let still_free: Vec<(usize, String)> =
                members.into_iter().filter(|(i, _)| !claimed[*i]).collect();
            if still_free.len() < 2 || !taken_names.insert(key) {
                continue;
            }
            let spellings: Vec<String> = still_free.iter().map(|(_, s)| s.clone()).collect();
            let name = pick_display_name(&spellings);
            let mut cam_ids = Vec::with_capacity(still_free.len());
            for (i, _) in still_free {
                claimed[i] = true;
                cam_ids.push(entries[i].input.id.clone());
            }
            found.push((
                first,
                AreaSuggestion {
                    name,
                    cameras: cam_ids,
                    reason: SuggestionReason::CameraName,
                },
            ));
        }
    }

    // Pass 3: Same private local network subnet (never displays IP addresses).
    {
        let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if claimed[i] {
                continue;
            }
            if let Some(net) = entry.input.network_key.as_deref()
                && !net.trim().is_empty()
            {
                buckets.entry(net.to_owned()).or_default().push(i);
            }
        }
        let mut groups: Vec<(usize, String, Vec<usize>)> = buckets
            .into_iter()
            .filter(|(_, m)| m.len() >= 2)
            .map(|(key, m)| {
                let first = m.iter().map(|&i| entries[i].index).min().unwrap_or(0);
                (first, key, m)
            })
            .collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (first, _, members) in groups {
            let free: Vec<usize> = members.into_iter().filter(|&i| !claimed[i]).collect();
            if free.len() < 2 {
                continue;
            }
            let Some(name) = unique_suggested_name("Local network", &mut taken_names) else {
                continue;
            };
            let mut cam_ids = Vec::with_capacity(free.len());
            for i in free {
                claimed[i] = true;
                cam_ids.push(entries[i].input.id.clone());
            }
            found.push((
                first,
                AreaSuggestion {
                    name,
                    cameras: cam_ids,
                    reason: SuggestionReason::LocalNetwork,
                },
            ));
        }
    }

    // Pass 4: Same cloud account / home (uses friendly non-sensitive label).
    {
        let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if claimed[i] {
                continue;
            }
            if let Some(acc) = entry.input.account_key.as_deref()
                && !acc.trim().is_empty()
            {
                buckets.entry(acc.to_owned()).or_default().push(i);
            }
        }
        let mut groups: Vec<(usize, String, Vec<usize>)> = buckets
            .into_iter()
            .filter(|(_, m)| m.len() >= 2)
            .map(|(key, m)| {
                let first = m.iter().map(|&i| entries[i].index).min().unwrap_or(0);
                (first, key, m)
            })
            .collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (first, _, members) in groups {
            let free: Vec<usize> = members.into_iter().filter(|&i| !claimed[i]).collect();
            if free.len() < 2 {
                continue;
            }
            let base = free
                .iter()
                .find_map(|&i| {
                    entries[i]
                        .input
                        .account_label
                        .as_deref()
                        .and_then(clean_area_name)
                })
                .map(|lbl| {
                    let lower = lbl.to_lowercase();
                    if lower.contains("account") || lower.contains("home") {
                        lbl
                    } else {
                        format!("{lbl} home")
                    }
                })
                .unwrap_or_else(|| "Shared account".to_owned());
            let Some(name) = unique_suggested_name(&base, &mut taken_names) else {
                continue;
            };
            let mut cam_ids = Vec::with_capacity(free.len());
            for i in free {
                claimed[i] = true;
                cam_ids.push(entries[i].input.id.clone());
            }
            found.push((
                first,
                AreaSuggestion {
                    name,
                    cameras: cam_ids,
                    reason: SuggestionReason::SharedAccount,
                },
            ));
        }
    }

    found.sort_by_key(|(first, _)| *first);
    found.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(id: &str, name: &str) -> CameraNameInput {
        CameraNameInput {
            id: DeviceId::new(id),
            name: name.to_owned(),
        }
    }

    fn sig(id: &str, name: &str) -> CameraSignalInput {
        CameraSignalInput {
            id: DeviceId::new(id),
            name: name.to_owned(),
            legacy_group: None,
            network_key: None,
            account_key: None,
            account_label: None,
        }
    }

    #[test]
    fn clean_area_name_trims_collapses_spaces_and_strips_controls() {
        assert_eq!(
            clean_area_name("  Garden \t  East \n "),
            Some("Garden East".into())
        );
        assert_eq!(clean_area_name("Garden\tEast"), Some("Garden East".into()));
        assert_eq!(clean_area_name("Garden\x00East"), Some("GardenEast".into()));
        assert_eq!(clean_area_name("Sân vườn"), Some("Sân vườn".into()));
        assert_eq!(clean_area_name("   \t\r\n  "), None);
        assert_eq!(clean_area_name(""), None);
        let long = "a".repeat(100);
        assert_eq!(
            clean_area_name(&long).unwrap().chars().count(),
            MAX_AREA_NAME_CHARS
        );
    }

    #[test]
    fn sanitize_areas_enforces_unique_ids_names_and_single_area_per_camera() {
        let areas = sanitize_areas(vec![
            Area {
                id: "  ".into(),
                name: "Blank id".into(),
                cameras: vec![DeviceId::new("lan:1")],
                map_rect: None,
            },
            Area {
                id: "area:1".into(),
                name: "  Garden  ".into(),
                cameras: vec![
                    DeviceId::new("lan:1"),
                    DeviceId::new("lan:2"),
                    DeviceId::new("lan:1"), // duplicate in same area
                    DeviceId::new("  "),    // blank id
                ],
                map_rect: Some(MapRect {
                    x: -20.0,
                    y: 40.0,
                    w: 10.0,
                    h: 200.0,
                }),
            },
            Area {
                id: "area:1".into(), // duplicate area id
                name: "Duplicate id".into(),
                cameras: vec![DeviceId::new("lan:3")],
                map_rect: None,
            },
            Area {
                id: "area:2".into(),
                name: "   ".into(), // blank name
                cameras: vec![DeviceId::new("lan:3")],
                map_rect: None,
            },
            Area {
                id: "area:3".into(),
                name: "Front".into(),
                cameras: vec![
                    DeviceId::new("lan:2"), // already owned by area:1
                    DeviceId::new("lan:3"),
                ],
                map_rect: Some(MapRect {
                    x: f32::NAN,
                    y: 0.0,
                    w: 200.0,
                    h: 150.0,
                }),
            },
        ]);

        assert_eq!(
            areas,
            vec![
                Area {
                    id: "area:1".into(),
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    map_rect: Some(MapRect {
                        x: 0.0,
                        y: 40.0,
                        w: MAP_MIN_AREA_W,
                        h: 200.0,
                    }),
                },
                Area {
                    id: "area:3".into(),
                    name: "Front".into(),
                    cameras: vec![DeviceId::new("lan:3")],
                    map_rect: None,
                },
            ]
        );
    }

    #[test]
    fn suggests_garden_from_numbered_camera_names() {
        let cams = vec![
            cam("lan:1", "Garden 1"),
            cam("lan:2", "Garden 2"),
            cam("lan:3", "Garage"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![AreaSuggestion {
                name: "Garden".into(),
                cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                reason: SuggestionReason::CameraName,
            }]
        );
    }

    #[test]
    fn suggests_from_attached_trailing_digits_and_punctuation() {
        let cams = vec![
            cam("lan:1", "Garden1"),
            cam("lan:2", "Garden2"),
            cam("lan:3", "Porch - Left"),
            cam("lan:4", "Porch_Right"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    reason: SuggestionReason::CameraName,
                },
                AreaSuggestion {
                    name: "Porch".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                    reason: SuggestionReason::CameraName,
                },
            ]
        );
    }

    #[test]
    fn prefers_longer_specific_prefixes_over_shared_first_word() {
        let cams = vec![
            cam("lan:1", "Front Yard 1"),
            cam("lan:2", "Front Yard 2"),
            cam("lan:3", "Front Porch 1"),
            cam("lan:4", "Front Porch 2"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Front Yard".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    reason: SuggestionReason::CameraName,
                },
                AreaSuggestion {
                    name: "Front Porch".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                    reason: SuggestionReason::CameraName,
                },
            ]
        );
    }

    #[test]
    fn supports_vietnamese_diacritics_and_multiword_places() {
        let cams = vec![
            cam("lan:1", "Sân vườn 1"),
            cam("lan:2", "Sân vườn 2"),
            cam("lan:3", "Cổng trước - Trái"),
            cam("lan:4", "Cổng trước - Phải"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Sân vườn".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    reason: SuggestionReason::CameraName,
                },
                AreaSuggestion {
                    name: "Cổng trước".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                    reason: SuggestionReason::CameraName,
                },
            ]
        );
    }

    #[test]
    fn strips_generic_camera_words_and_refuses_generic_only_suggestions() {
        let cams = vec![
            cam("lan:1", "Camera 1"),
            cam("lan:2", "Camera 2"),
            cam("lan:3", "EZVIZ 1"),
            cam("lan:4", "EZVIZ 2"),
            cam("lan:5", "Cam Garden 1"),
            cam("lan:6", "Cam Garden 2"),
            cam("lan:7", "Backyard Cam 1"),
            cam("lan:8", "Backyard Cam 2"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:5"), DeviceId::new("lan:6")],
                    reason: SuggestionReason::CameraName,
                },
                AreaSuggestion {
                    name: "Backyard".into(),
                    cameras: vec![DeviceId::new("lan:7"), DeviceId::new("lan:8")],
                    reason: SuggestionReason::CameraName,
                },
            ]
        );
    }

    #[test]
    fn skips_already_assigned_cameras_and_existing_area_names() {
        let existing = vec![
            Area {
                id: "area:1".into(),
                name: "Garden".into(),
                cameras: vec![DeviceId::new("lan:1")],
                map_rect: None,
            },
            Area {
                id: "area:2".into(),
                name: "Porch".into(),
                cameras: vec![],
                map_rect: None,
            },
        ];
        let cams = vec![
            cam("lan:1", "Garden 1"),
            cam("lan:2", "Garden 2"),
            cam("lan:3", "Porch 1"),
            cam("lan:4", "Porch 2"),
            cam("lan:5", "Garage 1"),
            cam("lan:6", "Garage 2"),
        ];
        let out = suggest_areas(&cams, &existing);
        assert_eq!(
            out,
            vec![AreaSuggestion {
                name: "Garage".into(),
                cameras: vec![DeviceId::new("lan:5"), DeviceId::new("lan:6")],
                reason: SuggestionReason::CameraName,
            }]
        );
    }

    #[test]
    fn case_insensitive_grouping_prefers_capitalized_spelling() {
        let cams = vec![cam("lan:1", "garden 1"), cam("lan:2", "Garden 2")];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Garden");
        assert_eq!(
            out[0].cameras,
            vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")]
        );
    }

    #[test]
    fn rejects_single_letter_or_numeric_only_prefixes() {
        let cams = vec![
            cam("lan:1", "101 Left"),
            cam("lan:2", "101 Right"),
            cam("lan:3", "A 1"),
            cam("lan:4", "A 2"),
            cam("lan:5", "OnlyOne"),
        ];
        assert!(suggest_areas(&cams, &[]).is_empty());
    }

    #[test]
    fn multi_signal_grouping_respects_precedence_and_hides_raw_ips() {
        let mut a = sig("lan:1", "Gate");
        a.legacy_group = Some("Outside".into());
        a.network_key = private_subnet_key("192.168.1.10");

        let mut b = sig("lan:2", "Driveway");
        b.legacy_group = Some("outside".into());
        b.network_key = private_subnet_key("192.168.1.11");

        let mut c = sig("lan:3", "Garden 1");
        c.network_key = private_subnet_key("192.168.1.12");

        let mut d = sig("lan:4", "Garden 2");
        d.network_key = private_subnet_key("192.168.1.13");

        let mut e = sig("lan:5", "Kitchen");
        e.network_key = private_subnet_key("10.0.5.20");

        let mut f = sig("lan:6", "Hallway");
        f.network_key = private_subnet_key("10.0.5.21");

        let mut g = sig("bridge:ezviz:SER1", "Balcony");
        g.account_key = Some("ezviz:acc-1".into());
        g.account_label = Some("EZVIZ".into());

        let mut h = sig("bridge:ezviz:SER2", "Roof");
        h.account_key = Some("ezviz:acc-1".into());
        h.account_label = Some("EZVIZ".into());

        let out = suggest_areas_from_signals(&[a, b, c, d, e, f, g, h], &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Outside".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    reason: SuggestionReason::LegacyGroup,
                },
                AreaSuggestion {
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                    reason: SuggestionReason::CameraName,
                },
                AreaSuggestion {
                    name: "Local network".into(),
                    cameras: vec![DeviceId::new("lan:5"), DeviceId::new("lan:6")],
                    reason: SuggestionReason::LocalNetwork,
                },
                AreaSuggestion {
                    name: "EZVIZ home".into(),
                    cameras: vec![
                        DeviceId::new("bridge:ezviz:SER1"),
                        DeviceId::new("bridge:ezviz:SER2"),
                    ],
                    reason: SuggestionReason::SharedAccount,
                },
            ]
        );
        // Never expose IP octets in suggested names.
        for s in &out {
            assert!(!s.name.contains("10.0.5") && !s.name.contains("192.168"));
        }
    }

    #[test]
    fn private_subnet_key_extracts_private_lan_only() {
        assert_eq!(
            private_subnet_key("192.168.1.20"),
            Some("v4:192.168.1".into())
        );
        assert_eq!(
            private_subnet_key("192.168.1.44:554"),
            Some("v4:192.168.1".into())
        );
        assert_eq!(
            private_subnet_key("10.20.30.40"),
            Some("v4:10.20.30".into())
        );
        assert_eq!(private_subnet_key("172.16.4.9"), Some("v4:172.16.4".into()));
        assert_eq!(
            private_subnet_key("[fe80::1]:554"),
            Some("v6:fe80:0:0:0".into())
        );
        // Documentation, loopback, public IPs, and hostnames do not group.
        assert_eq!(private_subnet_key("192.0.2.10"), None);
        assert_eq!(private_subnet_key("127.0.0.1"), None);
        assert_eq!(private_subnet_key("8.8.8.8"), None);
        assert_eq!(private_subnet_key("cam.local"), None);
        assert_eq!(private_subnet_key(""), None);
    }

    #[test]
    fn map_layout_is_deterministic_non_overlapping_and_places_cameras_inside_areas() {
        let g1 = DeviceId::new("lan:g1");
        let g2 = DeviceId::new("lan:g2");
        let f1 = DeviceId::new("lan:f1");
        let u1 = DeviceId::new("lan:u1");
        let garden_cams = [g1.clone(), g2.clone()];
        let front_cams = [f1.clone()];
        let inputs = [
            AreaLayoutInput {
                id: "area:garden",
                cameras: &garden_cams,
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:front",
                cameras: &front_cams,
                saved_rect: None,
            },
        ];
        let unassigned = [u1.clone()];
        let saved = BTreeMap::new();

        let first = compute_map_layout(&inputs, &unassigned, &saved);
        let second = compute_map_layout(&inputs, &unassigned, &saved);
        assert_eq!(first, second, "auto-layout must be 100% deterministic");

        assert_eq!(first.areas.len(), 2);
        assert!(
            !first.areas[0].rect.overlaps(first.areas[1].rect),
            "auto-placed areas must not overlap: {:?}",
            first.areas
        );
        let band = first
            .unassigned_band
            .expect("unassigned band present when unassigned cameras exist");
        for a in &first.areas {
            assert!(
                !a.rect.overlaps(band),
                "auto-placed area must not overlap unassigned band"
            );
        }

        // Every assigned camera must sit inside its area and below its header.
        for cam in &first.cameras {
            if let Some(aid) = &cam.area_id {
                let area = first.areas.iter().find(|a| a.id == *aid).unwrap();
                assert!(
                    area.rect.contains(cam.pos),
                    "camera {:?} must sit inside its area {:?}",
                    cam,
                    area.rect
                );
                assert!(
                    cam.pos.y >= area.rect.y + MAP_AREA_HEADER_H,
                    "camera {:?} must sit below area header",
                    cam
                );
                assert_eq!(area_at_point(&first.areas, cam.pos), Some(aid.as_str()));
            } else {
                assert!(band.contains(cam.pos), "unassigned camera sits in band");
                assert_eq!(area_at_point(&first.areas, cam.pos), None);
            }
        }
    }

    #[test]
    fn map_layout_preserves_saved_positions_and_translates_clamped() {
        let custom_rect = MapRect {
            x: 120.0,
            y: 80.0,
            w: 280.0,
            h: 220.0,
        };
        let custom_pos = MapPoint { x: 200.0, y: 170.0 };
        let g1 = DeviceId::new("lan:g1");
        let garden_cams = [g1.clone()];
        let inputs = [AreaLayoutInput {
            id: "area:garden",
            cameras: &garden_cams,
            saved_rect: Some(custom_rect),
        }];
        let mut saved = BTreeMap::new();
        saved.insert(g1.as_str().to_owned(), custom_pos);

        let layout = compute_map_layout(&inputs, &[], &saved);
        assert_eq!(layout.areas[0].rect, custom_rect);
        assert!(layout.areas[0].is_custom);
        assert_eq!(layout.cameras[0].pos, custom_pos);
        assert!(layout.cameras[0].is_custom);

        let (moved, dx, dy) = custom_rect.translate(-500.0, 20.0);
        assert_eq!(moved.x, 0.0);
        assert_eq!(dx, -120.0);
        assert_eq!(dy, 20.0);

        let resized = custom_rect.resize(40.0, 50.0);
        assert_eq!(resized.w, MAP_MIN_AREA_W);
        assert_eq!(resized.h, MAP_MIN_AREA_H);
    }

    #[test]
    fn map_layout_places_twelve_areas_without_overlap() {
        let ids: Vec<String> = (1..=12).map(|i| format!("area:{i}")).collect();
        let cams: Vec<Vec<DeviceId>> = (1..=12)
            .map(|i| vec![DeviceId::new(format!("lan:c{i}"))])
            .collect();
        let inputs: Vec<AreaLayoutInput<'_>> = ids
            .iter()
            .zip(&cams)
            .map(|(id, c)| AreaLayoutInput {
                id: id.as_str(),
                cameras: c.as_slice(),
                saved_rect: None,
            })
            .collect();
        let unassigned = [DeviceId::new("lan:u1")];
        let saved = BTreeMap::new();

        for unass in [&[][..], &unassigned[..]] {
            let layout = compute_map_layout(&inputs, unass, &saved);
            assert_eq!(layout.areas.len(), 12);
            for (i, a) in layout.areas.iter().enumerate() {
                assert!(
                    a.rect.x >= 0.0
                        && a.rect.y >= 0.0
                        && a.rect.right() <= MAP_WORLD_W + 0.1
                        && a.rect.bottom() <= MAP_WORLD_H + 0.1,
                    "area {i} out of bounds: {:?}",
                    a.rect
                );
                for (j, b) in layout.areas.iter().enumerate().skip(i + 1) {
                    assert!(
                        !a.rect.overlaps(b.rect),
                        "areas {i} ({:?}) and {j} ({:?}) overlap",
                        a.rect,
                        b.rect
                    );
                }
                if let Some(band) = layout.unassigned_band {
                    assert!(
                        !a.rect.overlaps(band),
                        "area {i} ({:?}) overlaps unassigned band ({band:?})",
                        a.rect
                    );
                }
            }
        }
    }

    #[test]
    fn map_layout_places_mixed_saved_and_auto_areas_without_overlap() {
        // Two saved areas positioned awkwardly across baseline grid cells + 4 auto areas.
        let saved_a = MapRect {
            x: 180.0,
            y: 60.0,
            w: 240.0,
            h: 180.0,
        };
        let saved_b = MapRect {
            x: 450.0,
            y: 200.0,
            w: 260.0,
            h: 190.0,
        };
        let inputs = [
            AreaLayoutInput {
                id: "area:saved-a",
                cameras: &[],
                saved_rect: Some(saved_a),
            },
            AreaLayoutInput {
                id: "area:saved-b",
                cameras: &[],
                saved_rect: Some(saved_b),
            },
            AreaLayoutInput {
                id: "area:auto-1",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-2",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-3",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-4",
                cameras: &[],
                saved_rect: None,
            },
        ];

        let layout = compute_map_layout(&inputs, &[], &BTreeMap::new());
        assert_eq!(layout.areas.len(), 6);
        assert_eq!(layout.areas[0].rect, saved_a);
        assert_eq!(layout.areas[1].rect, saved_b);
        for (i, a) in layout.areas.iter().enumerate() {
            for (j, b) in layout.areas.iter().enumerate().skip(i + 1) {
                assert!(
                    !a.rect.overlaps(b.rect),
                    "mixed layout areas {i} ({:?}) and {j} ({:?}) overlap",
                    a.rect,
                    b.rect
                );
            }
        }
    }

    #[test]
    fn map_layout_places_mixed_saved_and_auto_areas_with_unassigned_without_overlap() {
        // Two awkwardly placed saved areas + 4 auto areas + 2 unassigned cameras:
        // no two areas may overlap and no area may overlap the unassigned band.
        let saved_a = MapRect {
            x: 180.0,
            y: 60.0,
            w: 240.0,
            h: 180.0,
        };
        let saved_b = MapRect {
            x: 450.0,
            y: 200.0,
            w: 260.0,
            h: 190.0,
        };
        let inputs = [
            AreaLayoutInput {
                id: "area:saved-a",
                cameras: &[],
                saved_rect: Some(saved_a),
            },
            AreaLayoutInput {
                id: "area:saved-b",
                cameras: &[],
                saved_rect: Some(saved_b),
            },
            AreaLayoutInput {
                id: "area:auto-1",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-2",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-3",
                cameras: &[],
                saved_rect: None,
            },
            AreaLayoutInput {
                id: "area:auto-4",
                cameras: &[],
                saved_rect: None,
            },
        ];
        let unassigned = [DeviceId::new("lan:u1"), DeviceId::new("lan:u2")];

        let layout = compute_map_layout(&inputs, &unassigned, &BTreeMap::new());
        assert_eq!(layout.areas.len(), 6);
        assert_eq!(layout.areas[0].rect, saved_a);
        assert_eq!(layout.areas[1].rect, saved_b);

        let band = layout
            .unassigned_band
            .expect("unassigned band must be present when unassigned cameras exist");
        for (i, a) in layout.areas.iter().enumerate() {
            assert!(
                a.rect.x >= 0.0
                    && a.rect.y >= 0.0
                    && a.rect.right() <= MAP_WORLD_W + 0.1
                    && a.rect.bottom() <= MAP_WORLD_H + 0.1,
                "area {i} out of bounds: {:?}",
                a.rect
            );
            assert!(
                !a.rect.overlaps(band),
                "area {i} ({:?}) overlaps unassigned band ({band:?})",
                a.rect
            );
            for (j, b) in layout.areas.iter().enumerate().skip(i + 1) {
                assert!(
                    !a.rect.overlaps(b.rect),
                    "mixed layout areas {i} ({:?}) and {j} ({:?}) overlap",
                    a.rect,
                    b.rect
                );
            }
        }
        assert_eq!(layout.cameras.len(), 2);
        for cam in &layout.cameras {
            assert_eq!(cam.area_id, None);
            assert!(
                band.contains(cam.pos),
                "unassigned camera {cam:?} must sit inside unassigned band ({band:?})"
            );
            assert_eq!(area_at_point(&layout.areas, cam.pos), None);
        }
    }
}
