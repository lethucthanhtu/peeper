//! Bridge account persistence seam (arch section 3): a provider-agnostic place
//! for [`BridgeAccountStore`] so `camdeck-config` can implement it without depending on
//! `camdeck-bridge` (no lib crate depends on another lib crate; shared seams live here).

use crate::error::Error;

/// A bridge account as the core remembers it. Secrets are referenced, never held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeAccountMeta {
    pub account_id: String,
    pub display_name: String,
    /// Secret-store refs owned by this account. `device-key/...` refs are cleanup-only and
    /// are never replayed as login credentials.
    pub credential_refs: Vec<String>,
}

/// Persists bridge account metadata. `camdeck-config` implements it over `ConfigStore`.
pub trait BridgeAccountStore: Send + Sync {
    fn accounts(&self, bridge_id: &str) -> Vec<BridgeAccountMeta>;
    /// Inserts or replaces the account with `meta.account_id`.
    fn save_account(&self, bridge_id: &str, meta: BridgeAccountMeta) -> Result<(), Error>;
    fn remove_account(&self, bridge_id: &str, account_id: &str) -> Result<(), Error>;
}
