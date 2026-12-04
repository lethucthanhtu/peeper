//! The named pipe `peeper-mcp` connects to (ADR-0038): same user only, local only.
//!
//! The only unsafe code of the MCP feature lives here: reading the current user's SID and
//! turning it into a protected DACL for the pipe. Everything else is in [`crate::mcp`].

use std::io;

use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};

/// The SID of the user this process runs as, in `S-1-5-...` text form.
pub fn current_user_sid() -> io::Result<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo handle; `token` is a valid out pointer.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| io::Error::other(format!("open process token: {e}")))?;
    }
    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is the token handle OpenProcessToken opened; it is closed only here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(token);

    let mut len = 0u32;
    // SAFETY: A size query: no buffer, `len` is a valid out pointer.
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
    }
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    // 8-byte aligned storage for the TOKEN_USER the call writes into.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `buf` is at least `len` bytes long, as GetTokenInformation asked for.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .map_err(|e| io::Error::other(format!("get token user: {e}")))?;
    }

    // SAFETY: GetTokenInformation filled `buf` with a TOKEN_USER; `buf` is aligned for it and
    // outlives the reference.
    let token_user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_pwstr = windows::core::PWSTR::null();
    // SAFETY: The SID points into `buf`, which is alive; `sid_pwstr` is a valid out pointer.
    unsafe {
        ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr)
            .map_err(|e| io::Error::other(format!("convert sid to string: {e}")))?;
    }
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated wide string.
    let sid_str = unsafe { sid_pwstr.to_string() }
        .map_err(|e| io::Error::other(format!("decode sid string: {e}")));
    // SAFETY: `sid_pwstr` came from ConvertSidToStringSidW and is freed once, here.
    unsafe {
        LocalFree(Some(HLOCAL(sid_pwstr.0 as _)));
    }
    sid_str
}

/// A security descriptor that gives the current user, and nobody else, full access.
struct PipeSecurity {
    attrs: windows::Win32::Security::SECURITY_ATTRIBUTES,
    sd: windows::Win32::Security::PSECURITY_DESCRIPTOR,
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // SAFETY: `self.sd` came from ConvertStringSecurityDescriptorToSecurityDescriptorW and is
        // freed once.
        unsafe {
            if !self.sd.0.is_null() {
                windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                    self.sd.0,
                )));
            }
        }
    }
}

impl PipeSecurity {
    fn for_current_user() -> io::Result<Self> {
        use windows::Win32::Foundation::FALSE;
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
        use windows::core::PCWSTR;

        let sid = current_user_sid()?;
        let sddl = format!("D:P(A;;GA;;;{sid})");
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();

        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `wide` is NUL-terminated and outlives the call; `sd` is a valid out pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| io::Error::other(format!("convert sddl: {e}")))?;
        }

        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: FALSE,
        };
        Ok(Self { attrs, sd })
    }
}

/// One duplex, byte-mode pipe instance that only the current user can open and that refuses
/// remote clients. `first` makes creation fail when the name is already taken, so nobody else can
/// stand in for Peeper.
pub fn new_server(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let mut sec = PipeSecurity::for_current_user()?;
    // SAFETY: `sec` outlives the call and holds a valid SECURITY_ATTRIBUTES for it.
    unsafe {
        ServerOptions::new()
            .pipe_mode(PipeMode::Byte)
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                &mut sec.attrs as *mut _ as *mut std::ffi::c_void,
            )
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle;

    use super::*;

    fn unique_name() -> String {
        format!(
            r"\\.\pipe\peeper-mcp-test-{}",
            uuid::Uuid::new_v4().simple()
        )
    }

    /// True when `sddl` names `sid`, either literally or by the alias Windows prints for the
    /// built-in Administrator (RID 500 prints as `LA`; CI runners run as that account).
    fn sddl_names_sid(sddl: &str, sid: &str) -> bool {
        if sddl.contains(&format!(";;;{sid})")) {
            return true;
        }
        sid.starts_with("S-1-5-21-") && sid.ends_with("-500") && sddl.contains(";;;LA)")
    }

    #[tokio::test]
    async fn the_pipe_allows_only_the_current_user() {
        use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_KERNEL_OBJECT,
        };
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

        let server = new_server(&unique_name(), true).unwrap();
        let handle = HANDLE(server.as_raw_handle() as _);

        let mut p_sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `handle` is the live pipe handle; `p_sd` is a valid out pointer.
        let ret = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&mut p_sd),
            )
        };
        assert!(ret.is_ok(), "GetSecurityInfo failed: {ret:?}");

        let mut sddl_pwstr = windows::core::PWSTR::null();
        // SAFETY: `p_sd` came from GetSecurityInfo; `sddl_pwstr` is a valid out pointer.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                p_sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut sddl_pwstr,
                None,
            )
            .unwrap();
        }
        // SAFETY: The conversion above returned a NUL-terminated wide string.
        let sddl = unsafe { sddl_pwstr.to_string().unwrap() };
        // SAFETY: Both buffers were allocated by the calls above and are freed once, here.
        unsafe {
            LocalFree(Some(HLOCAL(sddl_pwstr.0 as _)));
            LocalFree(Some(HLOCAL(p_sd.0)));
        }

        let user_sid = current_user_sid().unwrap();
        assert!(
            sddl_names_sid(&sddl, &user_sid),
            "SDDL must name the current user: {sddl}"
        );
        assert!(
            sddl.contains("D:P(A;;FA;;;") || sddl.contains("D:P(A;;GA;;;"),
            "SDDL must be a protected DACL with full access: {sddl}"
        );
        for everyone in [";;;WD)", ";;;AU)", ";;;BU)", ";;;NU)", ";;;AN)"] {
            assert!(
                !sddl.contains(everyone),
                "SDDL must not grant access to a group ({everyone}): {sddl}"
            );
        }
        assert_eq!(
            sddl.matches("(A;").count(),
            1,
            "exactly one allow entry, for the user: {sddl}"
        );
    }

    #[tokio::test]
    async fn a_second_server_with_the_same_name_cannot_be_created() {
        let name = unique_name();
        let _held = new_server(&name, true).unwrap();
        assert!(
            new_server(&name, true).is_err(),
            "first_pipe_instance(true)"
        );
    }

    #[tokio::test]
    async fn the_current_user_can_open_it_and_talk_both_ways() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::windows::named_pipe::ClientOptions;

        let name = unique_name();
        let server = new_server(&name, true).unwrap();
        let task = tokio::spawn(async move {
            let mut server = server;
            server.connect().await.unwrap();
            let mut b = [0u8; 4];
            server.read_exact(&mut b).await.unwrap();
            server.write_all(&b).await.unwrap();
            server.flush().await.unwrap();
        });
        let mut client = ClientOptions::new().open(&name).unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut back = [0u8; 4];
        client.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"ping");
        task.await.unwrap();
    }

    #[test]
    fn the_sid_text_is_a_sid() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
    }
}
