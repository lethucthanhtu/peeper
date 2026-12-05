//! Bridge host: spawn, talk to and supervise bridge processes.

pub mod errors;
pub mod inproc;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod job;
pub mod manifest;
pub mod provider;
pub mod rpc;
pub mod spawner;
pub mod stderr;
pub mod supervisor;

/// The login-form types of the sign-in dialog, so the app imports them from the host root
/// rather than from [`provider`].
pub use provider::{FieldKind, LoginField, LoginImage, LoginStep};
