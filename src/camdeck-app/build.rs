//! FFmpeg n9.0.2 DLLs are delay-loaded so the app can start and show "Thiếu FFmpeg"
//! when they are missing. avformat-63.dll is linked for local recording (MP4 remux only;
//! retina still demuxes); swresample-7.dll is loaded by avcodec-63.dll, so packaging ships
//! all five next to peeper.exe (see `ffmpeg_check`).
//!
//! The flags apply to bins only, not test binaries, because test runs have FFmpeg on PATH.
//!
//! It also embeds the Peeper icon and version info into peeper.exe, so Explorer, the taskbar
//! and the installer show the app icon and "Peeper" in file properties.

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
        // LNK4199 "no imports found" for DLLs the bin does not call into directly.
        println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
        embed_icon_and_version();
    }
}

/// Writes a .rc file with the icon and VERSIONINFO into OUT_DIR and links it into the bins.
fn embed_icon_and_version() {
    let manifest_dir = std::path::PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let icon = manifest_dir.join("../../assets/brand/peeper.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = env("CARGO_PKG_VERSION");
    let numeric = |key: &str| env(key).parse::<u16>().unwrap_or(0);
    let (major, minor, patch) = (
        numeric("CARGO_PKG_VERSION_MAJOR"),
        numeric("CARGO_PKG_VERSION_MINOR"),
        numeric("CARGO_PKG_VERSION_PATCH"),
    );
    let icon_path = icon.display().to_string().replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{icon_path}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Peeper"
      VALUE "FileDescription", "Peeper camera viewer"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "peeper"
      VALUE "OriginalFilename", "peeper.exe"
      VALUE "ProductName", "Peeper"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = std::path::PathBuf::from(env("OUT_DIR")).join("peeper.rc");
    if let Err(e) = std::fs::write(&out, rc) {
        panic!("cannot write {}: {e}", out.display());
    }
    if let Err(e) = embed_resource::compile(&out, embed_resource::NONE).manifest_optional() {
        panic!("cannot compile {}: {e}", out.display());
    }
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}
