//! Camera and settings sync over sealed records (ADR-0063).
//!
//! [`mapper`] decides which config fields leave the device, [`state_file`] keeps the per-account
//! sync state, and [`round`] runs one pull-merge-push round against a
//! [`RecordTransport`](crate::cloud::records::RecordTransport). [`runner`] holds a round between
//! its two phases for the app, [`apply`] applies pulled changes on the UI thread, [`applying`]
//! covers a stop between applying and saving, [`guard`] keeps an edit made while the pull ran, and
//! [`schedule`] decides when the next round runs by itself.

pub mod apply;
pub mod applying;
pub mod guard;
pub mod mapper;
pub mod round;
pub mod runner;
pub mod schedule;
pub mod state_file;
