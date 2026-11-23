//! Owner: T20a. Vietnamese UI strings.

use eframe::egui;

use camdeck_media::path::TileView;
use camdeck_media::session::{Hint, StateKind};

/// The text shown over a tile. Empty while the video plays.
pub fn tile_text(view: &TileView) -> &'static str {
    match view.hint {
        Some(Hint::ImageEncryption) => return "Hãy tắt Mã hóa hình ảnh trong ứng dụng EZVIZ",
        Some(Hint::FfmpegMissing) => return "Thiếu FFmpeg",
        Some(Hint::EnterPassword) => return "Nhập lại mật khẩu / mã xác minh",
        Some(Hint::SecretStoreUnavailable) => return "Không truy cập được kho mật khẩu",
        Some(Hint::ProviderUnavailable) => return "Cầu nối không khả dụng",
        None => {}
    }
    match view.state {
        StateKind::Opening => "Đang kết nối",
        StateKind::Live | StateKind::Refreshing => "",
        StateKind::Reconnecting | StateKind::DeviceLost => "Đang kết nối lại",
        StateKind::AuthFailed => "Nhập lại mật khẩu / mã xác minh",
        StateKind::SecretStoreUnavailable => "Không truy cập được kho mật khẩu",
        StateKind::ProviderUnavailable => "Cầu nối không khả dụng",
        StateKind::Paused => "Tạm dừng",
        StateKind::Closed => "Ngoại tuyến",
    }
}

/// Uses Segoe UI from `%WINDIR%\Fonts` so Vietnamese diacritics render. If it cannot be
/// read, logs one warning and keeps egui's default fonts.
pub fn install_fonts(ctx: &egui::Context) {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    let path = std::path::Path::new(&windir)
        .join("Fonts")
        .join("segoeui.ttf");
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "Segoe UI not found; using default fonts");
            return;
        }
    };
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(
        "segoeui".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    defs.families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "segoeui".to_owned());
    // Monospace keeps its own font first and falls back to Segoe UI for diacritics.
    defs.families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push("segoeui".to_owned());
    ctx.set_fonts(defs);
}
