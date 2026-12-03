//! The product name and icon shown to people. Crates, env vars and stored keys keep the
//! internal `camdeck` name so existing data and saved credentials stay valid.

use eframe::egui;

/// The app name in window titles, toasts, message boxes and the installer.
pub const APP_NAME: &str = "Peeper";

/// File name of the app executable (`[[bin]] name` in Cargo.toml).
pub const EXE_NAME: &str = "peeper.exe";

/// Windows AppUserModelID. The installer stamps it on the Start menu shortcut so toasts carry
/// the Peeper name and icon.
pub const APP_USER_MODEL_ID: &str = "Peeper";

const ICON_PNG: &[u8] = include_bytes!("../../../assets/brand/png/peeper-mark-256.png");

/// The window and taskbar icon, decoded from the embedded PNG. `None` only if the PNG is bad.
pub fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

/// The logo for the About dialog, decoded from the embedded PNG. `None` only if the PNG is bad.
pub fn logo_image() -> Option<egui::ColorImage> {
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        img.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_logo_decodes_to_the_icon_size() {
        let logo = super::logo_image().expect("embedded logo decodes");
        assert_eq!(logo.size, [256, 256]);
    }

    use super::*;

    #[test]
    fn the_window_icon_decodes_to_a_square_rgba_image() {
        let icon = window_icon().expect("embedded icon decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn the_exe_name_matches_the_app_name() {
        assert_eq!(EXE_NAME, format!("{}.exe", APP_NAME.to_lowercase()));
    }
}
