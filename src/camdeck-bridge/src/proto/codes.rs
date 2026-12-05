//! JSON-RPC 2.0 and camdeck-bridge/1 error codes (bp §10).

/// Invalid JSON was received.
pub const PARSE_ERROR: i32 = -32700;
/// The JSON is not a valid request object (this includes batches).
pub const INVALID_REQUEST: i32 = -32600;
/// The method does not exist; the core treats it as NotSupported.
pub const METHOD_NOT_FOUND: i32 = -32601;
/// Invalid method parameters.
pub const INVALID_PARAMS: i32 = -32602;
/// No common protocol version. `data: { supported: [..] }`.
pub const INCOMPATIBLE: i32 = -32001;
/// The capability is absent. `data: { capability }`.
pub const NOT_SUPPORTED: i32 = -32010;
/// Authentication required. `data: { accountId?, userAction? }`.
pub const AUTH: i32 = -32020;
/// The device is offline. `data: { deviceId }`.
pub const OFFLINE: i32 = -32030;
/// The vendor call timed out.
pub const TIMEOUT: i32 = -32031;
/// Rate limited. `data: { retryAfterMs }`.
pub const RATE_LIMITED: i32 = -32040;
/// Vendor error. `data: { vendorCode?, vendorMessage? }`.
pub const VENDOR: i32 = -32050;
/// Internal bridge error.
pub const INTERNAL: i32 = -32099;

/// Why a bridge could not read a camera's detection area (`detectionArea`, §8.1). Sent as
/// the [`VENDOR`] error's `vendorCode` (`area:<name>`) so the app can say what went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaReadIssue {
    /// The reply holds no grid (width, height and area) at all.
    NoGrid,
    /// The width or height is missing, not a number or outside the supported range.
    GridSize,
    /// The area is neither a list of decimal row masks nor base64 row words, or two byte
    /// orders read its base64 words into different rows.
    NotMasks,
    /// The number of row masks differs from the height.
    MaskCount,
    /// A row mask has more bits than the width.
    MaskTooWide,
}

impl AreaReadIssue {
    /// Every issue, in [`Self::position`] order. A constant check below fails the build
    /// when an entry is duplicated or out of order.
    pub const ALL: [Self; 5] = [
        Self::NoGrid,
        Self::GridSize,
        Self::NotMasks,
        Self::MaskCount,
        Self::MaskTooWide,
    ];

    /// The issue's index in [`Self::ALL`]. The match is exhaustive, so a new variant does
    /// not compile until it gets an index here; give it the next one and add it to `ALL`.
    #[must_use]
    pub const fn position(self) -> usize {
        match self {
            Self::NoGrid => 0,
            Self::GridSize => 1,
            Self::NotMasks => 2,
            Self::MaskCount => 3,
            Self::MaskTooWide => 4,
        }
    }

    /// The `vendorCode` a bridge sends.
    #[must_use]
    pub fn vendor_code(self) -> &'static str {
        match self {
            Self::NoGrid => "area:noGrid",
            Self::GridSize => "area:gridSize",
            Self::NotMasks => "area:notMasks",
            Self::MaskCount => "area:maskCount",
            Self::MaskTooWide => "area:maskTooWide",
        }
    }

    /// Parses a `vendorCode`; `None` for any other code.
    #[must_use]
    pub fn from_vendor_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|i| i.vendor_code() == code)
    }
}

// `ALL` lists the issues in `position` order, one per position.
const _: () = {
    let all = AreaReadIssue::ALL;
    let mut i = 0;
    while i < all.len() {
        assert!(all[i].position() == i, "AreaReadIssue::ALL is out of order");
        i += 1;
    }
};

impl std::fmt::Display for AreaReadIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoGrid => "the reply holds no area grid",
            Self::GridSize => "the grid size is missing or out of range",
            Self::NotMasks => "the area is not a list of row masks the bridge can read",
            Self::MaskCount => "the number of row masks differs from the grid height",
            Self::MaskTooWide => "a row mask is wider than the grid",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::AreaReadIssue;

    #[test]
    fn area_read_issues_round_trip_through_the_vendor_code() {
        for issue in AreaReadIssue::ALL {
            assert_eq!(
                AreaReadIssue::from_vendor_code(issue.vendor_code()),
                Some(issue)
            );
        }
        assert_eq!(AreaReadIssue::from_vendor_code("2009"), None);
        assert_eq!(AreaReadIssue::from_vendor_code(""), None);
    }
}
