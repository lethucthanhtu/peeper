//! camdeck-bridge/1: the wire protocol and, behind the `host` feature, the bridge host.
#![deny(unsafe_code)]

#[cfg(feature = "host")]
pub mod host;
pub mod proto;
pub mod text;
