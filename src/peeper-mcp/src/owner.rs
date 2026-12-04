//! Who owns the pipe we just opened (ADR-0038).
//!
//! Anyone running as the same Windows user could create a pipe with Peeper's name before Peeper
//! does and then read what an agent asks for. So before a single byte is sent, the pipe's server
//! process is looked up and its executable must be the `peeper.exe` next to this program.
//! This is the only unsafe code in `peeper-mcp`.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;

use peeper_mcp::Peer;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// The server end of a connected client pipe.
pub struct PipeOwner<'a, T: AsRawHandle>(pub &'a T);

impl<T: AsRawHandle> Peer for PipeOwner<'_, T> {
    fn image_path(&self) -> io::Result<PathBuf> {
        let pipe = HANDLE(self.0.as_raw_handle());
        let mut pid = 0u32;
        // SAFETY: `pipe` is the live handle of a connected named pipe; `pid` is a valid out pointer.
        unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) }
            .map_err(|e| io::Error::other(format!("server process id: {e}")))?;
        // SAFETY: A plain query-only open of a process id; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|e| io::Error::other(format!("open server process: {e}")))?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` holds `len` UTF-16 units and outlives the call; `process` is open.
        let queried = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        // SAFETY: `process` came from OpenProcess above and is closed exactly once.
        unsafe {
            let _ = CloseHandle(process);
        }
        queried.map_err(|e| io::Error::other(format!("server image path: {e}")))?;
        Ok(PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

    use peeper_mcp::check_peer;
    use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};

    use super::*;

    #[tokio::test]
    async fn the_owner_of_a_real_pipe_is_this_very_program() {
        let name = format!(r"\\.\pipe\peeper-mcp-owner-test-{}", std::process::id());
        let _server = ServerOptions::new().create(&name).unwrap();
        let client = ClientOptions::new().open(&name).unwrap();
        let me = std::env::current_exe().unwrap();
        assert_eq!(PipeOwner(&client).image_path().unwrap(), me);
        assert!(check_peer(&PipeOwner(&client), &me).is_ok());
        let other = me.with_file_name("peeper.exe");
        assert!(check_peer(&PipeOwner(&client), &other).is_err());
    }
}
