//! Flat form of the occupancy grid that the site file stores.

use core::fmt;

use super::{Cell, MAX_ORIGIN_CELLS, MAX_SIDE_CELLS, OccupancyGrid};

/// Why a [`PackedGrid`] could not be turned back into an [`OccupancyGrid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedGridError {
    /// A side is longer than [`MAX_SIDE_CELLS`].
    TooLarge {
        /// Columns the grid declares.
        w: u32,
        /// Rows the grid declares.
        h: u32,
    },
    /// The origin is further than [`MAX_ORIGIN_CELLS`] from cell 0.
    OriginOutOfRange {
        /// The origin the grid declares.
        origin: [i32; 2],
    },
    /// A plane does not hold exactly `w * h` entries.
    SizeMismatch {
        /// Cells the grid declares (`w * h`), `None` when that overflows.
        expected: Option<usize>,
        /// Length of `kinds`.
        kinds: usize,
        /// Length of `cams`.
        cams: usize,
    },
    /// A kind byte is not 0 (unknown), 1 (ground) or 2 (obstacle).
    BadKind {
        /// Position in `kinds`.
        index: usize,
        /// The offending byte.
        value: u8,
    },
}

impl fmt::Display for PackedGridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { w, h } => write!(
                f,
                "packed grid is {w} x {h} cells, more than {MAX_SIDE_CELLS} on a side"
            ),
            Self::OriginOutOfRange { origin } => {
                write!(f, "packed grid origin {origin:?} is out of range")
            }
            Self::SizeMismatch {
                expected,
                kinds,
                cams,
            } => write!(
                f,
                "packed grid planes have {kinds} and {cams} entries, expected {expected:?}"
            ),
            Self::BadKind { index, value } => {
                write!(
                    f,
                    "packed grid kind byte {value} at {index} is not a cell kind"
                )
            }
        }
    }
}

impl std::error::Error for PackedGridError {}

/// An [`OccupancyGrid`] as two row-major planes: one byte per cell for the kind (see
/// [`Cell::as_byte`]) and one `u32` camera bitmask per cell. Cells are
/// [`CELL_M`](super::CELL_M) squares.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PackedGrid {
    /// Cell index `[x, y]` of the first column and row (cell `(0, 0)` is the origin camera's
    /// corner, so a grid that reaches left or below it has negative values).
    pub origin: [i32; 2],
    /// Columns.
    pub w: u32,
    /// Rows.
    pub h: u32,
    /// Kind byte per cell, `w * h` entries, row by row.
    pub kinds: Vec<u8>,
    /// Camera bitmask per cell (bit `n` = camera `n`), `w * h` entries, row by row.
    pub cams: Vec<u32>,
}

impl From<&OccupancyGrid> for PackedGrid {
    fn from(grid: &OccupancyGrid) -> Self {
        Self {
            origin: [grid.origin.0, grid.origin.1],
            w: grid.w,
            h: grid.h,
            kinds: grid.kinds.iter().map(|k| k.as_byte()).collect(),
            cams: grid.cams.clone(),
        }
    }
}

impl TryFrom<&PackedGrid> for OccupancyGrid {
    type Error = PackedGridError;

    fn try_from(packed: &PackedGrid) -> Result<Self, Self::Error> {
        if packed.w > MAX_SIDE_CELLS || packed.h > MAX_SIDE_CELLS {
            return Err(PackedGridError::TooLarge {
                w: packed.w,
                h: packed.h,
            });
        }
        if packed
            .origin
            .iter()
            .any(|v| !(-MAX_ORIGIN_CELLS..=MAX_ORIGIN_CELLS).contains(v))
        {
            return Err(PackedGridError::OriginOutOfRange {
                origin: packed.origin,
            });
        }
        let expected = (packed.w as usize).checked_mul(packed.h as usize);
        if expected != Some(packed.kinds.len()) || expected != Some(packed.cams.len()) {
            return Err(PackedGridError::SizeMismatch {
                expected,
                kinds: packed.kinds.len(),
                cams: packed.cams.len(),
            });
        }
        let kinds = packed
            .kinds
            .iter()
            .enumerate()
            .map(|(index, &value)| {
                Cell::from_byte(value).ok_or(PackedGridError::BadKind { index, value })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            origin: (packed.origin[0], packed.origin[1]),
            w: packed.w,
            h: packed.h,
            kinds,
            cams: packed.cams.clone(),
        })
    }
}
