//! JSON-RPC 2.0 and camdeck-bridge/1 error codes (bp §10).

/// Invalid JSON was received.
pub const PARSE_ERROR: i32 = -32700;
/// The JSON is not a valid request object (this includes batches).
pub const INVALID_REQUEST: i32 = -32600;
/// The method does not exist; the core treats it as NotSupported.
pub const METHOD_NOT_FOUND: i32 = -32601;
/// Invalid method parameters.
pub const INVALID_PARAMS: i32 = -32602;
/// No common protocol version. `data: { supported: [..] }`.
pub const INCOMPATIBLE: i32 = -32001;
/// The capability is absent. `data: { capability }`.
pub const NOT_SUPPORTED: i32 = -32010;
/// Authentication required. `data: { accountId?, userAction? }`.
pub const AUTH: i32 = -32020;
/// The device is offline. `data: { deviceId }`.
pub const OFFLINE: i32 = -32030;
/// The vendor call timed out.
pub const TIMEOUT: i32 = -32031;
/// Rate limited. `data: { retryAfterMs }`.
pub const RATE_LIMITED: i32 = -32040;
/// Vendor error. `data: { vendorCode?, vendorMessage? }`.
pub const VENDOR: i32 = -32050;
/// Internal bridge error.
pub const INTERNAL: i32 = -32099;
