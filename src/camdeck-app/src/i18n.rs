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
        Some(Hint::LiveNotSupported) => {
            return "Chưa hỗ trợ xem video từ xa (đang phát triển) — PTZ vẫn dùng được";
        }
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

/// Presence of a cloud device in the bridges dialog.
pub fn cloud_online(online: bool) -> &'static str {
    if online {
        "Trực tuyến"
    } else {
        "Ngoại tuyến"
    }
}

/// The cloud device can pan and tilt.
pub fn cloud_has_ptz() -> &'static str {
    "Có PTZ"
}

/// Button that puts a cloud device on the grid.
pub fn cloud_add() -> &'static str {
    "Thêm vào lưới"
}

/// A cloud device that already has a tile.
pub fn cloud_in_grid() -> &'static str {
    "Đã có trên lưới"
}

/// A cloud device that is the same camera as the LAN camera `lan_name`.
pub fn cloud_matches_lan(lan_name: &str) -> String {
    format!("Trùng camera LAN «{lan_name}»: dùng video LAN, PTZ qua đám mây khi cần")
}

/// Tile hint while a LAN camera's PTZ goes through the EZVIZ cloud.
pub fn ptz_via_cloud() -> &'static str {
    "PTZ qua đám mây EZVIZ"
}

// V2 UI: tile cards, toolbar, sidebar, empty states, PTZ.

/// What a tile card says to do next, under its title.
pub fn image_encryption_detail() -> &'static str {
    "Sau đó bấm Thử lại."
}

pub fn auth_failed_detail() -> &'static str {
    "Mật khẩu hoặc mã xác minh không đúng. Sửa trong Cài đặt camera rồi thử lại."
}

pub fn secret_store_detail() -> &'static str {
    "Nhập mật khẩu để xem trong phiên này; mật khẩu không được lưu."
}

pub fn provider_detail() -> &'static str {
    "Kiểm tra tài khoản và cầu nối, rồi thử lại."
}

pub fn live_not_supported_detail() -> &'static str {
    "Thêm camera qua mạng LAN để xem video."
}

pub fn ffmpeg_missing_detail() -> &'static str {
    "Cài lại CamDeck để khôi phục FFmpeg."
}

pub fn offline_detail() -> &'static str {
    "Camera không phản hồi. Kiểm tra nguồn và mạng."
}

pub fn waiting_for_picture() -> &'static str {
    "Đang chờ hình…"
}

pub fn open_bridges() -> &'static str {
    "Mở Cầu nối"
}

pub fn add_lan_camera() -> &'static str {
    "Thêm camera LAN"
}

pub fn assign_camera() -> &'static str {
    "Gán camera"
}

pub fn add_camera() -> &'static str {
    "Thêm camera"
}

pub fn import_cameras() -> &'static str {
    "Nhập từ tệp"
}

pub fn accounts_and_bridges() -> &'static str {
    "Tài khoản & cầu nối"
}

pub fn settings() -> &'static str {
    "Cài đặt"
}

pub fn snapshot() -> &'static str {
    "Chụp ảnh"
}

pub fn snapshot_needs_live() -> &'static str {
    "Chỉ chụp được khi đang xem trực tiếp"
}

pub fn page_of(page: usize, pages: usize) -> String {
    format!("Trang {page}/{pages}")
}

pub fn not_in_grid() -> &'static str {
    "Chưa có trong lưới"
}

pub fn snapshot_select_tile() -> &'static str {
    "Chụp ảnh (chọn một ô đang phát trước)"
}

pub fn record_soon() -> &'static str {
    "Ghi hình (sắp có)"
}

pub fn playback_soon() -> &'static str {
    "Xem lại (sắp có)"
}

pub fn toggle_sidebar() -> &'static str {
    "Ẩn/hiện danh sách camera"
}

pub fn grid_layout(cells: u8) -> String {
    format!("Bố cục {cells} ô")
}

pub fn prev_page() -> &'static str {
    "Trang trước"
}

pub fn next_page() -> &'static str {
    "Trang sau"
}

pub fn fullscreen() -> &'static str {
    "Toàn màn hình (nhấp đúp)"
}

pub fn exit_fullscreen() -> &'static str {
    "Thoát toàn màn hình (Esc)"
}

pub fn cameras() -> &'static str {
    "Camera"
}

pub fn dismiss() -> &'static str {
    "Đóng"
}

pub fn empty_title() -> &'static str {
    "Chưa có camera nào"
}

pub fn empty_detail() -> &'static str {
    "Thêm camera trong mạng LAN, nhập từ tệp, hoặc đăng nhập tài khoản EZVIZ để thấy camera đám mây."
}

pub fn sign_in_ezviz() -> &'static str {
    "Đăng nhập EZVIZ"
}

pub fn ptz_zoom_in() -> &'static str {
    "Phóng to (+)"
}

pub fn ptz_zoom_out() -> &'static str {
    "Thu nhỏ (−)"
}

pub fn ptz_pad() -> &'static str {
    "Xoay camera: giữ để di chuyển, hoặc dùng phím mũi tên"
}

pub fn ptz_speed(label: &str) -> String {
    format!("Tốc độ PTZ: {label} (bấm để đổi)")
}

pub fn ptz_preset() -> &'static str {
    "Vị trí đặt sẵn"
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

    #[test]
    fn cloud_labels_are_vietnamese() {
        assert_eq!(cloud_online(true), "Trực tuyến");
        assert_eq!(cloud_online(false), "Ngoại tuyến");
        assert_eq!(cloud_has_ptz(), "Có PTZ");
        assert_eq!(cloud_add(), "Thêm vào lưới");
        assert_eq!(cloud_in_grid(), "Đã có trên lưới");
        assert_eq!(
            cloud_matches_lan("Sân sau"),
            "Trùng camera LAN «Sân sau»: dùng video LAN, PTZ qua đám mây khi cần"
        );
        assert_eq!(ptz_via_cloud(), "PTZ qua đám mây EZVIZ");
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
