//! Owner: T16. FFmpeg DLL check at startup.
//!
//! Loads each FFmpeg DLL CamDeck links against from the exe directory by full path. `avformat`
//! only writes recordings (retina does the demux). `avcodec-63` imports `swresample-7`.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

/// The FFmpeg DLLs CamDeck needs next to the exe.
pub const FFMPEG_DLLS: [&str; 5] = [
    "avcodec-63.dll",
    "avformat-63.dll",
    "avutil-61.dll",
    "swscale-10.dll",
    "swresample-7.dll",
];

/// `LOAD_WITH_ALTERED_SEARCH_PATH`: dependencies resolve from the DLL's own directory first.
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

// The `windows` crate feature for LibraryLoader is not enabled in this crate; two kernel32
// imports do not justify a new feature.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

/// `true` when every DLL in [`FFMPEG_DLLS`] exists in `exe_dir` and loads.
pub fn ffmpeg_available(exe_dir: &Path) -> bool {
    FFMPEG_DLLS.iter().all(|name| {
        let path = exe_dir.join(name);
        // A missing file would otherwise be satisfied by a copy already loaded or on PATH.
        if !path.is_file() {
            tracing::warn!(dll = %name, "FFmpeg DLL missing");
            return false;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call; the file
        // handle argument must be null.
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if module.is_null() {
            tracing::warn!(dll = %name, "FFmpeg DLL failed to load");
            return false;
        }
        // SAFETY: `module` came from a successful LoadLibraryExW and is released once.
        unsafe { FreeLibrary(module) };
        true
    })
}
