//! Start Peeper when the user signs in to Windows.
//!
//! The setting is the value `Peeper` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
//! holding the quoted path of the running `peeper.exe`. It needs no administrator rights. The
//! value is not copied into `config.toml`: the registry is the one source of truth, so the
//! Settings dialog always shows what Windows will really do. The registry sits behind
//! [`RunKey`] so the logic here is tested with [`MemoryRunKey`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use camdeck_core::sync::lock;

/// The per-user Run key, relative to `HKEY_CURRENT_USER`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Peeper owns under [`RUN_KEY`]. The MSI removes it on uninstall.
pub const VALUE_NAME: &str = "Peeper";
/// Command-line flag appended when "Start minimised to tray" is enabled.
pub const MINIMIZED_ARG: &str = "--minimized";

/// A failed registry call. The text carries no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunKeyError(pub String);

impl fmt::Display for RunKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunKeyError {}

/// The values of a Run key.
pub trait RunKey: Send + Sync {
    /// The string value `name`, or `None` when it does not exist.
    fn get(&self, name: &str) -> Result<Option<String>, RunKeyError>;
    /// Creates or replaces the string value `name`.
    fn set(&self, name: &str, command: &str) -> Result<(), RunKeyError>;
    /// Deletes the value `name`. A value that is already gone is not an error.
    fn remove(&self, name: &str) -> Result<(), RunKeyError>;
}

/// The command line Windows runs at sign-in: the quoted exe path, no arguments.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// The command line Windows runs at sign-in, optionally starting minimised to the tray.
pub fn command_for_options(exe: &Path, minimized: bool) -> String {
    if minimized {
        format!("\"{}\" {MINIMIZED_ARG}", exe.display())
    } else {
        command_for(exe)
    }
}

/// Whether Peeper starts at sign-in. A registry error counts as "no".
pub fn is_enabled(key: &dyn RunKey) -> bool {
    matches!(key.get(VALUE_NAME), Ok(Some(_)))
}

/// Turns start-at-sign-in on (pointing at `exe`) or off.
pub fn set_enabled(key: &dyn RunKey, exe: &Path, on: bool) -> Result<(), RunKeyError> {
    set_enabled_with_options(key, exe, on, false)
}

/// Turns start-at-sign-in on (pointing at `exe`, optionally with `--minimized`) or off.
pub fn set_enabled_with_options(
    key: &dyn RunKey,
    exe: &Path,
    on: bool,
    minimized: bool,
) -> Result<(), RunKeyError> {
    if on {
        key.set(VALUE_NAME, &command_for_options(exe, minimized))
    } else {
        key.remove(VALUE_NAME)
    }
}

/// What [`repair`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair {
    /// Start-at-sign-in is off; nothing to fix.
    NotEnabled,
    /// The value already points at this exe.
    Current,
    /// The exe moved (for example a reinstall in another folder); the value was rewritten.
    Fixed,
    /// The value is stale and could not be rewritten.
    Failed,
}

/// When start-at-sign-in is on but points somewhere else than `exe`, rewrites it. Never turns
/// the setting on by itself.
pub fn repair(key: &dyn RunKey, exe: &Path) -> Repair {
    repair_with_options(key, exe, false)
}

/// Like [`repair`], also keeping the `--minimized` argument in sync with `minimized`.
pub fn repair_with_options(key: &dyn RunKey, exe: &Path, minimized: bool) -> Repair {
    let want = command_for_options(exe, minimized);
    match key.get(VALUE_NAME) {
        Ok(None) | Err(_) => Repair::NotEnabled,
        Ok(Some(have)) if have.trim().eq_ignore_ascii_case(&want) => Repair::Current,
        Ok(Some(_)) => match key.set(VALUE_NAME, &want) {
            Ok(()) => Repair::Fixed,
            Err(_) => Repair::Failed,
        },
    }
}

/// A Run key held in memory: the default until `main` installs the registry, and the fake in
/// tests.
#[derive(Default)]
pub struct MemoryRunKey {
    values: Mutex<BTreeMap<String, String>>,
    fail: AtomicBool,
}

impl MemoryRunKey {
    /// Makes every later call fail, as a locked-down registry would.
    pub fn set_failing(&self, fail: bool) {
        self.fail.store(fail, Ordering::Relaxed);
    }

    fn check(&self) -> Result<(), RunKeyError> {
        if self.fail.load(Ordering::Relaxed) {
            Err(RunKeyError("registry access denied".into()))
        } else {
            Ok(())
        }
    }
}

impl RunKey for MemoryRunKey {
    fn get(&self, name: &str) -> Result<Option<String>, RunKeyError> {
        self.check()?;
        Ok(lock(&self.values).get(name).cloned())
    }

    fn set(&self, name: &str, command: &str) -> Result<(), RunKeyError> {
        self.check()?;
        lock(&self.values).insert(name.to_owned(), command.to_owned());
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), RunKeyError> {
        self.check()?;
        lock(&self.values).remove(name);
        Ok(())
    }
}

pub use registry::RegistryRunKey;

/// The Windows registry behind [`RunKey`].
#[allow(unsafe_code)]
mod registry {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    use super::{RUN_KEY, RunKey, RunKeyError};

    /// A key under `HKEY_CURRENT_USER`; [`RegistryRunKey::run`] is the real Run key.
    pub struct RegistryRunKey {
        subkey: Vec<u16>,
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn err(what: &str, code: u32) -> RunKeyError {
        RunKeyError(format!("{what} failed (Windows error {code})"))
    }

    /// Closes the key when dropped.
    struct OpenKey(HKEY);

    impl Drop for OpenKey {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful `RegOpenKeyExW` or `RegCreateKeyExW`
            // and is closed exactly once, here.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    impl RegistryRunKey {
        /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
        pub fn run() -> RegistryRunKey {
            RegistryRunKey::under(RUN_KEY)
        }

        /// Any key under `HKEY_CURRENT_USER`; the tests use a throwaway one.
        pub fn under(subkey: &str) -> RegistryRunKey {
            RegistryRunKey {
                subkey: wide_null(subkey),
            }
        }
    }

    impl RunKey for RegistryRunKey {
        fn get(&self, name: &str) -> Result<Option<String>, RunKeyError> {
            let name = wide_null(name);
            let mut size: u32 = 0;
            // SAFETY: `subkey` and `name` are NUL-terminated UTF-16 that outlive the call; no
            // data buffer is passed, so Windows only reports the byte size in `size`.
            let probe = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(self.subkey.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    None,
                    Some(&mut size),
                )
            };
            if probe == ERROR_FILE_NOT_FOUND || probe == ERROR_PATH_NOT_FOUND {
                return Ok(None);
            }
            if probe != ERROR_SUCCESS {
                return Err(err("reading the Run value", probe.0));
            }
            // `size` counts bytes including the terminating NUL; round up to whole u16s.
            let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut cap = (buf.len() * 2) as u32;
            // SAFETY: as above; `buf` is writable for `cap` bytes and `cap` is passed in.
            let read = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(self.subkey.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut cap),
                )
            };
            if read == ERROR_FILE_NOT_FOUND || read == ERROR_PATH_NOT_FOUND {
                return Ok(None);
            }
            if read != ERROR_SUCCESS {
                return Err(err("reading the Run value", read.0));
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Ok(Some(String::from_utf16_lossy(&buf[..len])))
        }

        fn set(&self, name: &str, command: &str) -> Result<(), RunKeyError> {
            let name = wide_null(name);
            let data: Vec<u8> = wide_null(command)
                .iter()
                .flat_map(|c| c.to_le_bytes())
                .collect();
            let mut hkey = HKEY::default();
            // SAFETY: `subkey` is NUL-terminated UTF-16; `hkey` is a writable out-parameter.
            let created = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(self.subkey.as_ptr()),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                )
            };
            if created != ERROR_SUCCESS {
                return Err(err("opening the Run key", created.0));
            }
            let key = OpenKey(hkey);
            // SAFETY: `key.0` is an open key with KEY_SET_VALUE; `name` is NUL-terminated and
            // `data` holds the UTF-16 string with its NUL, as REG_SZ requires.
            let set =
                unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) };
            if set != ERROR_SUCCESS {
                return Err(err("writing the Run value", set.0));
            }
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<(), RunKeyError> {
            let name = wide_null(name);
            let mut hkey = HKEY::default();
            // SAFETY: `subkey` is NUL-terminated UTF-16; `hkey` is a writable out-parameter.
            let opened = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(self.subkey.as_ptr()),
                    None,
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            };
            if opened == ERROR_FILE_NOT_FOUND || opened == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            if opened != ERROR_SUCCESS {
                return Err(err("opening the Run key", opened.0));
            }
            let key = OpenKey(hkey);
            // SAFETY: `key.0` is an open key with KEY_SET_VALUE; `name` is NUL-terminated.
            let deleted = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
            if deleted == ERROR_FILE_NOT_FOUND || deleted == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(err("deleting the Run value", deleted.0))
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use windows::Win32::System::Registry::RegDeleteKeyW;

        use super::*;

        /// A throwaway key under HKCU, removed when dropped.
        struct Scratch {
            path: String,
            key: RegistryRunKey,
        }

        impl Scratch {
            fn new() -> Scratch {
                let path = format!(r"Software\PeeperUnitTest-{}", uuid::Uuid::new_v4().simple());
                let key = RegistryRunKey::under(&path);
                Scratch { path, key }
            }
        }

        impl Drop for Scratch {
            fn drop(&mut self) {
                let path = wide_null(&self.path);
                // SAFETY: `path` is NUL-terminated UTF-16 that outlives the call.
                unsafe {
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()));
                }
            }
        }

        #[test]
        fn a_missing_key_and_a_missing_value_read_as_none() {
            let s = Scratch::new();
            assert_eq!(s.key.get("Peeper"), Ok(None));
            s.key.set("Other", "x").unwrap();
            assert_eq!(s.key.get("Peeper"), Ok(None));
        }

        #[test]
        fn set_get_and_remove_round_trip_through_the_registry() {
            let s = Scratch::new();
            let cmd = r#""E:\Apps\Peeper é\peeper.exe""#;
            s.key.set("Peeper", cmd).unwrap();
            assert_eq!(s.key.get("Peeper"), Ok(Some(cmd.to_owned())));
            s.key.set("Peeper", r#""E:\New\peeper.exe""#).unwrap();
            assert_eq!(
                s.key.get("Peeper"),
                Ok(Some(r#""E:\New\peeper.exe""#.to_owned()))
            );
            s.key.remove("Peeper").unwrap();
            assert_eq!(s.key.get("Peeper"), Ok(None));
            // Removing what is gone, and from a key that does not exist, is fine.
            s.key.remove("Peeper").unwrap();
            RegistryRunKey::under(r"Software\PeeperUnitTest-never-created")
                .remove("Peeper")
                .unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn exe() -> PathBuf {
        PathBuf::from(r"E:\Apps\Peeper Cam\peeper.exe")
    }

    #[test]
    fn the_command_quotes_the_exe_path() {
        assert_eq!(command_for(&exe()), r#""E:\Apps\Peeper Cam\peeper.exe""#);
    }

    #[test]
    fn enabling_writes_the_value_and_disabling_removes_it() {
        let key = MemoryRunKey::default();
        assert!(!is_enabled(&key));
        set_enabled(&key, &exe(), true).unwrap();
        assert!(is_enabled(&key));
        assert_eq!(
            key.get(VALUE_NAME).unwrap().as_deref(),
            Some(command_for(&exe()).as_str())
        );
        set_enabled(&key, &exe(), false).unwrap();
        assert!(!is_enabled(&key));
        // Disabling twice is fine.
        set_enabled(&key, &exe(), false).unwrap();
    }

    #[test]
    fn a_failing_registry_reads_as_off_and_reports_the_write_error() {
        let key = MemoryRunKey::default();
        set_enabled(&key, &exe(), true).unwrap();
        key.set_failing(true);
        assert!(!is_enabled(&key));
        assert!(set_enabled(&key, &exe(), true).is_err());
        assert!(set_enabled(&key, &exe(), false).is_err());
    }

    #[test]
    fn repair_leaves_a_disabled_setting_alone() {
        let key = MemoryRunKey::default();
        assert_eq!(repair(&key, &exe()), Repair::NotEnabled);
        assert!(!is_enabled(&key));
    }

    #[test]
    fn repair_keeps_a_current_value_even_when_the_case_differs() {
        let key = MemoryRunKey::default();
        key.set(VALUE_NAME, &command_for(&exe()).to_uppercase())
            .unwrap();
        assert_eq!(repair(&key, &exe()), Repair::Current);
        assert_eq!(
            key.get(VALUE_NAME).unwrap().unwrap(),
            command_for(&exe()).to_uppercase()
        );
    }

    #[test]
    fn repair_rewrites_a_value_that_points_at_an_old_path() {
        let key = MemoryRunKey::default();
        key.set(VALUE_NAME, r#""E:\Old\peeper.exe""#).unwrap();
        assert_eq!(repair(&key, &exe()), Repair::Fixed);
        assert_eq!(key.get(VALUE_NAME).unwrap().unwrap(), command_for(&exe()));
    }

    #[test]
    fn minimized_option_appends_flag_and_repair_keeps_it_in_sync() {
        assert_eq!(
            command_for_options(&exe(), false),
            r#""E:\Apps\Peeper Cam\peeper.exe""#
        );
        assert_eq!(
            command_for_options(&exe(), true),
            r#""E:\Apps\Peeper Cam\peeper.exe" --minimized"#
        );

        let key = MemoryRunKey::default();
        set_enabled_with_options(&key, &exe(), true, true).unwrap();
        assert_eq!(
            key.get(VALUE_NAME).unwrap().as_deref(),
            Some(r#""E:\Apps\Peeper Cam\peeper.exe" --minimized"#)
        );
        assert_eq!(repair_with_options(&key, &exe(), true), Repair::Current);
        assert_eq!(repair_with_options(&key, &exe(), false), Repair::Fixed);
        assert_eq!(
            key.get(VALUE_NAME).unwrap().as_deref(),
            Some(r#""E:\Apps\Peeper Cam\peeper.exe""#)
        );
    }
}
