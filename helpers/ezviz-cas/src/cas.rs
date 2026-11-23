//! libCASClient loaded in place from `<studio>\hplugin\netstream`. Only the calls whose ABI is
//! verified live are bound here; struct-carrying calls live in [`crate::casabi`].
//!
//! Never bound, by policy: `PtzCtrl`, `PtzPresetCtrl`, `FormatDisk`, `DevUpgrade`,
//! `DevDefence`, `DisplayCtrl` and every other call that moves a camera or changes a device.

use std::ffi::{CStr, c_char, c_int};
use std::path::{Path, PathBuf};

use crate::win::{Dll, set_dll_dirs};

pub const DEFAULT_STUDIO: &str = r"E:\Applications\Ezviz Studio";

/// Exports that must never be resolved. [`Cas::sym`] refuses them.
pub const FORBIDDEN: &[&str] = &[
    "PtzCtrl",
    "PtzPresetCtrl",
    "FormatDisk",
    "DevUpgrade",
    "DevDefence",
    "DisplayCtrl",
    "SetDevConfig",
    "DeleteRecord",
    "QueryGlintLight",
];

pub fn is_forbidden(sym: &str) -> bool {
    let base = sym.trim_start_matches('_').trim_start_matches("CASClient_");
    let base = base.split('@').next().unwrap_or(base);
    FORBIDDEN.iter().any(|f| {
        base.eq_ignore_ascii_case(f)
            || base
                .to_ascii_lowercase()
                .starts_with(&f.to_ascii_lowercase())
    })
}

pub struct Paths {
    pub studio: PathBuf,
    pub netstream: PathBuf,
}

impl Paths {
    pub fn new(studio: &Path) -> Self {
        Self {
            studio: studio.to_owned(),
            netstream: studio.join("hplugin").join("netstream"),
        }
    }
}

pub struct Cas {
    dll: Dll,
}

type InitFn = unsafe extern "C" fn() -> c_int;
type VersionFn = unsafe extern "system" fn() -> *const c_char;
type LogPrintFn = unsafe extern "system" fn(c_int, c_int);
type LastErrFn = unsafe extern "system" fn() -> c_int;

impl Cas {
    /// Sets the DLL search path (netstream, then Studio root for curl/OpenSSL) and loads
    /// libCASClient from the netstream folder so its copies of hpr/hlog get pinned first.
    pub fn load(p: &Paths) -> Result<Self, String> {
        set_dll_dirs(&[&p.netstream, &p.studio])?;
        Ok(Self {
            dll: Dll::load(&p.netstream.join("libCASClient.dll"))?,
        })
    }

    pub fn sym(&self, name: &str) -> Result<*const std::ffi::c_void, String> {
        if is_forbidden(name) {
            return Err(format!("{name} is forbidden by policy"));
        }
        self.dll.sym(name)
    }

    pub fn version(&self) -> Result<String, String> {
        let f: VersionFn = unsafe { std::mem::transmute(self.sym("_CASClient_GetVersion@0")?) };
        let p = unsafe { f() };
        if p.is_null() {
            return Err("null version".into());
        }
        Ok(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }

    /// `printf` logging from inside the DLL: off by default because it may print tokens.
    pub fn set_log_print(&self, on: bool) -> Result<(), String> {
        let f: LogPrintFn = unsafe { std::mem::transmute(self.sym("CASClient_setLogPrint")?) };
        unsafe { f(on as c_int, 0) };
        Ok(())
    }

    pub fn init(&self) -> Result<c_int, String> {
        let f: InitFn = unsafe { std::mem::transmute(self.sym("CASClient_InitLib")?) };
        Ok(unsafe { f() })
    }

    pub fn fini(&self) -> Result<c_int, String> {
        let f: InitFn = unsafe { std::mem::transmute(self.sym("CASClient_FiniLib")?) };
        Ok(unsafe { f() })
    }

    pub fn last_error(&self) -> Result<c_int, String> {
        let f: LastErrFn = unsafe { std::mem::transmute(self.sym("CASClient_GetLastError")?) };
        Ok(unsafe { f() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_symbols_are_refused_in_every_spelling() {
        for s in [
            "CASClient_PtzCtrl",
            "_CASClient_PtzCtrl@384",
            "CASClient_PtzPresetCtrl",
            "CASClient_FormatDisk",
            "ptzctrl",
        ] {
            assert!(is_forbidden(s), "{s}");
        }
        for s in [
            "CASClient_InitLib",
            "CASClient_InviteRealStreamStart",
            "CASClient_PlaybackSeek",
            "_CASClient_GetVersion@0",
        ] {
            assert!(!is_forbidden(s), "{s}");
        }
    }
}
