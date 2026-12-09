//! Blind spots: unknown ground between covered areas.

use super::{CELL_M, Cell, OccupancyGrid};

/// Smallest region reported: 16 cells (1 m x 1 m). Smaller holes are ray-casting noise or gaps
/// too small for a person to stand in.
const MIN_BLIND_SPOT_CELLS: usize = 16;

/// A connected region of unknown cells lying between covered areas.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlindSpot {
    /// 1, 2, ... in the order the regions are met scanning rows from the lowest y.
    pub id: u32,
    /// Cell indices `(x, y)`, sorted by row then column.
    pub cells: Vec<(i32, i32)>,
    /// Mean of the cell centres in metres.
    pub centroid_m: [f32; 2],
    /// Area in square metres.
    pub area_m2: f32,
}

impl OccupancyGrid {
    /// Blind spots: 4-connected regions of at least 16 `Unknown` cells in which every cell has a
    /// covered cell (ground or obstacle) on both sides in its row, or above and below it in its
    /// column. Unknown space outside the covered extent, and the unknown margin of a single
    /// covered area, is not a blind spot; a shadow behind an obstacle, or a gap between two
    /// cameras' areas, is.
    pub fn blind_spots(&self) -> Vec<BlindSpot> {
        let (w, h) = (self.w as usize, self.h as usize);
        let covered: Vec<bool> = self.kinds.iter().map(|&k| k != Cell::Unknown).collect();
        let mut enclosed = vec![false; covered.len()];
        mark_between(&covered, h, w, |row, n| row * w + n, &mut enclosed);
        mark_between(&covered, w, h, |col, n| n * w + col, &mut enclosed);

        let mut seen = vec![false; covered.len()];
        let mut spots = Vec::new();
        for start in 0..enclosed.len() {
            if !enclosed[start] || seen[start] {
                continue;
            }
            let cells = self.flood(start, &enclosed, &mut seen);
            if cells.len() >= MIN_BLIND_SPOT_CELLS {
                spots.push(self.spot(spots.len() as u32 + 1, cells));
            }
        }
        spots
    }

    /// The 4-connected region of `region` cells containing flat index `start`, as sorted cell
    /// indices.
    fn flood(&self, start: usize, region: &[bool], seen: &mut [bool]) -> Vec<(i32, i32)> {
        // `w`, `h` and `origin` are bounded (`MAX_SIDE_CELLS`, `MAX_ORIGIN_CELLS`), so a cell index
        // never leaves `i32`.
        let w = self.w as usize;
        let mut cells = Vec::new();
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            cells.push((self.origin.0 + x as i32, self.origin.1 + y as i32));
            let neighbours = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (i + w < region.len()).then(|| i + w),
            ];
            for n in neighbours.into_iter().flatten() {
                if region[n] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        cells.sort_unstable_by_key(|&(x, y)| (y, x));
        cells
    }

    fn spot(&self, id: u32, cells: Vec<(i32, i32)>) -> BlindSpot {
        let n = cells.len() as f32;
        let sum = cells.iter().fold([0.0, 0.0], |acc, &c| {
            let p = self.centre_m(c);
            [acc[0] + p[0], acc[1] + p[1]]
        });
        BlindSpot {
            id,
            centroid_m: [sum[0] / n, sum[1] / n],
            area_m2: n * CELL_M * CELL_M,
            cells,
        }
    }
}

/// Sets `out` for every uncovered cell lying between the first and the last covered cell of its
/// line. There are `lines` lines of `len` cells each; `at(line, n)` is the flat index of cell `n`
/// on a line.
fn mark_between(
    covered: &[bool],
    lines: usize,
    len: usize,
    at: impl Fn(usize, usize) -> usize,
    out: &mut [bool],
) {
    for line in 0..lines {
        let mut covered_at = (0..len).filter(|&n| covered[at(line, n)]);
        let (Some(first), Some(last)) = (covered_at.next(), covered_at.last()) else {
            continue;
        };
        for n in first + 1..last {
            let i = at(line, n);
            if !covered[i] {
                out[i] = true;
            }
        }
    }
}
