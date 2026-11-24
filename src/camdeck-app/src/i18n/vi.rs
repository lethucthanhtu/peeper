//! Vietnamese UI string table.

use super::Key;

pub fn lookup(key: Key) -> &'static str {
    match key {
        // Tile status & hints
        Key::TileHintEncryptionKey => "Sai hoặc thiếu mã xác minh camera",
        Key::TileHintImageEncryption => {
            "Video bị mã hóa — cần mã xác minh hoặc kiểm tra cài đặt RTSP"
        }
        Key::TileHintFfmpegMissing => "Thiếu FFmpeg",
        Key::TileHintEnterPassword => "Nhập lại mật khẩu / mã xác minh",
        Key::TileHintSecretStoreUnavailable => "Không truy cập được kho mật khẩu",
        Key::TileHintProviderUnavailable => "Cầu nối không khả dụng",
        Key::TileHintLiveNotSupported => "Cầu nối này không hỗ trợ xem video trực tiếp",
        Key::TileStateOpening => "Đang kết nối",
        Key::TileStateReconnecting => "Đang kết nối lại",
        Key::TileStatePaused => "Tạm dừng",
        Key::TileStateClosed => "Ngoại tuyến",
        Key::ImageEncryptionDetail => {
            "Kiểm tra mã xác minh camera hoặc cài đặt Mã hóa hình ảnh cho RTSP LAN rồi thử lại."
        }
        Key::EncryptionKeyDetail => {
            "Camera đang bật Mã hóa hình ảnh. Nhập mã xác minh in trên nhãn camera để giải mã."
        }
        Key::AuthFailedDetail => "Mật khẩu hoặc mã xác minh không đúng. Sửa rồi thử lại.",
        Key::SecretStoreDetail => "Nhập mật khẩu cho phiên này; mật khẩu không được lưu.",
        Key::ProviderDetail => "Kiểm tra tài khoản và cầu nối rồi thử lại.",
        Key::LiveNotSupportedDetail => {
            "Cầu nối này không cấp luồng trực tiếp. Nếu cùng mạng nội bộ, hãy thêm qua LAN."
        }
        Key::FfmpegMissingDetail => "Cài lại CamDeck để khôi phục FFmpeg.",
        Key::OfflineDetail => "Camera không phản hồi. Kiểm tra nguồn và mạng.",
        Key::WaitingForPicture => "Đang chờ hình…",
        Key::EnterVerificationCode => "Nhập mã xác minh",
        Key::OpenBridges => "Mở Cầu nối",
        Key::AddLanCamera => "Thêm camera LAN",
        Key::AssignCamera => "Gán camera",
        Key::NotInGrid => "Chưa có trong lưới",
        Key::TilePasswordHint => "Mật khẩu cho phiên này",
        Key::TileSubmit => "Xác nhận",
        Key::PtzProbeFailed => "Không dò được PTZ",
        Key::PtzViaCloud => "PTZ qua đám mây EZVIZ",

        // Error kinds
        Key::ErrNotSupported => "không hỗ trợ",
        Key::ErrAuth => "xác thực thất bại",
        Key::ErrOffline => "ngoại tuyến",
        Key::ErrTimeout => "hết thời gian chờ",
        Key::ErrRateLimited => "bị giới hạn tần suất",
        Key::ErrVendor => "lỗi nhà sản xuất",
        Key::ErrIncompatible => "không tương thích",
        Key::ErrProtocol => "lỗi giao thức",
        Key::ErrSecretStoreUnavailable => "không truy cập được kho mật khẩu",
        Key::ErrMedia => "lỗi phương tiện",
        Key::ErrIo => "lỗi đọc ghi",
        Key::ErrInternal => "lỗi nội bộ",

        // Banners & toasts
        Key::SnapshotSaved => "Đã lưu ảnh: {path}",
        Key::SnapshotFailed => "Chụp ảnh thất bại: {error}.",
        Key::RecordingSaved => "Đã lưu video: {path}",
        Key::RecordingDiskFull => {
            "Ghi hình đã dừng: ổ đĩa đầy. Giải phóng dung lượng hoặc đổi thư mục ghi hình."
        }
        Key::RecordingIoFailed => {
            "Ghi hình thất bại: lỗi đọc ghi. Kiểm tra thư mục ghi hình trong Cài đặt."
        }
        Key::SettingsSaveFailed => "Không lưu được cài đặt.",
        Key::LayoutSaveFailed => "Không lưu được bố cục.",
        Key::BridgeNotRunning => "Cầu nối {id} chưa chạy.",
        Key::BridgeNotInstalled => "Cầu nối {id} chưa được cài đặt.",
        Key::LoginExpired => "Phiên đăng nhập đã hết hạn. Hãy bắt đầu lại.",
        Key::LoginCheckFields => "Đăng nhập thất bại. Kiểm tra các trường rồi thử lại.",
        Key::LoginDone => "Đã đăng nhập {id}.",
        Key::LoginFailed => "Đăng nhập {id} thất bại: {error}.",
        Key::LoginRetry => "Chưa gửi được đăng nhập {id}: {error}. Bấm Gửi để thử lại.",
        Key::AccountActionFailed => "Thao tác tài khoản thất bại: {error}.",
        Key::VerifyCodeSaved => "Đã lưu mã xác minh; đang kết nối lại.",
        Key::VerifyCodeEphemeral => {
            "Đã dùng mã xác minh cho phiên này (không truy cập được kho mật khẩu)."
        }
        Key::PlaybackListFailed => "Tải danh sách bản ghi thất bại: {error}.",

        // Startup errors
        Key::DataDirError => "Không ghi được vào thư mục dữ liệu:",
        Key::StartupFailed => "Không thể khởi động CamDeck: {error}",

        // Common actions & shell chrome
        Key::AddCamera => "Thêm camera",
        Key::ImportCameras => "Nhập từ tệp",
        Key::AccountsAndBridges => "Tài khoản & cầu nối",
        Key::Settings => "Cài đặt",
        Key::Cameras => "Camera",
        Key::Snapshot => "Chụp ảnh",
        Key::SnapshotNeedsLive => "Chỉ chụp được khi đang xem trực tiếp",
        Key::SnapshotSelectTile => "Chụp ảnh (chọn một ô đang phát trước)",
        Key::Record => "Ghi hình",
        Key::RecordStop => "Dừng ghi hình",
        Key::RecordNeedsLive => "Chỉ ghi hình được khi đang xem trực tiếp",
        Key::RecordSelectTile => "Ghi hình (chọn một ô đang phát trước)",
        Key::RecordDir => "Ghi hình",
        Key::Playback => "Xem lại",
        Key::PlaybackSoon => "Xem lại (sắp có)",
        Key::PlaybackSelectTile => "Xem lại (chọn một camera trước)",
        Key::PlaybackBackToLive => "Quay lại trực tiếp",
        Key::ToggleSidebar => "Ẩn/hiện danh sách camera",
        Key::GridLayout => "Bố cục {cells} ô",
        Key::PageOf => "Trang {page}/{pages}",
        Key::PrevPage => "Trang trước",
        Key::NextPage => "Trang sau",
        Key::Fullscreen => "Toàn màn hình (nhấp đúp)",
        Key::ExitFullscreen => "Thoát toàn màn hình (Esc)",
        Key::RemoveFromGrid => "Gỡ khỏi lưới",
        Key::AudioUnmute => "Bật âm thanh",
        Key::AudioMute => "Tắt âm thanh",
        Key::AudioFailed => "Không phát được âm thanh — kiểm tra loa",
        Key::TileMore => "Thêm",
        Key::AudioVolume => "Âm lượng",
        Key::Dismiss => "Đóng",
        Key::CloseDialog => "Đóng (Esc)",
        Key::Cancel => "Huỷ",
        Key::Retry => "Thử lại",
        Key::Save => "Lưu",
        Key::Close => "Đóng",
        Key::Apply => "Áp dụng",
        Key::ResetDefault => "Mặc định",
        Key::Delete => "Xoá",
        Key::Confirm => "Xác nhận",
        Key::Edit => "Sửa",
        Key::Refresh => "Làm mới",
        Key::Skip => "Bỏ qua",
        Key::Submit => "Gửi",
        Key::EmptyTitle => "Chưa có camera nào",
        Key::EmptyDetail => {
            "Thêm camera LAN, nhập từ tệp, hoặc đăng nhập EZVIZ để xem camera đám mây."
        }
        Key::SignInEzviz => "Đăng nhập EZVIZ",

        // PTZ
        Key::PtzZoomIn => "Phóng to (+)",
        Key::PtzZoomOut => "Thu nhỏ (−)",
        Key::PtzPad => "Xoay camera: giữ để di chuyển, hoặc dùng phím mũi tên",
        Key::PtzSpeed => "Tốc độ PTZ: {label} (bấm để đổi)",
        Key::PtzSpeedSlow => "Chậm",
        Key::PtzSpeedMedium => "Vừa",
        Key::PtzSpeedFast => "Nhanh",
        Key::PtzPreset => "Vị trí đặt sẵn",
        Key::PtzPresetNumbered => "Vị trí {n}",
        Key::PtzNoPresets => "Chưa có điểm đặt",

        // Playback
        Key::PlaybackSdBadge => "Thẻ nhớ",
        Key::PlaybackViaCloudBadge => "Thẻ nhớ · Cloud",
        Key::PlaybackPrevDay => "Ngày trước",
        Key::PlaybackNextDay => "Ngày sau",
        Key::PlaybackToday => "Hôm nay",
        Key::PlaybackRefresh => "Tải lại danh sách bản ghi",
        Key::PlaybackLoading => "Đang tải danh sách bản ghi…",
        Key::PlaybackUnsupportedTitle => "Chưa hỗ trợ xem lại",
        Key::PlaybackUnsupportedDetail => {
            "Camera LAN chưa hỗ trợ xem lại. Đăng nhập EZVIZ để xem thẻ nhớ từ xa."
        }
        Key::PlaybackEmptyTitle => "Không có bản ghi trong ngày này",
        Key::PlaybackEmptyDetail => "Chọn ngày khác ở thanh phía trên để kiểm tra.",
        Key::PlaybackFailedTitle => "Không tải được danh sách bản ghi",
        Key::PlaybackPickSegment => "Chọn một đoạn trên dòng thời gian bên dưới để phát",
        Key::PlaybackPlayLatest => "Phát bản ghi mới nhất",
        Key::PlaybackSegmentsCount => "{count} đoạn ghi hình",

        // Verify code dialog
        Key::VerifyCodeTitle => "Mã xác minh",
        Key::VerifyCodeDetail => "Nhập mã 6 ký tự trên nhãn camera.",
        Key::VerifyCodeTooltip => "Hoặc mã bạn đã đổi trong ứng dụng EZVIZ.",
        Key::VerifyCodeHint => "Mã xác minh",

        // Settings dialog
        Key::SettingsAppearance => "Giao diện",
        Key::SettingsLanguage => "Ngôn ngữ",
        Key::SettingsTheme => "Chế độ màu",
        Key::SettingsStorage => "Lưu trữ",
        Key::SettingsAdvanced => "Nâng cao",
        Key::LangSystem => "Theo hệ thống",
        Key::LangVi => "Tiếng Việt",
        Key::LangEn => "English",
        Key::ThemeSystem => "Theo hệ thống",
        Key::ThemeLight => "Sáng",
        Key::ThemeDark => "Tối",
        Key::SettingsSnapshotsDir => "Ảnh chụp",
        Key::SettingsDirTooltip => "Nhập đường dẫn đầy đủ ngoài ổ C: rồi bấm Áp dụng.",
        Key::SettingsDecode => "Giải mã",
        Key::SettingsDecodeAuto => "Tự động",
        Key::SettingsDecodeCpu => "CPU",
        Key::SettingsDecodeTooltip => "Tự động ưu tiên GPU; chuyển CPU nếu gặp lỗi hiển thị.",
        Key::SettingsLogLevel => "Mức nhật ký",
        Key::SettingsLogDefault => "Mặc định",
        Key::SettingsLogRestartTip => "Áp dụng sau khi khởi động lại.",
        Key::SettingsDataDir => "Thư mục dữ liệu",
        Key::DirRejectedSystemDrive => "Chọn thư mục ngoài ổ C:.",
        Key::DirRejectedNotAbsolute => "Nhập đường dẫn đầy đủ (vd. E:\\CamDeck).",

        // Notification settings
        Key::SettingsNotifications => "Thông báo",
        Key::SettingsNotificationsEnabled => "Bật thông báo hệ thống",
        Key::SettingsNotificationsDnd => "Không làm phiền",
        Key::SettingsNotificationsDndRange => "Khung giờ:",
        Key::SettingsNotificationsCameras => "Camera nhận thông báo",
        Key::SettingsNotificationsKinds => "Loại sự kiện",

        // Notification centre & events
        Key::NotificationsTitle => "Trung tâm thông báo",
        Key::NotificationsBellTooltip => "Thông báo",
        Key::NotificationsEmpty => "Không có thông báo nào.",
        Key::NotificationsMarkAllRead => "Đã xem tất cả",
        Key::NotificationsFilterAllCameras => "Tất cả camera",
        Key::NotificationsFilterAllKinds => "Tất cả sự kiện",
        Key::NotificationsFilterCamera => "Camera",
        Key::NotificationsFilterKind => "Sự kiện",
        Key::NotificationsViewPicture => "Xem ảnh",
        Key::NotificationsViewPlayback => "Xem lại",
        Key::EventKindMotion => "Chuyển động",
        Key::EventKindPerson => "Người",
        Key::EventKindVehicle => "Phương tiện",
        Key::EventKindSound => "Âm thanh",
        Key::EventKindDoorbell => "Chuông cửa",
        Key::EventKindOther => "Khác",
        Key::TimeJustNow => "Vừa xong",
        Key::TimeMinutesAgo => "{n} phút trước",
        Key::TimeHoursAgo => "{n} giờ trước",
        Key::TimeYesterday => "Hôm qua",
        Key::TimeDaysAgo => "{n} ngày trước",

        // Add / Edit camera dialog
        Key::AddCamSavedHeading => "Camera LAN",
        Key::AddCamScanHeading => "Trên mạng",
        Key::AddCamRescan => "Quét lại",
        Key::AddCamScanning => "Đang quét…",
        Key::AddCamScanFailed => "Quét thất bại: {error}",
        Key::AddCamScanEmpty => "Không thấy camera. Nhập bên dưới.",
        Key::AddCamUse => "Chọn",
        Key::AddCamDetailsHeading => "Thông tin camera",
        Key::AddCamEditHeading => "Sửa camera",
        Key::AddCamName => "Tên",
        Key::AddCamIp => "Địa chỉ IP",
        Key::AddCamBrand => "Loại",
        Key::AddCamPassword => "Mật khẩu",
        Key::AddCamPasswordOptional => "Không bắt buộc",
        Key::AddCamAdvanced => "Nâng cao",
        Key::AddCamUsername => "Tài khoản",
        Key::AddCamRtspPort => "Cổng RTSP",
        Key::AddCamOnvifPort => "Cổng ONVIF",
        Key::AddCamMainPath => "Luồng chính",
        Key::AddCamSubPath => "Luồng phụ",
        Key::AddCamPresetHintEzviz => {
            "Bật RTSP trong ứng dụng EZVIZ (Mạng LAN). Mật khẩu là mã xác minh 6 ký tự trên nhãn camera."
        }
        Key::AddCamPresetHintImou => {
            "Mật khẩu là mã an toàn (Safety Code) trên nhãn camera hoặc mật khẩu bạn đã đặt."
        }
        Key::AddCamPresetHintGeneric => "Nhập đường dẫn RTSP theo tài liệu của hãng camera.",
        Key::AddCamTest => "Thử",
        Key::AddCamTesting => "Đang thử kết nối…",
        Key::AddCamTestOk => "Kết nối được. {summary}",
        Key::AddCamTestFailed => "Không kết nối được: {error}",
        Key::AddCamAdd => "Thêm",
        Key::AddCamPasswordSection => "Mật khẩu",
        Key::AddCamNewPasswordHint => "Mật khẩu mới",
        Key::AddCamClearPassword => "Xoá mật khẩu",
        Key::AddCamPasswordSaved => "Đã lưu mật khẩu mới.",
        Key::AddCamPasswordCleared => "Đã xoá mật khẩu đã lưu.",
        Key::AddCamErrMissingName => "Nhập tên camera.",
        Key::AddCamErrMissingHost => "Nhập địa chỉ IP hoặc tên máy.",
        Key::AddCamErrBadHost => "Địa chỉ không hợp lệ. Chỉ nhập IP hoặc tên máy.",
        Key::AddCamErrBadPort => "Cổng phải từ 1 đến 65535.",
        Key::AddCamErrEmptySecret => "Nhập mật khẩu mới trước khi lưu.",
        Key::AddCamErrStore => "Không lưu được mật khẩu. Kiểm tra kho mật khẩu Windows.",
        Key::CapLive => "Xem trực tiếp",
        Key::CapLiveStreams => "Xem trực tiếp ({streams})",
        Key::CapSnapshot => "Chụp ảnh",
        Key::CapAudio => "Âm thanh",
        Key::CapNone => "Chưa phát hiện khả năng nào",

        // Bridges dialog
        Key::BridgesHelper => "Bật cầu nối và đăng nhập để dùng camera đám mây.",
        Key::BridgesNone => "Chưa cài cầu nối nào.",
        Key::BridgeStateNotRunning => "Chưa chạy",
        Key::BridgeStateStarting => "Đang khởi động",
        Key::BridgeStateRunning => "Đang chạy",
        Key::BridgeStateIncompatible => "Không tương thích",
        Key::BridgeStateCrashed => "Đã dừng do lỗi",
        Key::BridgeStateBackoff => "Thử lại sau {secs} s",
        Key::BridgeStateDisabled => "Đã tắt",
        Key::BridgeDisabledHint => "Đã tắt do lỗi liên tiếp.",
        Key::BridgeLogTooltip => "Nhật ký: {path}",
        Key::BridgeConnect => "Kết nối",
        Key::BridgeDisconnect => "Ngắt",
        Key::BridgeSignOut => "Đăng xuất",
        Key::BridgeSignIn => "Đăng nhập",
        Key::CloudOnline => "Trực tuyến",
        Key::CloudOffline => "Ngoại tuyến",
        Key::CloudHasPtz => "PTZ",
        Key::CloudAdd => "Thêm",
        Key::CloudAddTooltip => "Thêm vào lưới",
        Key::CloudInGrid => "Trên lưới",
        Key::CloudMatchesLan => "Ghép: «{name}»",
        Key::CloudMatchesLanTooltip => "Dùng video LAN; PTZ qua đám mây khi cần.",
        Key::CaptchaRefresh => "Đổi mã",
        Key::CaptchaUnreadable => "Không hiện được ảnh mã. Bấm Đổi mã.",
        Key::CaptchaAlt => "Ảnh mã xác minh",

        // Import dialog
        Key::ImportDialogTitle => "Nhập từ EZVIZ Studio",
        Key::ImportHelper => "Kiểm tra địa chỉ IP rồi bấm Nhập. Mật khẩu hỏi sau.",
        Key::ImportNoScanner => "Không có bộ quét mạng. Nhập IP thủ công.",
        Key::ImportLoadFailed => "Không đọc được dữ liệu EZVIZ Studio: {error}",
        Key::ImportNotFound => "Không tìm thấy dữ liệu EZVIZ Studio.",
        Key::ImportEmpty => "Không có camera nào trong EZVIZ Studio.",
        Key::ImportColName => "Tên",
        Key::ImportColSerial => "Sê-ri",
        Key::ImportColIp => "IP",
        Key::ImportIpFoundTip => "Tự tìm thấy trên mạng",
        Key::ImportIpInvalid => "IP sai",
        Key::ImportScanning => "Đang quét…",
        Key::ImportScanFailed => "Quét mạng thất bại: {error}. Nhập IP thủ công.",
        Key::ImportFoundDevices => "Tìm thấy {count} thiết bị",
        Key::ImportDetails => "Chi tiết",
        Key::ImportSource => "Nguồn: {path}",
        Key::ImportPrevious => "Đã nhập lúc {at}. Nhập lại sẽ thêm camera mới.",
        Key::ImportLayout => "Bố cục Studio: {cells} ô, {assigned} camera",
        Key::ImportPhotoAccepted => "Thư mục ảnh: {path}",
        Key::ImportPhotoSkipped => "Bỏ qua thư mục ảnh {path} ({reason}).",
        Key::ImportSkipReasonCDrive => "ổ hệ thống C:",
        Key::ImportSkipReasonRelative => "đường dẫn chưa đầy đủ",
        Key::ImportActionCount => "Nhập ({count})",
        Key::ImportNeedIpTip => "Cần ít nhất 1 địa chỉ IP.",
    }
}
