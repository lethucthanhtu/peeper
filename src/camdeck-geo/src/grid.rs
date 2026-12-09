//! Top-down occupancy grid, per-cell camera bitmask and blind spots (task A3).
//!
//! The grid is in site metres with the canonical camera 0 at the origin and +y along its home
//! yaw (spec 9.3). Cells are [`CELL_M`] squares addressed by integer `(x, y)` indices, cell
//! `(0, 0)` covering `[0, CELL_M) x [0, CELL_M)` metres. A cell is `Unknown` until a camera sees
//! it; what lies behind an obstacle as seen from a camera stays unknown (the shadow), and
//! unknown cells between covered areas are the blind spots (see [`OccupancyGrid::blind_spots`]).

mod blind;
mod packed;

pub use blind::BlindSpot;
pub use packed::{PackedGrid, PackedGridError};

/// Side of one grid cell in metres.
pub const CELL_M: f32 = 0.25;
/// Most cells along either side of a grid: 2048 cells, 512 m at [`CELL_M`]. A site is a car park
/// or a campus, not a city; the cap keeps a wild coordinate from asking for gigabytes. Larger
/// requests are cut to it ([`OccupancyGrid::new`], [`OccupancyGrid::covering`]) and larger
/// stored grids are refused ([`PackedGridError::TooLarge`]).
pub const MAX_SIDE_CELLS: u32 = 2048;
/// Furthest an origin index may lie from cell 0 on either axis. With a side of at most
/// [`MAX_SIDE_CELLS`] it keeps every cell index of a grid inside `i32`.
pub const MAX_ORIGIN_CELLS: i32 = 1 << 30;
/// Cameras per grid: one bit each in the per-cell `u32` mask.
pub const MAX_CAMERAS: u8 = 32;
/// Distance between samples along a cast ray; half a cell so no cell on the ray is skipped.
const RAY_STEP_M: f32 = CELL_M / 2.0;
/// Longest ray in samples (5 km); longer rays are cut short.
const MAX_RAY_STEPS: u32 = 40_000;
/// Most rays in one cone.
const MAX_CONE_RAYS: u32 = 20_000;

/// What is known about one cell. The order is the precedence when cells are marked: an obstacle
/// replaces ground, and nothing replaces an obstacle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Cell {
    /// Not seen by any camera.
    #[default]
    Unknown,
    /// Seen and free ground.
    Ground,
    /// Seen and blocked (a wall, a car, a painted obstacle).
    Obstacle,
}

impl Cell {
    /// The byte stored in [`PackedGrid::kinds`].
    pub fn as_byte(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Ground => 1,
            Self::Obstacle => 2,
        }
    }

    /// The cell for a stored byte; `None` for a value no [`Cell`] has.
    pub fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Unknown),
            1 => Some(Self::Ground),
            2 => Some(Self::Obstacle),
            _ => None,
        }
    }
}

/// A fixed rectangle of cells with the kind of each cell and the set of cameras that saw it.
///
/// Marks outside the rectangle are ignored; size it with [`OccupancyGrid::covering`].
#[derive(Clone, Debug, PartialEq)]
pub struct OccupancyGrid {
    /// Cell index of the first column and row.
    origin: (i32, i32),
    w: u32,
    h: u32,
    kinds: Vec<Cell>,
    cams: Vec<u32>,
}

impl OccupancyGrid {
    /// An all-unknown grid of `w` x `h` cells whose first cell is `origin`. A side over
    /// [`MAX_SIDE_CELLS`] is cut to it and an origin beyond [`MAX_ORIGIN_CELLS`] is moved to it.
    pub fn new(origin: (i32, i32), w: u32, h: u32) -> Self {
        let origin = (
            origin.0.clamp(-MAX_ORIGIN_CELLS, MAX_ORIGIN_CELLS),
            origin.1.clamp(-MAX_ORIGIN_CELLS, MAX_ORIGIN_CELLS),
        );
        let (w, h) = (w.min(MAX_SIDE_CELLS), h.min(MAX_SIDE_CELLS));
        let n = w as usize * h as usize;
        Self {
            origin,
            w,
            h,
            kinds: vec![Cell::Unknown; n],
            cams: vec![0; n],
        }
    }

    /// An all-unknown grid holding the metre rectangle `min_m`..`max_m` (corners may be given in
    /// any order); an empty grid when a coordinate is not finite. A rectangle wider or taller than
    /// [`MAX_SIDE_CELLS`] keeps its lower corner and is cut to that size.
    pub fn covering(min_m: [f32; 2], max_m: [f32; 2]) -> Self {
        if min_m.iter().chain(&max_m).any(|v| !v.is_finite()) {
            return Self::new((0, 0), 0, 0);
        }
        let lo = [min_m[0].min(max_m[0]), min_m[1].min(max_m[1])];
        let hi = [min_m[0].max(max_m[0]), min_m[1].max(max_m[1])];
        let (x0, y0) = ((lo[0] / CELL_M).floor(), (lo[1] / CELL_M).floor());
        let (x1, y1) = ((hi[0] / CELL_M).ceil(), (hi[1] / CELL_M).ceil());
        Self::new((x0 as i32, y0 as i32), (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// Cell index of the first column and row.
    pub fn origin(&self) -> (i32, i32) {
        self.origin
    }

    /// Columns.
    pub fn width(&self) -> u32 {
        self.w
    }

    /// Rows.
    pub fn height(&self) -> u32 {
        self.h
    }

    /// The cell containing a metre position (not checked against the grid).
    pub fn cell_at(&self, p_m: [f32; 2]) -> (i32, i32) {
        (
            (p_m[0] / CELL_M).floor() as i32,
            (p_m[1] / CELL_M).floor() as i32,
        )
    }

    /// Centre of a cell in metres.
    pub fn centre_m(&self, cell: (i32, i32)) -> [f32; 2] {
        [
            (cell.0 as f32 + 0.5) * CELL_M,
            (cell.1 as f32 + 0.5) * CELL_M,
        ]
    }

    /// Position of a cell in the flat arrays; `None` outside the grid.
    fn index(&self, cell: (i32, i32)) -> Option<usize> {
        let x = i64::from(cell.0) - i64::from(self.origin.0);
        let y = i64::from(cell.1) - i64::from(self.origin.1);
        if (0..i64::from(self.w)).contains(&x) && (0..i64::from(self.h)).contains(&y) {
            Some(y as usize * self.w as usize + x as usize)
        } else {
            None
        }
    }

    /// What is known about a cell; `Unknown` outside the grid.
    pub fn kind(&self, cell: (i32, i32)) -> Cell {
        self.index(cell).map_or(Cell::Unknown, |i| self.kinds[i])
    }

    /// Records that camera `cam` saw `cell` as `kind`. An obstacle replaces ground and is never
    /// replaced; `Unknown` records nothing. Cells outside the grid and `cam >= MAX_CAMERAS` are
    /// ignored.
    pub fn mark(&mut self, cam: u8, cell: (i32, i32), kind: Cell) {
        if cam >= MAX_CAMERAS || kind == Cell::Unknown {
            return;
        }
        if let Some(i) = self.index(cell) {
            self.kinds[i] = self.kinds[i].max(kind);
            self.cams[i] |= 1 << cam;
        }
    }

    /// Bit `n` is set when camera `n` saw the cell; 0 outside the grid.
    pub fn seen_by(&self, cell: (i32, i32)) -> u32 {
        self.index(cell).map_or(0, |i| self.cams[i])
    }

    /// Marks ground along the segment `from_m` to `to_m` as seen by `cam`, stopping at the first
    /// obstacle cell (which is marked seen too). Cells behind it are left as they were, so they
    /// stay unknown unless another camera sees them. Paint obstacles before casting rays.
    pub fn cast_ray(&mut self, cam: u8, from_m: [f32; 2], to_m: [f32; 2]) {
        let (dx, dy) = (to_m[0] - from_m[0], to_m[1] - from_m[1]);
        let len = dx.hypot(dy);
        if cam >= MAX_CAMERAS || !len.is_finite() || !from_m.iter().all(|v| v.is_finite()) {
            return;
        }
        let steps = ((len / RAY_STEP_M).ceil() as u32).clamp(1, MAX_RAY_STEPS);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let cell = self.cell_at([from_m[0] + dx * t, from_m[1] + dy * t]);
            let Some(idx) = self.index(cell) else {
                continue;
            };
            self.cams[idx] |= 1 << cam;
            if self.kinds[idx] == Cell::Obstacle {
                return;
            }
            self.kinds[idx] = Cell::Ground;
        }
    }

    /// Marks the ground a camera at `apex_m` sees in a cone: `heading_rad` is measured from +y
    /// towards +x, `half_fov_rad` is half the opening angle and `range_m` the reach. Rays are cast
    /// with [`OccupancyGrid::cast_ray`], so obstacles already painted cast a shadow.
    pub fn mark_cone(
        &mut self,
        cam: u8,
        apex_m: [f32; 2],
        heading_rad: f32,
        half_fov_rad: f32,
        range_m: f32,
    ) {
        let args = [apex_m[0], apex_m[1], heading_rad, half_fov_rad, range_m];
        if !args.iter().all(|v| v.is_finite()) || half_fov_rad <= 0.0 || range_m <= 0.0 {
            return;
        }
        let half = half_fov_rad.min(core::f32::consts::PI);
        // Neighbouring rays end at most half a cell apart.
        let rays = ((2.0 * half * range_m / RAY_STEP_M).ceil() as u32).clamp(1, MAX_CONE_RAYS);
        for k in 0..=rays {
            let angle = heading_rad - half + 2.0 * half * k as f32 / rays as f32;
            let (sin, cos) = angle.sin_cos();
            self.cast_ray(
                cam,
                apex_m,
                [apex_m[0] + range_m * sin, apex_m[1] + range_m * cos],
            );
        }
    }
}

#[cfg(test)]
mod tests;
