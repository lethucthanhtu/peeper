//! [`MsiApi`] over the Windows Installer API (`msi.dll`).

use std::path::{Path, PathBuf};

use windows::Win32::System::ApplicationInstallationAndServicing::{
    INSTALLPROPERTY_INSTALLLOCATION, MSIDBOPEN_READONLY, MSIHANDLE, MsiCloseHandle,
    MsiDatabaseOpenViewW, MsiEnumRelatedProductsW, MsiGetProductInfoW, MsiOpenDatabaseW,
    MsiRecordGetStringW, MsiViewExecute, MsiViewFetch,
};
use windows::core::{HSTRING, PWSTR};

use super::install::{MsiApi, MsiIdentity, UPGRADE_CODE};

const ERROR_SUCCESS: u32 = 0;
const ERROR_MORE_DATA: u32 = 234;

/// Reads MSI files and the products Windows Installer knows about. Read-only.
pub struct WinMsi;

/// Closes an MSI handle when dropped.
struct Handle(MSIHANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if self.0.0 != 0 {
            // SAFETY: the handle came from an Msi* call and is closed exactly once.
            unsafe {
                let _ = MsiCloseHandle(self.0);
            }
        }
    }
}

/// Reads a string through the two-call pattern of the Msi API: ask for the size, then fill.
fn read_string(mut call: impl FnMut(Option<PWSTR>, *mut u32) -> u32) -> Result<String, u32> {
    let mut len: u32 = 0;
    let mut empty = [0u16; 1];
    let r = call(Some(PWSTR(empty.as_mut_ptr())), &mut len);
    if r == ERROR_SUCCESS {
        return Ok(String::new());
    }
    if r != ERROR_MORE_DATA {
        return Err(r);
    }
    let mut buf = vec![0u16; len as usize + 1];
    let mut cap = len + 1;
    let r = call(Some(PWSTR(buf.as_mut_ptr())), &mut cap);
    if r != ERROR_SUCCESS {
        return Err(r);
    }
    buf.truncate(cap as usize);
    Ok(String::from_utf16_lossy(&buf))
}

fn property(db: &Handle, name: &str) -> Result<String, String> {
    let query = HSTRING::from(format!(
        "SELECT `Value` FROM `Property` WHERE `Property` = '{name}'"
    ));
    let mut view = Handle(MSIHANDLE(0));
    // SAFETY: valid database handle, NUL-terminated query, out pointer to a live handle.
    let r = unsafe { MsiDatabaseOpenViewW(db.0, &query, &mut view.0) };
    if r != ERROR_SUCCESS {
        return Err(format!("open view: {r}"));
    }
    // SAFETY: the view was just opened; no parameter record.
    let r = unsafe { MsiViewExecute(view.0, MSIHANDLE(0)) };
    if r != ERROR_SUCCESS {
        return Err(format!("execute view: {r}"));
    }
    let mut record = Handle(MSIHANDLE(0));
    // SAFETY: executed view, out pointer to a live handle.
    let r = unsafe { MsiViewFetch(view.0, &mut record.0) };
    if r != ERROR_SUCCESS {
        return Err(format!("no {name} property"));
    }
    read_string(|buf, len| {
        // SAFETY: `buf` holds at least `*len` + 1 UTF-16 units, as the Msi API requires.
        unsafe { MsiRecordGetStringW(record.0, 1, buf, Some(len)) }
    })
    .map_err(|r| format!("read {name}: {r}"))
}

impl MsiApi for WinMsi {
    fn identity(&self, msi: &Path) -> Result<MsiIdentity, String> {
        let path = HSTRING::from(msi.as_os_str());
        let mut db = Handle(MSIHANDLE(0));
        // SAFETY: NUL-terminated path, read-only open, out pointer to a live handle.
        let r = unsafe { MsiOpenDatabaseW(&path, MSIDBOPEN_READONLY, &mut db.0) };
        if r != ERROR_SUCCESS {
            return Err(format!("open package: {r}"));
        }
        Ok(MsiIdentity {
            upgrade_code: property(&db, "UpgradeCode")?,
            product_name: property(&db, "ProductName")?,
        })
    }

    fn registered_folder(&self) -> Option<PathBuf> {
        let code = HSTRING::from(format!("{{{UPGRADE_CODE}}}"));
        let mut product = [0u16; 39];
        // SAFETY: NUL-terminated UpgradeCode; the buffer holds a GUID string (38 + NUL).
        let r = unsafe { MsiEnumRelatedProductsW(&code, None, 0, PWSTR(product.as_mut_ptr())) };
        if r != ERROR_SUCCESS {
            return None;
        }
        let product = HSTRING::from_wide(&product[..38]);
        let folder = read_string(|buf, len| {
            // SAFETY: `buf` holds at least `*len` + 1 UTF-16 units.
            unsafe { MsiGetProductInfoW(&product, INSTALLPROPERTY_INSTALLLOCATION, buf, Some(len)) }
        })
        .ok()?;
        (!folder.is_empty()).then(|| PathBuf::from(folder))
    }
}
