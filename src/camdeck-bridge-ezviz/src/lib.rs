//! The EZVIZ account bridge for camdeck (camdeck-bridge/1 over stdio).
//!
//! It signs in to the EZVIZ cloud, lists the account's cameras and drives cloud PTZ and
//! presets. It has no live video and no snapshots. All TLS lives in this crate (ADR-0012).
//!
//! - [`rpc`]: protocol loop, [`rpc::serve`].
//! - [`session`]: sign-in, sessions, refresh, device polling.
//! - [`devices`]: per-account device lists and de-duplication.
//! - [`ptz`]: cloud PTZ with a mandatory stop.
//! - [`api`]: the cloud behind a trait, with an HTTP and an in-memory implementation.
//! - [`log`]: JSON log lines on stderr.

pub mod api;
pub mod devices;
pub mod log;
pub mod ptz;
pub mod rpc;
pub mod session;
