//! Alert detection area (ADR-0027): a grid of cells over the picture where a hit raises an
//! alarm. Brand-agnostic; bridges and the LAN provider convert their vendor encodings.

use std::fmt;

/// Largest number of rows or columns accepted (vendors use 22x18 or 16x12). The bridge
/// protocol keeps its own copy, `camdeck_bridge::proto::methods::AREA_MAX_DIM`; a test ties both.
pub const AREA_MAX_DIM: u8 = 64;

/// Which detector the area feeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DetectionZone {
    /// Pixel-change (motion) detection.
    Motion,
    /// Human (person) detection.
    Human,
}

impl DetectionZone {
    /// Wire string (`motion` / `human`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Motion => "motion",
            Self::Human => "human",
        }
    }

    /// Parses a wire string.
    #[must_use]
    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "motion" => Some(Self::Motion),
            "human" => Some(Self::Human),
            _ => None,
        }
    }
}

/// Why an area is invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaError {
    /// Rows or columns outside `1..=AREA_MAX_DIM`.
    BadSize,
    /// The cell string length is not `rows * cols`.
    BadLength,
    /// The cell string holds something other than `0` / `1`.
    BadCell,
}

impl fmt::Display for AreaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadSize => "detection area size is out of range",
            Self::BadLength => "detection area cell count does not match its size",
            Self::BadCell => "detection area cells must be 0 or 1",
        })
    }
}

impl std::error::Error for AreaError {}

/// A `rows x cols` grid, row-major, row 0 at the top and column 0 at the left of the
/// picture. `true` means the cell is active (watched).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct DetectionArea {
    zone: DetectionZone,
    rows: u8,
    cols: u8,
    cells: Vec<bool>,
}

impl fmt::Debug for DetectionArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DetectionArea")
            .field("zone", &self.zone)
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .field("active", &self.active_count())
            .finish()
    }
}

fn check_size(rows: u8, cols: u8) -> Result<(), AreaError> {
    if (1..=AREA_MAX_DIM).contains(&rows) && (1..=AREA_MAX_DIM).contains(&cols) {
        Ok(())
    } else {
        Err(AreaError::BadSize)
    }
}

impl DetectionArea {
    /// An all-inactive grid.
    pub fn new(zone: DetectionZone, rows: u8, cols: u8) -> Result<Self, AreaError> {
        check_size(rows, cols)?;
        Ok(Self {
            zone,
            rows,
            cols,
            cells: vec![false; usize::from(rows) * usize::from(cols)],
        })
    }

    /// Parses the wire form: `rows * cols` characters of `0` / `1`, row-major.
    pub fn from_cells(zone: DetectionZone, rows: u8, cols: u8, s: &str) -> Result<Self, AreaError> {
        check_size(rows, cols)?;
        if s.len() != usize::from(rows) * usize::from(cols) {
            return Err(AreaError::BadLength);
        }
        let cells = s
            .bytes()
            .map(|b| match b {
                b'0' => Ok(false),
                b'1' => Ok(true),
                _ => Err(AreaError::BadCell),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            zone,
            rows,
            cols,
            cells,
        })
    }

    /// The wire form (see [`Self::from_cells`]).
    #[must_use]
    pub fn cells_string(&self) -> String {
        self.cells
            .iter()
            .map(|&c| if c { '1' } else { '0' })
            .collect()
    }

    #[must_use]
    pub fn zone(&self) -> DetectionZone {
        self.zone
    }

    #[must_use]
    pub fn rows(&self) -> u8 {
        self.rows
    }

    #[must_use]
    pub fn cols(&self) -> u8 {
        self.cols
    }

    /// Whether the cell is active; `false` outside the grid.
    #[must_use]
    pub fn get(&self, row: u8, col: u8) -> bool {
        self.index(row, col).is_some_and(|i| self.cells[i])
    }

    /// Sets one cell; ignored outside the grid.
    pub fn set(&mut self, row: u8, col: u8, on: bool) {
        if let Some(i) = self.index(row, col) {
            self.cells[i] = on;
        }
    }

    /// Sets every cell.
    pub fn fill(&mut self, on: bool) {
        self.cells.fill(on);
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.cells.iter().filter(|&&c| c).count()
    }

    /// Whether the cell under the normalised picture point (`x`, `y`) is active: `0..=1` from
    /// the left / top edge. `1.0` belongs to the last cell; points outside the picture (and
    /// NaN) are not covered.
    #[must_use]
    pub fn covers(&self, x: f32, y: f32) -> bool {
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return false;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pick = |f: f32, n: u8| ((f * f32::from(n)).floor() as u8).min(n - 1);
        self.get(pick(y, self.rows), pick(x, self.cols))
    }

    fn index(&self, row: u8, col: u8) -> Option<usize> {
        (row < self.rows && col < self.cols)
            .then(|| usize::from(row) * usize::from(self.cols) + usize::from(col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_maps_picture_points_to_cells_including_edges() {
        // 2 x 3: only the top-left and the bottom-right cells are active.
        let a = DetectionArea::from_cells(DetectionZone::Motion, 2, 3, "100001").unwrap();
        assert!(a.covers(0.0, 0.0));
        assert!(a.covers(0.33, 0.49));
        assert!(!a.covers(0.34, 0.49), "second column");
        assert!(!a.covers(0.1, 0.5), "second row starts at 0.5");
        assert!(a.covers(1.0, 1.0), "the far edge belongs to the last cell");
        assert!(a.covers(0.67, 0.5));
        assert!(!a.covers(-0.01, 0.0));
        assert!(!a.covers(0.0, 1.01));
        assert!(!a.covers(f32::NAN, 0.5));
    }

    #[test]
    fn cells_round_trip_and_indexing() {
        let a = DetectionArea::from_cells(DetectionZone::Motion, 2, 3, "100011").unwrap();
        assert!(a.get(0, 0));
        assert!(!a.get(0, 1));
        assert!(a.get(1, 2));
        assert!(!a.get(5, 5));
        assert_eq!(a.active_count(), 3);
        assert_eq!(a.cells_string(), "100011");
    }

    #[test]
    fn invalid_areas_are_rejected() {
        let z = DetectionZone::Human;
        assert_eq!(DetectionArea::new(z, 0, 3), Err(AreaError::BadSize));
        assert_eq!(DetectionArea::new(z, 3, 65), Err(AreaError::BadSize));
        assert_eq!(
            DetectionArea::from_cells(z, 2, 2, "101"),
            Err(AreaError::BadLength)
        );
        assert_eq!(
            DetectionArea::from_cells(z, 1, 2, "1x"),
            Err(AreaError::BadCell)
        );
    }

    #[test]
    fn set_and_fill() {
        let mut a = DetectionArea::new(DetectionZone::Motion, 18, 22).unwrap();
        a.set(17, 21, true);
        a.set(18, 0, true);
        assert_eq!(a.active_count(), 1);
        a.fill(true);
        assert_eq!(a.active_count(), 18 * 22);
        a.fill(false);
        assert_eq!(a.active_count(), 0);
    }

    #[test]
    fn zone_wire_names() {
        for z in [DetectionZone::Motion, DetectionZone::Human] {
            assert_eq!(DetectionZone::from_wire(z.as_str()), Some(z));
        }
        assert_eq!(DetectionZone::from_wire("car"), None);
    }
}
