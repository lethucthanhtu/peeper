//! The sync backend (ADR-0051) on Supabase: Google sign-in, the session and the key directory.
//!
//! Present only in builds that carry `PEEPER_SYNC_URL` and `PEEPER_SYNC_ANON_KEY`
//! ([`config::from_build`]); other builds keep the disabled sync service.

pub mod auth;
mod callback_page;
pub mod config;
pub mod diag;
pub mod directory;
pub mod http;
pub mod loopback;
pub mod pkce;
pub mod profile;
pub mod records;
pub mod service;
pub mod session;
#[allow(unsafe_code)]
mod winhttp;
pub mod wire;

#[cfg(test)]
mod live_tests;
#[cfg(test)]
pub(crate) mod mock;
#[cfg(test)]
mod mock_records;

pub use winhttp::WinHttpApi;
