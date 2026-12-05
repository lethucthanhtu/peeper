//! The building blocks of a camdeck bridge (camdeck-bridge/1 over stdio, ADR-0018).
//!
//! A bridge implements [`Bridge`] and calls [`serve`] with stdin and stdout. The SDK owns
//! the parts every bridge would otherwise rewrite:
//!
//! - framing (`Content-Length` frames, at most 4 MiB, bp section 3);
//! - the request loop: each request runs on its own task, so `$/ping` is answered while a
//!   slow call is in flight; `initialize` runs inline;
//! - `initialize`: version negotiation (bp section 4.1) and feature negotiation
//!   ([`negotiate_features`]);
//! - one writer ([`Peer`]), so a reply and the notifications around it never interleave;
//! - fixed error helpers whose messages never echo a submitted value ([`parse`],
//!   [`invalid_params`], [`not_supported`], [`method_not_found`], [`internal`]);
//! - [`Secret`], a string whose `Debug` and `Display` print [`REDACTED`];
//! - the client settings both cloud bridges share ([`http`]);
//! - JSON log lines on stderr ([`log`]).
//!
//! The bridge answers every other method in [`Bridge::handle`]. A new bridge also needs a
//! `bridge.toml` and a fixture; `docs/bridges/new-bridge.md` walks through it.

pub mod http;
pub mod log;
mod server;

use std::fmt;
use std::sync::{Mutex, MutexGuard};

use camdeck_bridge::proto::codes::{INTERNAL, INVALID_PARAMS, METHOD_NOT_FOUND, NOT_SUPPORTED};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

pub use camdeck_bridge::proto;
pub use camdeck_bridge::proto::message::RpcError;
pub use camdeck_bridge::proto::methods::negotiate_features;
pub use server::{BoxFut, Bridge, BridgeIdentity, Notify, Peer, Reply, Request, serve};

/// What [`Secret`] prints instead of its value.
pub const REDACTED: &str = "[REDACTED]";

/// A secret string. `Debug` and `Display` print [`REDACTED`]; only [`Secret::expose`]
/// gives the value. It deserializes from a plain string or from the wire shape
/// `{"secret": "..."}` (bp section 5).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The plaintext. Never log it or put it in an error message.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl From<proto::methods::SecretValue> for Secret {
    fn from(v: proto::methods::SecretValue) -> Self {
        Self(v.secret)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Shape {
            Plain(String),
            Wire { secret: String },
        }
        Ok(match Shape::deserialize(d)? {
            Shape::Plain(s) | Shape::Wire { secret: s } => Self(s),
        })
    }
}

/// `-32602`. Pass a fixed text; never the text of a parse error, which can echo a value.
pub fn invalid_params(msg: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, msg)
}

/// `-32010` "not supported: {what}", for a method or option this bridge or camera lacks.
pub fn not_supported(what: &str) -> RpcError {
    RpcError::new(NOT_SUPPORTED, format!("not supported: {what}"))
}

/// `-32601` "method not found: {method}".
pub fn method_not_found(method: &str) -> RpcError {
    RpcError::new(METHOD_NOT_FOUND, format!("method not found: {method}"))
}

/// `-32099` "internal error".
pub fn internal() -> RpcError {
    RpcError::new(INTERNAL, "internal error")
}

/// Reads typed params. Missing params count as `{}`. The error is generic on purpose: it
/// names the method, never the offending value.
pub fn parse<T: DeserializeOwned>(method: &str, params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params)
        .map_err(|_| invalid_params(format!("invalid params for {method}")))
}

/// Serializes a result; a failure is an [`internal`] error.
pub fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(|_| internal())
}

/// A wire struct as JSON. Wire structs hold only strings, numbers and string-keyed maps,
/// which serde_json always serializes.
#[allow(clippy::expect_used, reason = "serializing a wire struct cannot fail")]
pub fn wire<T: serde::Serialize>(v: T) -> Value {
    serde_json::to_value(v).expect("a wire struct always serializes")
}

/// Locks `m`. A panic in another holder does not poison it for good: the data is still
/// returned, so one failed task cannot take the bridge down with it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "SENTINEL-sdk-unit";

    #[test]
    fn secret_never_prints_its_value() {
        let s = Secret::new(VALUE);
        assert_eq!(format!("{s:?}"), REDACTED);
        assert_eq!(format!("{s}"), REDACTED);
        assert_eq!(s.expose(), VALUE);
        let wire: Secret = serde_json::from_value(json!({"secret": VALUE})).unwrap();
        let plain: Secret = serde_json::from_value(json!(VALUE)).unwrap();
        assert_eq!(wire, plain);
        let from = Secret::from(proto::methods::SecretValue {
            secret: VALUE.into(),
        });
        assert_eq!(from.expose(), VALUE);
    }

    #[test]
    fn parse_treats_null_as_empty_and_hides_values() {
        #[derive(Debug, Deserialize)]
        struct P {
            #[serde(rename = "deviceId")]
            _device_id: Option<String>,
        }
        assert!(parse::<P>("m", Value::Null).is_ok());
        let e = parse::<P>("ptz.stop", json!({"deviceId": VALUE.len()})).unwrap_err();
        assert_eq!(e.code, INVALID_PARAMS);
        assert_eq!(e.message, "invalid params for ptz.stop");
    }

    #[test]
    fn lock_survives_a_poisoned_mutex() {
        let m = std::sync::Arc::new(Mutex::new(1));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("poison it");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(*lock(&m), 1);
    }

    #[test]
    fn error_helpers_use_fixed_codes() {
        assert_eq!(not_supported("x").code, NOT_SUPPORTED);
        assert_eq!(not_supported("x").message, "not supported: x");
        assert_eq!(method_not_found("a.b").code, METHOD_NOT_FOUND);
        assert_eq!(method_not_found("a.b").message, "method not found: a.b");
        assert_eq!(internal().code, INTERNAL);
        assert_eq!(to_json(&1).unwrap(), json!(1));
    }
}
