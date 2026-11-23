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

pub use crate::urlenc::{enc, form};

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
