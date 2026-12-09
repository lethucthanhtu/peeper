//! Flat form of the occupancy grid that the site file stores.

use core::fmt;

use super::{Cell, OccupancyGrid};

/// Why a [`PackedGrid`] could not be turned back into an [`OccupancyGrid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedGridError {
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
