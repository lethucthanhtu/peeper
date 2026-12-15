//! Rounds that pushed nothing while a cloud account cannot sync (ADR-0084): after a few in a row
//! one warning goes to the log and the account rows show it, so a silent stall gets noticed.

use std::collections::BTreeSet;

/// Rounds in a row before the warning.
pub const LIMIT: u32 = 3;

/// Counts the rounds in a row that pushed nothing while some account was unsynced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anomaly {
    rounds: u32,
}

impl Anomaly {
    /// Counts one finished round. Any push, or no unsynced account, starts over. Logs once, when
    /// the count reaches [`LIMIT`]: the count and the bridges only.
    pub fn round(&mut self, pushed: usize, unsynced: &BTreeSet<String>) {
        if pushed > 0 || unsynced.is_empty() {
            self.rounds = 0;
            return;
        }
        self.rounds = self.rounds.saturating_add(1);
        if self.rounds == LIMIT {
            let bridges = unsynced.iter().cloned().collect::<Vec<_>>().join(",");
            tracing::warn!(
                rounds = self.rounds,
                bridges,
                "sync anomaly: {} rounds pushed nothing while account(s) unsynced",
                self.rounds
            );
        }
    }

    /// Rounds in a row so far.
    pub fn rounds(&self) -> u32 {
        self.rounds
    }

    /// Whether the warning holds now.
    pub fn flagged(&self) -> bool {
        self.rounds >= LIMIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_empty_rounds_with_an_unsynced_account_flag_and_a_push_resets() {
        let ezviz: BTreeSet<String> = ["ezviz".to_owned()].into();
        let mut a = Anomaly::default();
        a.round(0, &ezviz);
        a.round(0, &ezviz);
        assert!(!a.flagged(), "two rounds are not enough");
        a.round(0, &ezviz);
        assert!(a.flagged(), "the third round flags");
        a.round(1, &ezviz);
        assert!(!a.flagged(), "a push resets");
        for _ in 0..LIMIT {
            a.round(0, &BTreeSet::new());
        }
        assert!(!a.flagged(), "nothing to sync is not an anomaly");
    }
}
