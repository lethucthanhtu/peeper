//! Owner: T20a. Vietnamese UI strings.

use std::path::Path;

use eframe::egui;

use camdeck_core::error::Error;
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

/// A short Vietnamese name of an error kind; carries no error details, so no secrets.
pub fn error_kind(e: &Error) -> &'static str {
    match e {
        Error::NotSupported { .. } => "không hỗ trợ",
        Error::Auth { .. } => "xác thực thất bại",
        Error::Offline { .. } => "ngoại tuyến",
        Error::Timeout => "hết thời gian chờ",
        Error::RateLimited { .. } => "bị giới hạn tần suất",
        Error::Vendor { .. } => "lỗi nhà sản xuất",
        Error::Incompatible { .. } => "không tương thích",
        Error::Protocol(_) => "lỗi giao thức",
        Error::SecretStoreUnavailable(_) => "không truy cập được kho mật khẩu",
        Error::Media(_) => "lỗi phương tiện",
        Error::Io(_) => "lỗi đọc ghi",
        Error::Internal(_) => "lỗi nội bộ",
    }
}

/// Banner after a snapshot was saved.
pub fn snapshot_saved(path: &Path) -> String {
    format!("Đã lưu ảnh: {}", path.display())
}

/// Banner after a snapshot failed.
pub fn snapshot_failed(e: &Error) -> String {
    format!("Chụp ảnh thất bại: {}.", error_kind(e))
}

/// Banner when `config.toml` could not be written.
pub fn settings_save_failed() -> &'static str {
    "Không lưu được cài đặt."
}

/// Banner when `layout.toml` could not be written.
pub fn layout_save_failed() -> &'static str {
    "Không lưu được bố cục."
}

/// Banner when an action needs a bridge that is not running.
pub fn bridge_not_running(id: &str) -> String {
    format!("Cầu nối {id} chưa chạy.")
}

/// Banner when an enabled bridge has no installed manifest.
pub fn bridge_not_installed(id: &str) -> String {
    format!("Cầu nối {id} chưa được cài đặt.")
}

/// Banner when a login submit has no pending login.
pub fn login_expired() -> &'static str {
    "Phiên đăng nhập đã hết hạn; hãy bắt đầu lại."
}

/// Banner when the bridge rejected the submitted login fields.
pub fn login_check_fields() -> &'static str {
    "Đăng nhập thất bại; hãy kiểm tra các trường."
}

/// Banner after a bridge login completed.
pub fn login_done(id: &str) -> String {
    format!("Đã đăng nhập {id}.")
}

/// Banner after a bridge login failed.
pub fn login_failed(id: &str, e: &Error) -> String {
    format!("Đăng nhập {id} thất bại: {}.", error_kind(e))
}

/// Banner after a bridge account action failed.
pub fn account_action_failed(e: &Error) -> String {
    format!("Thao tác tài khoản thất bại: {}.", error_kind(e))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_banners_are_vietnamese() {
        let path = Path::new("E:/snaps/cam.jpg");
        assert_eq!(
            snapshot_saved(path),
            format!("Đã lưu ảnh: {}", path.display())
        );
        assert_eq!(
            snapshot_failed(&Error::Timeout),
            "Chụp ảnh thất bại: hết thời gian chờ."
        );
    }

    #[test]
    fn error_kind_hides_details() {
        let e = Error::Vendor {
            code: "1".into(),
            message: "FAKE-PASSWORD".into(),
        };
        assert_eq!(error_kind(&e), "lỗi nhà sản xuất");
        assert!(!snapshot_failed(&e).contains("FAKE-PASSWORD"));
    }

    /// Every banner the wiring shows: Vietnamese only, never an error's details.
    #[test]
    fn wiring_banners_are_vietnamese_and_secret_free() {
        let e = Error::Vendor {
            code: "FAKE-CODE-123".into(),
            message: "SENTINEL-7f3a9c-DO-NOT-LEAK".into(),
        };
        let banners = [
            settings_save_failed().to_owned(),
            layout_save_failed().to_owned(),
            bridge_not_running("fake"),
            bridge_not_installed("fake"),
            login_expired().to_owned(),
            login_check_fields().to_owned(),
            login_done("fake"),
            login_failed("fake", &e),
            account_action_failed(&e),
        ];
        let english = [
            "bridge",
            "not",
            "could",
            "failed",
            "the",
            "sign",
            "account",
            "settings",
            "layout",
            "error",
            "expired",
            "start",
            "again",
            "running",
            "installed",
            "action",
        ];
        for b in &banners {
            let words: Vec<String> = b
                .split(|c: char| !c.is_alphanumeric() && c != '-')
                .map(str::to_lowercase)
                .collect();
            for w in english {
                assert!(!words.iter().any(|x| x == w), "English {w:?} in {b:?}");
            }
            assert!(
                !b.contains("FAKE-CODE-123") && !b.contains("SENTINEL"),
                "{b:?}"
            );
        }
        assert_eq!(
            login_failed("fake", &e),
            "Đăng nhập fake thất bại: lỗi nhà sản xuất."
        );
    }
}
