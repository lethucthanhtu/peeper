//! Live stream descriptor negotiation (`stream.open` / `stream.close`).
//!
//! Generates local LAN RTSP descriptors:
//! `rtsp://<ip>:554/cam/realmonitor?channel=1&subtype=0|1` with user `admin` and safety code.

use std::collections::HashMap;
use std::sync::Mutex;

use camdeck_bridge::proto::methods::{
    SecretValue, StreamCloseParams, StreamKind, StreamOpenParams, StreamOpenResult, WireAuth,
    WireCodec,
};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported, to_json};
use serde_json::Value;
use uuid::Uuid;

use crate::devices::DeviceBook;

/// Default simulated safety code.
const DEFAULT_SAFETY_CODE: &str = "SAFETY123456";

/// Manages active live stream sessions.
pub struct StreamManager {
    sessions: Mutex<HashMap<String, String>>, // sessionId -> deviceId
}

impl Default for StreamManager {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl StreamManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles `stream.open`.
    pub async fn open(&self, params: Value, book: &Mutex<DeviceBook>) -> Result<Value, RpcError> {
        let p: StreamOpenParams = camdeck_bridge_sdk::parse("stream.open", params)?;
        if !p.prefer.contains(&StreamKind::Rtsp) {
            return Err(not_supported("stream kind (only rtsp is supported)"));
        }

        let serial = crate::devices::serial_of(&p.device_id)
            .ok_or_else(|| invalid_params("unknown deviceId"))?;

        let ip = {
            let lock = book.lock().unwrap_or_else(|e| e.into_inner());
            lock.local_ip_of(serial)
                .unwrap_or_else(|| "192.168.1.100".to_string())
        };

        let subtype = if p.stream == "sub" { 1 } else { 0 };
        let url = format!("rtsp://{ip}:554/cam/realmonitor?channel=1&subtype={subtype}");
        let session_id = Uuid::new_v4().to_string();

        let desc = StreamOpenResult {
            session_id: session_id.clone(),
            kind: StreamKind::Rtsp,
            url,
            codec: WireCodec::H264,
            auth: Some(WireAuth {
                username: Some("admin".to_string()),
                credential_ref: None,
                secret: Some(SecretValue {
                    secret: DEFAULT_SAFETY_CODE.to_string(),
                }),
            }),
            expires_at: None,
        };

        {
            let mut lock = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            lock.insert(session_id, p.device_id);
        }

        to_json(&desc)
    }

    /// Handles `stream.close`.
    pub async fn close(&self, params: Value) -> Result<Value, RpcError> {
        let p: StreamCloseParams = camdeck_bridge_sdk::parse("stream.close", params)?;
        let mut lock = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        lock.remove(&p.session_id);
        Ok(Value::Null)
    }

    /// Closes all active stream sessions.
    pub async fn stop_all(&self) {
        let mut lock = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        lock.clear();
    }
}
