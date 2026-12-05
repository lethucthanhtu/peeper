//! The RPC error for a cloud error.

use camdeck_bridge_sdk::RpcError;
use serde_json::json;

use crate::api::ApiError;

/// The RPC error for a cloud error. The message never carries a secret.
pub fn rpc_err(e: &ApiError) -> RpcError {
    let mut err = RpcError::new(e.rpc_code(), e.to_string());
    if let ApiError::Vendor { code } = e {
        err.data = Some(json!({"vendorCode": code}));
    }
    err
}

#[cfg(test)]
mod tests {
    use camdeck_bridge::proto::codes;

    use super::*;

    #[test]
    fn rpc_err_includes_vendor_code_in_data() {
        let err = rpc_err(&ApiError::Vendor {
            code: "1141".into(),
        });
        assert_eq!(err.code, codes::VENDOR);
        assert_eq!(err.data, Some(json!({"vendorCode": "1141"})));
        assert_eq!(rpc_err(&ApiError::Timeout).data, None);
    }
}
