//! FFmpeg n9.0.2 DLLs are delay-loaded so the app can start and show "Thiếu FFmpeg"
//! when they are missing. avformat-63.dll is linked for local recording (MP4 remux only;
//! retina still demuxes); swresample-7.dll is loaded by avcodec-63.dll, so packaging ships
//! all five next to camdeck.exe
//! (T16 ffmpeg_check).
//!
//! The flags apply to bins only, not test binaries, because test runs have FFmpeg on PATH.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows && msvc {
        for dll in [
            "avcodec-63.dll",
            "avformat-63.dll",
            "avutil-61.dll",
            "swscale-10.dll",
        ] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        // LNK4199 "no imports found" until the bin calls into FFmpeg (T16).
        println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    }
}
