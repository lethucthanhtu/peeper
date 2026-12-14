//! What a finished sync round came to (ADR-0063), and the pulled cameras that still wait for
//! their password on this PC.

/// What one finished sync round came to, in counts only (ADR-0063).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    /// Pulled cameras that need their password typed on this PC: passwords never sync.
    pub need_password: usize,
    /// When the round finished, in Unix seconds; 0 when unknown.
    pub at: i64,
}

#[cfg(test)]
mod tests {
    use super::super::{Account, SyncFlow, SyncStatus};
    use super::*;

    fn syncing() -> SyncFlow {
        SyncFlow {
            available: true,
            account: Some(Account {
                email: "a@b.c".into(),
            }),
            status: SyncStatus::Syncing,
            ..SyncFlow::default()
        }
    }

    fn round(f: &mut SyncFlow, need_password: usize) {
        f.status = SyncStatus::Syncing;
        f.finished(Ok(SyncReport {
            pulled: need_password,
            need_password,
            ..SyncReport::default()
        }));
    }

    /// The count outlives the rounds that pull nothing, so the line stays until sign-out.
    #[test]
    fn the_pulled_cameras_to_unlock_are_kept_across_quiet_rounds() {
        let mut f = syncing();
        round(&mut f, 3);
        assert_eq!(f.need_password, 3);
        round(&mut f, 0);
        assert_eq!(f.need_password, 3, "a quiet round keeps the count");
        round(&mut f, 1);
        assert_eq!(f.need_password, 1, "the latest pull wins");
        f.sign_out();
        assert_eq!(f.need_password, 0);
    }

    #[test]
    fn a_failed_round_keeps_the_count() {
        let mut f = syncing();
        round(&mut f, 2);
        f.status = SyncStatus::Syncing;
        f.finished(Err(super::super::SyncError::Network));
        assert_eq!(f.need_password, 2);
    }
}
