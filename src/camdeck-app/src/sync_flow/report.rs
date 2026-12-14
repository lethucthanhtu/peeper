//! What a finished sync round came to (ADR-0063).

/// What one finished sync round came to, in counts and camera ids only (ADR-0063).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Remote versions taken in.
    pub pulled: usize,
    /// Rows the server stored.
    pub pushed: usize,
    /// Local edits replaced by a newer edit from another device before they were pushed.
    pub conflicts: usize,
    /// Records this device cannot open (a newer app, or a key it does not have).
    pub unreadable: usize,
    /// Items too large to sync.
    pub too_large: usize,
    /// When the round finished, in Unix seconds; 0 when unknown.
    pub at: i64,
    /// Ids of the cameras whose password came from another device this round (ADR-0081). Never
    /// the passwords.
    pub passwords: Vec<String>,
}
