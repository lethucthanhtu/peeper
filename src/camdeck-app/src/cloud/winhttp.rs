//! [`ApiHttp`] over WinHTTP. TLS is done by the OS (SChannel), so `peeper.exe` links no TLS
//! library (ADR-0012, ADR-0024). Requests go only to the configured host over HTTPS, never
//! follow a redirect, and read at most [`MAX_BODY`] bytes.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_CONNECTION_ERROR, ERROR_WINHTTP_NAME_NOT_RESOLVED,
    ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_SECURE_INVALID_CERT, ERROR_WINHTTP_TIMEOUT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use super::config::SyncConfig;
use super::http::{ApiHttp, ApiRequest, ApiResponse, NetError};

const AGENT: &str = concat!("Peeper/", env!("CARGO_PKG_VERSION"));
const TIMEOUT_MS: i32 = 30_000;
/// Largest answer read. It only stops a runaway body; normal answers are far smaller.
const MAX_BODY: usize = 8 * 1024 * 1024;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An open WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Handle, NetError> {
        if raw.is_null() {
            // SAFETY: reads the calling thread's last-error value; no pointers involved.
            Err(from_code(unsafe { GetLastError() }.0))
        } else {
            Ok(Handle(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful WinHTTP open/connect/open-request call and
        // is closed exactly once, here. Children are dropped before their parents.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn from_code(code: u32) -> NetError {
    match code {
        ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_CONNECTION_ERROR
        | ERROR_WINHTTP_NAME_NOT_RESOLVED
        | ERROR_WINHTTP_TIMEOUT => NetError::Offline,
        ERROR_WINHTTP_SECURE_FAILURE | ERROR_WINHTTP_SECURE_INVALID_CERT => NetError::Tls,
        other => NetError::Other(format!("WinHTTP error {other}")),
    }
}

fn from_windows(e: &windows::core::Error) -> NetError {
    from_code((e.code().0 as u32) & 0xFFFF)
}

/// The sync backend over WinHTTP. Safe to share between threads.
pub struct WinHttpApi {
    session: Option<Handle>,
    config: SyncConfig,
}

// SAFETY: a WinHTTP session handle may be used from any thread; WinHTTP serialises its use.
unsafe impl Send for WinHttpApi {}
// SAFETY: as above.
unsafe impl Sync for WinHttpApi {}

impl WinHttpApi {
    pub fn new(config: SyncConfig) -> WinHttpApi {
        let agent = wide_null(AGENT);
        // SAFETY: `agent` is NUL-terminated UTF-16 that outlives the call; the proxy
        // arguments are null as WINHTTP_NO_PROXY_NAME and WINHTTP_NO_PROXY_BYPASS require.
        let raw = unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        let session = Handle::new(raw).ok();
        if let Some(s) = &session {
            let both = (WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3)
                .to_le_bytes();
            let only12 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2.to_le_bytes();
            // SAFETY: `s.0` is an open session; the buffer is a 4-byte DWORD.
            unsafe {
                if WinHttpSetOption(Some(s.0), WINHTTP_OPTION_SECURE_PROTOCOLS, Some(&both))
                    .is_err()
                {
                    let _ =
                        WinHttpSetOption(Some(s.0), WINHTTP_OPTION_SECURE_PROTOCOLS, Some(&only12));
                }
                let _ = WinHttpSetTimeouts(s.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
            }
        }
        WinHttpApi { session, config }
    }
}

/// Header block for `req`: the fixed ones, then the request's own. `None` if any value could
/// split a header.
fn header_block(config: &SyncConfig, req: &ApiRequest) -> Option<String> {
    let mut text = format!(
        "apikey: {}\r\nAccept: application/json\r\nContent-Type: application/json\r\n",
        config.anon_key()
    );
    for (name, value) in &req.headers {
        if value.bytes().any(|b| b == b'\r' || b == b'\n') {
            return None;
        }
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    Some(text)
}

impl ApiHttp for WinHttpApi {
    fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| NetError::Other("WinHTTP session unavailable".into()))?;
        if !req.path_and_query.starts_with('/')
            || req
                .path_and_query
                .bytes()
                .any(|b| b.is_ascii_control() || b == b' ')
        {
            return Err(NetError::Other("bad request path".into()));
        }
        let headers = header_block(&self.config, req)
            .ok_or_else(|| NetError::Other("bad header value".into()))?;
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let host = wide_null(self.config.host());
        let path = wide_null(&req.path_and_query);
        let verb = wide_null(req.method.as_str());
        let body = req.body.as_deref().unwrap_or("").as_bytes();
        let body_len = u32::try_from(body.len()).map_err(|_| NetError::TooLarge)?;

        // SAFETY: `session.0` is open; `host` is NUL-terminated UTF-16 that outlives the call.
        let connect = Handle::new(unsafe {
            WinHttpConnect(session.0, PCWSTR(host.as_ptr()), self.config.port(), 0)
        })?;
        // SAFETY: `connect.0` is open; `verb` and `path` are NUL-terminated UTF-16 that outlive
        // the call; null version, referrer and accept types select the defaults.
        let request = Handle::new(unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        })?;
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes();
        let body_ptr = (!body.is_empty()).then(|| body.as_ptr().cast::<c_void>());
        // SAFETY: `request.0` is an open request; the option buffer is a 4-byte DWORD;
        // `headers` and `body` outlive the synchronous send, and the lengths match them.
        unsafe {
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&never),
            )
            .map_err(|e| from_windows(&e))?;
            WinHttpSendRequest(request.0, Some(&headers), body_ptr, body_len, body_len, 0)
                .map_err(|e| from_windows(&e))?;
            WinHttpReceiveResponse(request.0, null_mut()).map_err(|e| from_windows(&e))?;
        }

        let mut status: u32 = 0;
        let mut len = size_of::<u32>() as u32;
        // SAFETY: `status` is a writable DWORD of `len` bytes, as WINHTTP_QUERY_FLAG_NUMBER
        // requires; no name and no index are used.
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut len,
                null_mut(),
            )
            .map_err(|e| from_windows(&e))?;
        }
        let status = u16::try_from(status).unwrap_or(0);

        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            // SAFETY: `buf` is writable for `buf.len()` bytes; `read` is a writable DWORD.
            unsafe {
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
                .map_err(|e| from_windows(&e))?;
            }
            if read == 0 {
                break;
            }
            if out.len() + read as usize > MAX_BODY {
                return Err(NetError::TooLarge);
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        Ok(ApiResponse {
            status,
            body: String::from_utf8_lossy(&out).into_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_codes_map_to_offline_and_tls() {
        assert_eq!(
            from_code(ERROR_WINHTTP_NAME_NOT_RESOLVED),
            NetError::Offline
        );
        assert_eq!(from_code(ERROR_WINHTTP_TIMEOUT), NetError::Offline);
        assert_eq!(from_code(ERROR_WINHTTP_SECURE_INVALID_CERT), NetError::Tls);
        assert!(matches!(from_code(1), NetError::Other(_)));
    }

    #[test]
    fn a_header_or_path_that_could_split_the_request_is_refused_before_any_network_call() {
        let cfg = SyncConfig::new("https://abc.supabase.co", "anon").unwrap();
        let req = ApiRequest::get("/rest/v1/x").bearer("a\r\nX-Evil: 1");
        assert!(header_block(&cfg, &req).is_none());
        let ok = header_block(&cfg, &ApiRequest::get("/x").bearer("t")).unwrap();
        assert!(ok.starts_with("apikey: anon\r\n"));
        assert!(ok.ends_with("Authorization: Bearer t\r\n"));
        let rpc = header_block(&cfg, &ApiRequest::rpc("commit", "{}".into()).bearer("t")).unwrap();
        assert!(rpc.contains("\r\nContent-Profile: peeper\r\n"), "{rpc}");
        let get = header_block(&cfg, &ApiRequest::rest_get("devices")).unwrap();
        assert!(get.ends_with("\r\nAccept-Profile: peeper\r\n"), "{get}");
        let mut evil = ApiRequest::get("/rest/v1/x");
        evil.headers
            .push(("Accept-Profile", "peeper\r\nX-Evil: 1".into()));
        assert!(header_block(&cfg, &evil).is_none());

        let api = WinHttpApi::new(cfg);
        for bad in ["rest/v1/x", "/a b", "/a\r\nHost: evil"] {
            assert!(matches!(
                api.send(&ApiRequest::get(bad)),
                Err(NetError::Other(_))
            ));
        }
        let crlf = ApiRequest::get("/x").bearer("a\nb");
        assert!(matches!(api.send(&crlf), Err(NetError::Other(_))));
    }
}
