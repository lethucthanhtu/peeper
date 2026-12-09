//! Camera and settings sync over sealed records (ADR-0063).
//!
//! [`mapper`] decides which config fields leave the device, [`state_file`] keeps the per-account
//! sync state, and [`round`] runs one pull-merge-push round against a
//! [`RecordTransport`](crate::cloud::records::RecordTransport).

pub mod mapper;
pub mod round;
pub mod state_file;
