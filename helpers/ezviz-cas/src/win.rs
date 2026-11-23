//! Windows plumbing: low-integrity relaunch and in-place DLL loading (ported from
//! spikes/s2/probe.c). The vendor DLLs are loaded from their install folder; nothing is
//! copied, and the low-IL token stops them writing into that folder.

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetLengthSid, GetSidSubAuthority, GetSidSubAuthorityCount,
    GetTokenInformation, PSID, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
    TokenPrimary,
};
use windows_sys::Win32::System::LibraryLoader::{
    AddDllDirectory, GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
    PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};

/// `SE_GROUP_INTEGRITY` (winnt.h); not exported by windows-sys under the features we enable.
const SE_GROUP_INTEGRITY: u32 = 0x20;

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Quotes one argument for CreateProcess the way CommandLineToArgvW parses it.
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_owned();
    }
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Integrity RID of this process (0x1000 low, 0x2000 medium).
pub fn integrity_rid() -> Option<u32> {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        let mut buf = [0u8; 256];
        let mut len = 0;
        let ok = GetTokenInformation(
            tok,
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut len,
        );
        CloseHandle(tok);
        if ok == 0 {
            return None;
        }
        let tml = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let sid = tml.Label.Sid;
        let n = *GetSidSubAuthorityCount(sid);
        Some(*GetSidSubAuthority(sid, n as u32 - 1))
    }
}

/// Runs this exe again with `args` at LOW integrity, inheriting stdio, and returns its exit code.
/// Secrets must not be passed in `args` (command lines are visible to other processes); the
/// child reads them from the inherited stdin instead.
pub fn run_low_il(args: &[String]) -> Result<u32, String> {
    unsafe {
        let mut tok: HANDLE = null_mut();
        let mut dup: HANDLE = null_mut();
        let mut sid: PSID = null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY,
            &mut tok,
        ) == 0
            || DuplicateTokenEx(
                tok,
                0,
                null(),
                SecurityImpersonation,
                TokenPrimary,
                &mut dup,
            ) == 0
            || ConvertStringSidToSidW(wide("S-1-16-4096").as_ptr(), &mut sid) == 0
        {
            return Err(format!("token setup failed {}", GetLastError()));
        }
        CloseHandle(tok);
        let tml = TOKEN_MANDATORY_LABEL {
            Label: windows_sys::Win32::Security::SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        let size = size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid);
        if SetTokenInformation(
            dup,
            TokenIntegrityLevel,
            (&tml as *const TOKEN_MANDATORY_LABEL).cast(),
            size,
        ) == 0
        {
            return Err(format!("set integrity failed {}", GetLastError()));
        }
        LocalFree(sid);
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = quote_arg(&exe.to_string_lossy());
        for a in args {
            cmd.push(' ');
            cmd.push_str(&quote_arg(a));
        }
        let mut cmdw = wide(&cmd);
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..std::mem::zeroed()
        };
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessAsUserW(
            dup,
            null(),
            cmdw.as_mut_ptr(),
            null(),
            null(),
            1,
            0,
            null(),
            null(),
            &si,
            &mut pi,
        ) == 0
        {
            return Err(format!("CreateProcessAsUser failed {}", GetLastError()));
        }
        CloseHandle(dup);
        WaitForSingleObject(pi.hProcess, INFINITE);
        let mut code = 0u32;
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
        Ok(code)
    }
}

/// Restricts DLL search to system dirs plus `dirs`; cwd and PATH are never searched.
pub fn set_dll_dirs(dirs: &[&Path]) -> Result<(), String> {
    unsafe {
        if SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) == 0 {
            return Err(format!("SetDefaultDllDirectories {}", GetLastError()));
        }
        for d in dirs {
            if AddDllDirectory(wide(d).as_ptr()).is_null() {
                return Err(format!(
                    "AddDllDirectory {} failed {}",
                    d.display(),
                    GetLastError()
                ));
            }
        }
    }
    Ok(())
}

/// A DLL loaded in place. Never unloaded: vendor DLLs keep threads that would crash on unload.
pub struct Dll {
    h: HMODULE,
    name: String,
}

impl Dll {
    pub fn load(path: &Path) -> Result<Self, String> {
        let h = unsafe {
            LoadLibraryExW(
                wide(path).as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if h.is_null() {
            return Err(format!(
                "LoadLibraryEx {} failed {}",
                path.display(),
                unsafe { GetLastError() }
            ));
        }
        Ok(Self {
            h,
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })
    }

    /// Address of export `sym`, as an untyped pointer to transmute into the right fn type.
    pub fn sym(&self, sym: &str) -> Result<*const c_void, String> {
        let c = std::ffi::CString::new(sym).map_err(|e| e.to_string())?;
        match unsafe { GetProcAddress(self.h, c.as_ptr().cast()) } {
            Some(f) => Ok(f as *const c_void),
            None => Err(format!("{} has no export {sym}", self.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_matches_argv_rules() {
        assert_eq!(quote_arg("abc"), "abc");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg(r#"C:\x y\"#), r#""C:\x y\\""#);
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
    }

    #[test]
    fn current_integrity_is_known() {
        assert!(matches!(
            integrity_rid(),
            Some(0x1000 | 0x2000 | 0x3000 | 0x4000)
        ));
    }
}
