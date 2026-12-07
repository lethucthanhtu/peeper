//! Minimal HTTPS client over WinHTTP (system TLS, no new crate). Bodies and headers may carry
//! secrets: this module never logs them; callers redact before printing anything.

use std::ptr::null;

use windows_sys::Win32::Networking::WinHttp::*;

use crate::win::wide;

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
}

struct H(*mut core::ffi::c_void);

impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn last(op: &str) -> String {
    format!("{op} failed ({})", std::io::Error::last_os_error())
}

/// Makes WinHTTP return a 3xx reply as it is instead of following it. The default policy follows
/// redirects to any host and re-sends the request headers (session id, tokens) with it, and
/// nothing here relies on a redirect: `cloud.rs` handles the EZVIZ area switch itself, after a
/// check of the new host.
///
/// # Safety
/// `request` must be a valid WinHTTP request handle.
unsafe fn never_redirect(request: *mut core::ffi::c_void) -> Result<(), String> {
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let ok = unsafe {
        WinHttpSetOption(
            request,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&raw const policy).cast(),
            size_of::<u32>() as u32,
        )
    };
    if ok == 0 {
        return Err(last("WinHttpSetOption(redirect policy)"));
    }
    Ok(())
}

/// Sends one HTTPS request to `host:443`. `headers` are `Name: value` pairs.
pub fn request(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Response, String> {
    unsafe {
        let ua = wide("ezviz-cas/0.1");
        let s = H(WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if s.0.is_null() {
            return Err(last("WinHttpOpen"));
        }
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 20_000);
        let c = H(WinHttpConnect(
            s.0,
            wide(host).as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if c.0.is_null() {
            return Err(last("WinHttpConnect"));
        }
        let r = H(WinHttpOpenRequest(
            c.0,
            wide(method).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if r.0.is_null() {
            return Err(last("WinHttpOpenRequest"));
        }
        never_redirect(r.0)?;
        let hdr: String = headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        let hw = wide(&hdr);
        let hlen = if hdr.is_empty() {
            0
        } else {
            (hw.len() - 1) as u32
        };
        if WinHttpSendRequest(
            r.0,
            hw.as_ptr(),
            hlen,
            body.as_ptr() as _,
            body.len() as u32,
            body.len() as u32,
            0,
        ) == 0
        {
            return Err(last("WinHttpSendRequest"));
        }
        if WinHttpReceiveResponse(r.0, std::ptr::null_mut()) == 0 {
            return Err(last("WinHttpReceiveResponse"));
        }
        let mut status = 0u32;
        let mut sz = 4u32;
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as _,
            &mut sz,
            std::ptr::null_mut(),
        );
        let mut out = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(r.0, &mut avail) == 0 {
                return Err(last("WinHttpQueryDataAvailable"));
            }
            if avail == 0 {
                break;
            }
            let start = out.len();
            out.resize(start + avail as usize, 0);
            let mut got = 0u32;
            if WinHttpReadData(r.0, out[start..].as_mut_ptr() as _, avail, &mut got) == 0 {
                return Err(last("WinHttpReadData"));
            }
            out.truncate(start + got as usize);
            if out.len() > 8 << 20 {
                return Err("response too large".into());
            }
        }
        Ok(Response { status, body: out })
    }
}

/// The real transport for [`crate::cloud::Cloud`].
pub struct WinHttp;

impl crate::cloud::Transport for WinHttp {
    fn call(
        &self,
        method: &str,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u32, Vec<u8>), String> {
        request(method, host, path, headers, body).map(|r| (r.status, r.body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the redirect policy of a request handle. No connection is made: WinHTTP opens the
    /// socket only on `WinHttpSendRequest`.
    #[test]
    fn requests_never_follow_redirects() {
        unsafe {
            let ua = wide("ezviz-cas-test");
            let s = H(WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ));
            assert!(!s.0.is_null(), "{}", last("WinHttpOpen"));
            let c = H(WinHttpConnect(
                s.0,
                wide("localhost").as_ptr(),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            ));
            assert!(!c.0.is_null(), "{}", last("WinHttpConnect"));
            let r = H(WinHttpOpenRequest(
                c.0,
                wide("GET").as_ptr(),
                wide("/").as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ));
            assert!(!r.0.is_null(), "{}", last("WinHttpOpenRequest"));
            let policy = |h: *mut core::ffi::c_void| {
                let mut v = u32::MAX;
                let mut len = size_of::<u32>() as u32;
                let ok = WinHttpQueryOption(
                    h,
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    (&raw mut v).cast(),
                    &mut len,
                );
                assert_ne!(ok, 0, "{}", last("WinHttpQueryOption"));
                v
            };
            assert_eq!(
                policy(r.0),
                WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
                "WinHTTP follows redirects by default"
            );
            never_redirect(r.0).unwrap();
            assert_eq!(policy(r.0), WINHTTP_OPTION_REDIRECT_POLICY_NEVER);
        }
    }

    /// `request` must apply the policy itself: a stale handle (not a request) is refused.
    #[test]
    fn never_redirect_reports_a_failed_set() {
        let r = unsafe { never_redirect(std::ptr::null_mut()) };
        assert!(r.unwrap_err().contains("redirect policy"));
    }
}
