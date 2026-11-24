//! JSON-RPC 2.0 message types and parsing (bp §3).

use schemars::JsonSchema;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::proto::codes::{INVALID_REQUEST, PARSE_ERROR};

/// A JSON-RPC request id: an integer, a string, or `null` (only in error replies to
/// unparsable input).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Id {
    /// Integer id.
    Num(i64),
    /// String id.
    Str(String),
    /// `null`.
    Null,
}

/// A JSON-RPC error object. `message` is English and for logs only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RpcError {
    /// Error code, see [`crate::proto::codes`].
    pub code: i32,
    /// English message for logs.
    pub message: String,
    /// Structured details, per code (bp §10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// An error with no `data`.
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rpc error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

/// One JSON-RPC 2.0 message. Batches are not part of camdeck-bridge/1.
///
/// `params` is `None` when the field is absent and `Some(Value::Null)` when it is `null`.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A call that expects a response.
    Request {
        /// Request id.
        id: Id,
        /// Method name.
        method: String,
        /// Raw params.
        params: Option<Value>,
    },
    /// A call with no response.
    Notification {
        /// Method name.
        method: String,
        /// Raw params.
        params: Option<Value>,
    },
    /// A successful response.
    Response {
        /// Id of the request answered.
        id: Id,
        /// Raw result.
        result: Value,
    },
    /// An error response.
    ErrorResponse {
        /// Id of the request answered (`null` if it could not be read).
        id: Id,
        /// The error.
        error: RpcError,
    },
}

impl Message {
    /// Parses one frame body.
    ///
    /// Invalid JSON yields −32700. A batch (array), a non-object, a missing or wrong
    /// `jsonrpc`, or an object that is neither a call nor a response yields −32600.
    /// Unknown fields are ignored.
    pub fn parse(bytes: &[u8]) -> Result<Message, RpcError> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|e| RpcError::new(PARSE_ERROR, format!("parse error: {e}")))?;
        let mut obj = match value {
            Value::Object(obj) => obj,
            Value::Array(_) => return Err(invalid("batches are not supported")),
            _ => return Err(invalid("message is not a JSON object")),
        };
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(invalid("jsonrpc must be \"2.0\""));
        }
        let id = match obj.remove("id") {
            None => None,
            Some(v) => Some(
                serde_json::from_value::<Id>(v)
                    .map_err(|_| invalid("id must be an integer, string or null"))?,
            ),
        };
        if let Some(method) = obj.remove("method") {
            let Value::String(method) = method else {
                return Err(invalid("method must be a string"));
            };
            let params = obj.remove("params");
            return Ok(match id {
                Some(id) => Message::Request { id, method, params },
                None => Message::Notification { method, params },
            });
        }
        let id = id.ok_or_else(|| invalid("response without id"))?;
        match (obj.remove("result"), obj.remove("error")) {
            (Some(result), None) => Ok(Message::Response { id, result }),
            (None, Some(error)) => {
                let error =
                    serde_json::from_value(error).map_err(|_| invalid("malformed error object"))?;
                Ok(Message::ErrorResponse { id, error })
            }
            _ => Err(invalid(
                "response must have exactly one of result and error",
            )),
        }
    }

    /// Serializes the message to a frame body.
    #[allow(clippy::expect_used, reason = "a Message holds only JSON values")]
    pub fn to_vec(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a Message always serializes")
    }
}

fn invalid(msg: &str) -> RpcError {
    RpcError::new(INVALID_REQUEST, format!("invalid request: {msg}"))
}

impl Serialize for Message {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("jsonrpc", "2.0")?;
        match self {
            Message::Request { id, method, params } => {
                m.serialize_entry("id", id)?;
                m.serialize_entry("method", method)?;
                if let Some(p) = params {
                    m.serialize_entry("params", p)?;
                }
            }
            Message::Notification { method, params } => {
                m.serialize_entry("method", method)?;
                if let Some(p) = params {
                    m.serialize_entry("params", p)?;
                }
            }
            Message::Response { id, result } => {
                m.serialize_entry("id", id)?;
                m.serialize_entry("result", result)?;
            }
            Message::ErrorResponse { id, error } => {
                m.serialize_entry("id", id)?;
                m.serialize_entry("error", error)?;
            }
        }
        m.end()
    }
}

/// JSON Schemas of the four message envelopes, keyed by definition name. `id_ref` and
/// `error_ref` point at the `Id` and `RpcError` definitions.
pub(crate) fn envelope_schemas(id_ref: &Value, error_ref: &Value) -> Map<String, Value> {
    let jsonrpc = json!({ "const": "2.0" });
    let method = json!({ "type": "string" });
    let mut defs = Map::new();
    defs.insert(
        "Request".into(),
        json!({
            "type": "object",
            "properties": { "jsonrpc": jsonrpc, "id": id_ref, "method": method, "params": true },
            "required": ["jsonrpc", "id", "method"],
        }),
    );
    defs.insert(
        "Notification".into(),
        json!({
            "type": "object",
            "properties": { "jsonrpc": jsonrpc, "method": method, "params": true },
            "required": ["jsonrpc", "method"],
            "not": { "required": ["id"] },
        }),
    );
    defs.insert(
        "Response".into(),
        json!({
            "type": "object",
            "properties": { "jsonrpc": jsonrpc, "id": id_ref, "result": true },
            "required": ["jsonrpc", "id", "result"],
            "not": { "anyOf": [{ "required": ["method"] }, { "required": ["error"] }] },
        }),
    );
    defs.insert(
        "ErrorResponse".into(),
        json!({
            "type": "object",
            "properties": { "jsonrpc": jsonrpc, "id": id_ref, "error": error_ref },
            "required": ["jsonrpc", "id", "error"],
            "not": { "anyOf": [{ "required": ["method"] }, { "required": ["result"] }] },
        }),
    );
    defs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::codes::{INVALID_REQUEST, PARSE_ERROR};

    #[test]
    fn parse_rejects_batch_and_garbage() {
        assert_eq!(Message::parse(b"[]").unwrap_err().code, INVALID_REQUEST);
        assert_eq!(Message::parse(b"{not json").unwrap_err().code, PARSE_ERROR);
        assert_eq!(Message::parse(b"1").unwrap_err().code, INVALID_REQUEST);
        assert_eq!(
            Message::parse(br#"{"id":1,"method":"x"}"#)
                .unwrap_err()
                .code,
            INVALID_REQUEST
        );
    }

    #[test]
    fn parse_classifies_each_kind() {
        let m =
            Message::parse(br#"{"jsonrpc":"2.0","id":1,"method":"m","params":{},"x":1}"#).unwrap();
        assert!(
            matches!(m, Message::Request { id: Id::Num(1), ref method, params: Some(_) } if method == "m")
        );
        let m = Message::parse(br#"{"jsonrpc":"2.0","method":"n"}"#).unwrap();
        assert!(matches!(m, Message::Notification { params: None, .. }));
        let m = Message::parse(br#"{"jsonrpc":"2.0","id":"a","result":null}"#).unwrap();
        assert_eq!(
            m,
            Message::Response {
                id: Id::Str("a".into()),
                result: Value::Null
            }
        );
        let m =
            Message::parse(br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"x"}}"#)
                .unwrap();
        assert!(
            matches!(m, Message::ErrorResponse { id: Id::Null, ref error } if error.code == PARSE_ERROR)
        );
    }

    #[test]
    fn serialize_roundtrips() {
        for m in [
            Message::Request {
                id: Id::Num(7),
                method: "shutdown".into(),
                params: Some(Value::Null),
            },
            Message::Notification {
                method: "exit".into(),
                params: None,
            },
            Message::Response {
                id: Id::Num(2),
                result: Value::Null,
            },
            Message::ErrorResponse {
                id: Id::Null,
                error: RpcError::new(PARSE_ERROR, "bad"),
            },
        ] {
            assert_eq!(Message::parse(&m.to_vec()).unwrap(), m);
        }
        let v: Value = serde_json::from_slice(
            &Message::Notification {
                method: "exit".into(),
                params: None,
            }
            .to_vec(),
        )
        .unwrap();
        assert_eq!(v, json!({"jsonrpc":"2.0","method":"exit"}));
    }
}
