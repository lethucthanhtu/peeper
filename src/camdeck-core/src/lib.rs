//! CamDeck core model: ids, capabilities, errors, secrets and provider seams.
#![forbid(unsafe_code)]

pub mod accounts;
pub mod area;
pub mod backoff;
pub mod caps;
pub mod error;
pub mod frame;
pub mod ids;
pub mod redact;
pub mod secret;
pub mod source;
pub mod sync;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod traits;
