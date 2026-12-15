//! Camera and settings sync over sealed records (ADR-0063).
//!
//! [`mapper`] decides which config fields leave the device, [`state_file`] keeps the per-account
//! sync state, and [`round`] runs one pull-merge-push round against a
//! [`RecordTransport`](crate::cloud::records::RecordTransport). [`runner`] holds a round between
//! its two phases for the app, [`apply`] applies pulled changes on the UI thread, [`applying`]
//! covers a stop between applying and saving, [`guard`] keeps an edit made while the pull ran, and
//! [`schedule`] decides when the next round runs by itself. Camera passwords sync as their own
//! kind (ADR-0081): [`secret`] is the payload, [`secret_round`] how a round carries it and
//! [`secret_store`] the credential store side. Cloud sign-ins ride the same kind (ADR-0083):
//! [`bridge_login`] is their payload and [`bridge_login_store`] their credential store side, and
//! so do cloud camera verification codes ([`device_key`], ADR-0084).

pub mod anomaly;
pub mod apply;
pub mod applying;
pub mod bridge_account;
pub mod bridge_login;
pub mod bridge_login_store;
pub mod device_key;
pub mod guard;
pub mod mapper;
pub mod round;
pub mod runner;
pub mod schedule;
pub mod secret;
pub mod secret_round;
pub mod secret_store;
pub mod state_file;
pub mod status;
