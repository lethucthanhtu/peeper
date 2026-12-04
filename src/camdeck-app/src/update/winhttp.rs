//! The real [`Http`] over WinHTTP, the Windows HTTP stack. TLS is done by the OS (SChannel), so
//! `peeper.exe` links no TLS library (ADR-0012, ADR-0024).

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_CONNECTION_ERROR, ERROR_WINHTTP_NAME_NOT_RESOLVED,
    ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_SECURE_INVALID_CERT, ERROR_WINHTTP_TIMEOUT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use super::url::{parse_https, resolve_redirect};
use super::{Http, HttpError, skipping};

const AGENT: &str = concat!("Peeper/", env!("CARGO_PKG_VERSION"));
const HEADERS: &str = "Accept: application/vnd.github+json, application/octet-stream\r\n";
const MAX_REDIRECTS: usize = 5;
const TIMEOUT_MS: i32 = 30_000;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An open WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Handle, HttpError> {
        if raw.is_null() {
            Err(last_error())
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

/// Maps the calling thread's last Windows error to an [`HttpError`].
fn last_error() -> HttpError {
    // SAFETY: reads the calling thread's last-error value; no pointers involved.
    let code = unsafe { GetLastError() }.0;
    from_code(code)
}

fn from_code(code: u32) -> HttpError {
    match code {
        ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_CONNECTION_ERROR
        | ERROR_WINHTTP_NAME_NOT_RESOLVED
        | ERROR_WINHTTP_TIMEOUT => HttpError::Offline,
        ERROR_WINHTTP_SECURE_FAILURE | ERROR_WINHTTP_SECURE_INVALID_CERT => HttpError::Tls,
        other => HttpError::Failed(format!("WinHTTP error {other}")),
    }
}

/// Maps a `windows` error (an HRESULT that wraps the Win32 code) the same way.
fn from_windows(e: &windows::core::Error) -> HttpError {
    from_code((e.code().0 as u32) & 0xFFFF)
}

/// WinHTTP, one session per client. Cheap to create; safe to share between threads.
pub struct WinHttpClient {
    session: Option<Handle>,
}

// SAFETY: a WinHTTP session handle may be used from any thread; WinHTTP serialises its use.
unsafe impl Send for WinHttpClient {}
// SAFETY: as above.
unsafe impl Sync for WinHttpClient {}

impl Default for WinHttpClient {
    fn default() -> Self {
        WinHttpClient::new()
    }
}

impl WinHttpClient {
    pub fn new() -> WinHttpClient {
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
            // TLS 1.2 and 1.3 only; an old Windows without 1.3 falls back to 1.2 alone.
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
        WinHttpClient { session }
    }

    /// One request, no redirect handling. Returns the status and, for a redirect, `Location`.
    fn request(
        &self,
        url: &str,
        offset: u64,
        max_bytes: u64,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<(u16, Option<String>), HttpError> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| HttpError::Failed("WinHTTP session unavailable".into()))?;
        let parsed = parse_https(url).ok_or_else(|| HttpError::BadUrl(url.to_owned()))?;
        let host = wide_null(&parsed.host);
        let path = wide_null(&parsed.path);
        let verb = wide_null("GET");
        let mut header_text = HEADERS.to_owned();
        if offset > 0 {
            header_text.push_str(&format!("Range: bytes={offset}-\r\n"));
        }
        let headers: Vec<u16> = header_text.encode_utf16().collect();

        // SAFETY: `session.0` is open; `host` is NUL-terminated UTF-16 that outlives the call.
        let connect = Handle::new(unsafe {
            WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parsed.port, 0)
        })?;
        // SAFETY: `connect.0` is open; `verb` and `path` are NUL-terminated UTF-16 that outlive
        // the call; null version, referrer and accept types select the defaults.
        let req = Handle::new(unsafe {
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
        // SAFETY: `req.0` is an open request; the buffer is a 4-byte DWORD.
        unsafe {
            WinHttpSetOption(Some(req.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never))
                .map_err(|e| from_windows(&e))?;
            WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0)
                .map_err(|e| from_windows(&e))?;
            WinHttpReceiveResponse(req.0, null_mut()).map_err(|e| from_windows(&e))?;
        }

        let mut status: u32 = 0;
        let mut len = size_of::<u32>() as u32;
        // SAFETY: `status` is a writable DWORD of `len` bytes, as WINHTTP_QUERY_FLAG_NUMBER
        // requires; no name and no index are used.
        unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut len,
                null_mut(),
            )
            .map_err(|e| from_windows(&e))?;
        }
        let status = u16::try_from(status).unwrap_or(0);

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok((status, query_location(&req)));
        }
        if !(200..300).contains(&status) {
            return Ok((status, None));
        }

        // A 200 to a range request is the whole body: skip what the caller already has.
        let mut skip_sink;
        let sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()> = if status == 200 && offset > 0 {
            skip_sink = skipping(offset, sink);
            &mut skip_sink
        } else {
            sink
        };
        let max_bytes = if status == 200 {
            max_bytes.saturating_add(offset)
        } else {
            max_bytes
        };
        let mut buf = vec![0u8; 64 * 1024];
        let mut total: u64 = 0;
        loop {
            let mut read: u32 = 0;
            // SAFETY: `buf` is writable for `buf.len()` bytes; `read` is a writable DWORD.
            unsafe {
                WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read)
                    .map_err(|e| from_windows(&e))?;
            }
            if read == 0 {
                break;
            }
            total += u64::from(read);
            if total > max_bytes {
                return Err(HttpError::TooLarge);
            }
            sink(&buf[..read as usize]).map_err(|e| HttpError::Sink(e.to_string()))?;
        }
        Ok((status, None))
    }
}

/// The `Location` header of a redirect response.
fn query_location(req: &Handle) -> Option<String> {
    let mut len: u32 = 0;
    // SAFETY: a null buffer with `len` 0 only asks for the needed size (an error is expected).
    unsafe {
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            None,
            &mut len,
            null_mut(),
        );
    }
    if len == 0 || len > 16 * 1024 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
    let mut cap = (buf.len() * 2) as u32;
    // SAFETY: `buf` is writable for `cap` bytes and `cap` is passed in.
    let ok = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut cap,
            null_mut(),
        )
    };
    ok.ok()?;
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

impl Http for WinHttpClient {
    fn get(
        &self,
        url: &str,
        offset: u64,
        max_bytes: u64,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError> {
        let mut current = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let base = parse_https(&current).ok_or(HttpError::BadUrl(current.clone()))?;
            let (status, location) = self.request(&current, offset, max_bytes, sink)?;
            let Some(location) = location else {
                return Ok(status);
            };
            current = resolve_redirect(&base, &location)
                .filter(|u| parse_https(u).is_some())
                .ok_or(HttpError::BadUrl(location))?;
        }
        Err(HttpError::Failed("too many redirects".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_codes_map_to_offline_and_tls() {
        assert_eq!(
            from_code(ERROR_WINHTTP_NAME_NOT_RESOLVED),
            HttpError::Offline
        );
        assert_eq!(from_code(ERROR_WINHTTP_CANNOT_CONNECT), HttpError::Offline);
        assert_eq!(from_code(ERROR_WINHTTP_TIMEOUT), HttpError::Offline);
        assert_eq!(from_code(ERROR_WINHTTP_SECURE_FAILURE), HttpError::Tls);
        assert!(matches!(from_code(1), HttpError::Failed(_)));
    }

    #[test]
    fn a_non_https_or_foreign_url_is_refused_before_any_network_call() {
        let c = WinHttpClient::new();
        let mut sink = |_: &[u8]| Ok(());
        for bad in ["http://github.com/x", "https://evil.example/x"] {
            assert!(matches!(
                c.get(bad, 0, 10, &mut sink),
                Err(HttpError::BadUrl(_))
            ));
        }
    }
}
