//! Vietnamese UI string table.

use super::Key;

pub fn lookup(key: Key) -> &'static str {
    match key {
        // Tile status & hints
        Key::TileHintEncryptionKey => "Sai hoặc thiếu mã xác minh camera",
        Key::TileHintImageEncryption => {
            "Video bị mã hóa — cần mã xác minh hoặc kiểm tra cài đặt video LAN (RTSP) của camera"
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
        Key::TileReasonOffline => "Camera ngoại tuyến",
        Key::TileWaking => "Đang đánh thức camera",
        Key::TileWakingDetail => "Có thể mất tới một phút",
        Key::TileDeviceOfflineDetail => {
            "Đám mây báo camera đang ngoại tuyến. Camera sẽ tự kết nối lại khi trực tuyến, hoặc bấm Thử lại."
        }
        Key::TileReasonCloud => "Lỗi đám mây",
        Key::TileReasonStream => "Lỗi luồng video",
        Key::TileReasonKicked => "Đang mở ở nơi khác",
        Key::TileCantConnect => "Không kết nối được. Hãy thử lại.",
        Key::ImageEncryptionDetail => {
            "Kiểm tra mã xác minh camera hoặc cài đặt Mã hóa hình ảnh của video LAN (RTSP) rồi thử lại."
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
        Key::FfmpegMissingDetail => "Cài lại Peeper để khôi phục FFmpeg.",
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
        Key::PtzViaCloud => "PTZ qua đám mây {brand}",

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
        Key::ErrWhyNotSupported => {
            "Camera hoặc cầu nối này chưa làm được việc đó. Hãy thử cách khác."
        }
        Key::ErrWhyAuth => "Mật khẩu hoặc mã chưa đúng. Kiểm tra rồi thử lại.",
        Key::ErrWhyOffline => {
            "Không liên lạc được với camera hoặc dịch vụ. Kiểm tra mạng rồi thử lại."
        }
        Key::ErrWhyTimeout => "Chờ quá lâu mà không có phản hồi. Kiểm tra mạng rồi thử lại.",
        Key::ErrWhyRateLimited => {
            "Thử quá nhiều lần trong thời gian ngắn. Chờ một phút rồi thử lại."
        }
        Key::ErrWhyVendor => "Dịch vụ của hãng camera báo lỗi. Hãy thử lại sau.",
        Key::ErrWhyIncompatible => {
            "Phiên bản này không dùng được với Peeper. Cập nhật cầu nối rồi thử lại."
        }
        Key::ErrWhyProtocol => "Không hiểu được phản hồi. Khởi động lại camera rồi thử lại.",
        Key::ErrWhySecretStore => "Peeper không mở được kho mật khẩu. Mở lại Peeper rồi thử lại.",
        Key::ErrWhyMedia => "Không mở được video. Kiểm tra cài đặt luồng của camera rồi thử lại.",
        Key::ErrWhyIo => {
            "Peeper không đọc hoặc ghi được tệp. Kiểm tra dung lượng ổ đĩa rồi thử lại."
        }
        Key::ErrWhyInternal => "Peeper gặp lỗi bên trong. Hãy thử lại hoặc mở lại Peeper.",

        // Banners & toasts
        Key::SnapshotSaved => "Đã lưu ảnh: {path}",
        Key::SnapshotFailed => "Không chụp được ảnh. {error}",
        Key::RecordingSaved => "Đã lưu video: {path}",
        Key::RecordingDiskFull => {
            "Ghi hình đã dừng: ổ đĩa đầy. Giải phóng dung lượng hoặc đổi thư mục ghi hình."
        }
        Key::RecordingIoFailed => {
            "Ghi hình đã dừng vì không ghi được tệp. Kiểm tra thư mục ghi hình trong Cài đặt."
        }
        Key::SettingsSaveFailed => "Không lưu được cài đặt.",
        Key::LayoutSaveFailed => "Không lưu được bố cục.",
        Key::BridgeNotRunning => "Cầu nối {id} chưa chạy.",
        Key::BridgeNotInstalled => "Cầu nối {id} chưa được cài đặt.",
        Key::LoginExpired => "Phiên đăng nhập đã hết hạn. Hãy bắt đầu lại.",
        Key::LoginCheckFields => "Đăng nhập thất bại. Kiểm tra các trường rồi thử lại.",
        Key::LoginDone => "Đã đăng nhập {id}.",
        Key::LoginFailed => "Đăng nhập {id} thất bại. {error}",
        Key::LoginRetry => "Chưa gửi được đăng nhập {id}. {error}",
        Key::AccountActionFailed => "Thao tác tài khoản thất bại. {error}",
        Key::VerifyCodeSaved => "Đã lưu mã xác minh; đang kết nối lại.",
        Key::VerifyCodeEphemeral => {
            "Đã dùng mã xác minh cho phiên này (không truy cập được kho mật khẩu)."
        }
        Key::PlaybackListFailed => "Không tải được danh sách bản ghi. {error}",

        // Startup errors
        Key::DataDirError => "Không ghi được vào thư mục dữ liệu:",
        Key::StartupFailed => {
            "Peeper không khởi động được. Nếu Peeper còn trong Trình quản lý tác vụ, hãy đóng nó ở đó rồi mở lại.\n\nChi tiết: {error}"
        }

        // Common actions & shell chrome
        Key::AddCamera => "Thêm camera",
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
        Key::TalkHold => "Giữ để nói",
        Key::Talking => "Đang nói",
        Key::TalkMicMissing => "Không tìm thấy micro",
        Key::TalkMicDenied => "Windows chặn micro — bật trong Cài đặt › Quyền riêng tư › Micro",
        Key::TalkUnsupported => "Camera không hỗ trợ đàm thoại",
        Key::TalkAuth => "Sai mật khẩu camera — không nói được",
        Key::TalkProtocol => "Camera phản hồi không đúng định dạng",
        Key::TalkReset => "Camera đã ngắt kết nối — thử lại sau giây lát",
        Key::TalkFailed => "Không nói được với camera",
        Key::TileMore => "Thêm",
        Key::QuickPrivacy => "Riêng tư",
        Key::QuickPrivacyTip => "Che ống kính, dừng hình",
        Key::QuickTracking => "Theo dõi",
        Key::QuickTrackingTip => "Tự xoay theo người chuyển động",
        Key::QuickAlarmLight => "Đèn",
        Key::QuickAlarmLightTip => "Đèn cảnh báo",
        Key::QuickFlip => "Lật hình",
        Key::QuickFlipTip => "Lật ngược hình ảnh",
        Key::QuickSiren => "Còi",
        Key::QuickSirenTip => "Bật còi báo động",
        Key::QuickStatusLed => "Đèn LED",
        Key::QuickStatusLedTip => "Đèn trạng thái trên camera",
        Key::DeviceSheet => "Thiết bị",
        Key::DeviceModel => "Mẫu",
        Key::DeviceFirmware => "Firmware",
        Key::DeviceSerial => "Số sê-ri",
        Key::DeviceWifi => "Wi-Fi",
        Key::DeviceUnknown => "Không rõ",
        Key::StorageTitle => "Bộ nhớ",
        Key::StorageLoading => "Đang đọc…",
        Key::StorageReadFailed => "Không đọc được bộ nhớ",
        Key::StorageNoCard => "Không có thẻ",
        Key::StorageCardN => "Thẻ {n}",
        Key::StorageNormal => "Bình thường",
        Key::StorageUnformatted => "Chưa định dạng",
        Key::StorageFormatting => "Đang định dạng",
        Key::StorageError => "Lỗi thẻ",
        Key::StorageFree => "Còn trống {free} / {total}",
        Key::RebootButton => "Khởi động lại",
        Key::RebootConfirm => "Khởi động lại camera? Camera sẽ mất kết nối khoảng một phút.",
        Key::TileRestarting => "Đang khởi động lại…",
        Key::SirenConfirm => "Bật còi báo động?",
        Key::SirenStart => "Bật còi",
        Key::SirenOn => "Còi đang kêu",
        Key::SirenStop => "Tắt còi",
        Key::PrivacyOn => "Đang bật riêng tư",
        Key::QuickFailed => "Không đổi được cài đặt",
        Key::DetectionGroup => "Phát hiện",
        Key::DetectionSensitivity => "Độ nhạy",
        Key::DetectionSensitivityUp => "Tăng độ nhạy",
        Key::DetectionSensitivityDown => "Giảm độ nhạy",
        Key::DetectionHuman => "Người",
        Key::DetectionVehicle => "Xe",
        Key::NightVisionGroup => "Nhìn đêm",
        Key::NightVisionSmart => "Thông minh",
        Key::NightVisionColor => "Màu",
        Key::NightVisionIr => "Hồng ngoại",
        Key::NightVisionOff => "Tắt",
        // Defence mode
        Key::DefenceModeHome => "Tại nhà",
        Key::DefenceModeAway => "Vắng nhà",
        Key::DefenceModeSleep => "Ngủ",
        Key::DefenceModeOff => "Tắt",
        Key::DefenceModeCurrent => "Chế độ hiện tại: {mode}",
        Key::DefenceScheduleTitle => "Lịch thiết phòng",
        Key::LiveQualityTitle => "Chất lượng xem trực tiếp",
        Key::LiveQualityAuto => "Tự động",
        Key::LiveQualitySmooth => "Mượt",
        Key::LiveQualityHigh => "HD",
        Key::DefenceScheduleReadOnly => "Chỉ xem (API chưa xác nhận)",
        Key::AudioVolume => "Âm lượng",
        Key::Dismiss => "Đóng",
        Key::CloseDialog => "Đóng (Esc)",
        Key::Cancel => "Huỷ",
        Key::Retry => "Thử lại",
        Key::RetryNow => "Thử lại ngay",
        Key::TileRetryingIn => "Tự thử lại sau {secs} giây",
        Key::Save => "Lưu",
        Key::Close => "Đóng",
        Key::Apply => "Áp dụng",
        Key::ResetDefault => "Mặc định",
        Key::Delete => "Xóa",
        Key::Confirm => "Xác nhận",
        Key::Edit => "Sửa",
        Key::Refresh => "Làm mới",
        Key::Skip => "Bỏ qua",
        Key::Submit => "Gửi",
        Key::EmptyTitle => "Chưa có camera nào",
        Key::EmptyDetail => "Thêm camera LAN, nhập từ tệp, hoặc đăng nhập để xem camera đám mây.",
        Key::SignInTo => "Đăng nhập {brand}",
        Key::SignInCloud => "Đăng nhập tài khoản đám mây",

        // PTZ
        Key::PtzZoomIn => "Zoom vào (+)",
        Key::PtzZoomOut => "Zoom ra (−)",
        Key::PtzPad => "Xoay camera: giữ để di chuyển, hoặc dùng phím mũi tên",
        Key::PtzSpeed => "Tốc độ PTZ: {label} (bấm để đổi)",
        Key::PtzSpeedSlow => "Chậm",
        Key::PtzSpeedMedium => "Vừa",
        Key::PtzSpeedFast => "Nhanh",
        Key::PtzPointMode => "Chạm xoay",
        Key::PtzPointTip => "Bấm lên video để xoay vào điểm đó",
        Key::ZoomResetTip => "Đặt lại thu phóng (nhấp đúp)",
        Key::ZoomMenuReset => "Đặt lại thu phóng",
        Key::SharpChipOn => "Nét hơn",
        Key::SharpChipOnTip => {
            "Phóng to sắc nét đang bật: hình phóng to được nâng độ phân giải và làm nét. Nhấp để tắt; bật lại trong Cài đặt."
        }
        Key::SharpChipDecodeOnly => "Nét hơn: chỉ giải mã",
        Key::SharpChipDecodeOnlyTip => {
            "Card đồ hoạ này không chạy được bộ làm nét, nên chỉ phần đang phóng được giải mã đủ chi tiết. Nhấp để tắt Phóng to sắc nét; bật lại trong Cài đặt."
        }
        Key::SharpChipUnavailable => "Không làm nét được",
        Key::SharpChipUnavailableTip => {
            "Card đồ hoạ này không chạy được bộ làm nét và nhận diện cần cả khung hình, nên hình phóng to không được làm nét. Nhấp để tắt Phóng to sắc nét; bật lại trong Cài đặt."
        }
        Key::PtzPreset => "Vị trí đặt sẵn",
        Key::PtzPresetNumbered => "Vị trí {n}",
        Key::PtzNoPresets => "Chưa có vị trí đặt sẵn",
        Key::PtzPresetSave => "Lưu vị trí",
        Key::PtzPresetSaveTitle => "Lưu vị trí",
        Key::PtzPresetRename => "Đổi tên",
        Key::PtzPresetRenameTitle => "Đổi tên vị trí",
        Key::PtzPresetDelete => "Xóa vị trí",
        Key::PtzPresetNameHint => "Tên vị trí (tuỳ chọn)",
        Key::PtzPresetSaveFailed => "Không lưu được vị trí đặt sẵn. {error}",
        Key::PtzPresetDeleteFailed => "Không xóa được vị trí đặt sẵn. {error}",
        Key::PtzPresetNoPreview => "Chưa có ảnh xem trước",
        Key::PtzPresetRenameFailed => {
            "Camera không nhận tên mới nên tên chỉ được lưu trong Peeper. {error}"
        }
        Key::PtzPresetRenameLocalOnly => {
            "Camera này không lưu được tên vị trí, nên tên chỉ được lưu trong Peeper."
        }
        Key::PtzPresetViewCards => "Thẻ vị trí",
        Key::PtzPresetViewList => "Danh sách vị trí",
        Key::PtzPresetViewTable => "Bảng vị trí",
        Key::PtzPresetGo => "Đi tới vị trí",
        Key::PtzPresetSelect => "Chọn vị trí",
        Key::PtzPresetColIndex => "#",
        Key::PtzPresetColName => "Tên",
        Key::PtzPresetColSource => "Nguồn",
        Key::PtzPresetColSchedule => "Lịch",
        Key::PtzPresetColActions => "Thao tác",
        Key::PtzPresetSourceCamera => "Camera",
        Key::PtzPresetSourceCloud => "Đám mây",
        Key::PtzPresetSourceLocal => "Peeper",
        Key::PtzPresetSourceNone => "Mặc định",
        Key::PtzPresetSourceCameraTip => "Tên do camera trả về",
        Key::PtzPresetSourceCloudTip => "Tên lấy từ tài khoản đám mây",
        Key::PtzPresetSourceLocalTip => "Tên lưu cục bộ trong Peeper",
        Key::PtzPresetSourceNoneTip => "Chưa đặt tên; đánh số theo vị trí",
        Key::PtzPresetSchedulePaused => "Tạm dừng",
        Key::PtzPresetScheduleNone => "Không có",

        // Window chrome
        Key::WindowMinimize => "Thu nhỏ",
        Key::WindowMaximize => "Phóng to",
        Key::WindowRestore => "Khôi phục",
        Key::WindowClose => "Đóng",

        // Playback
        Key::PlaybackSdBadge => "Thẻ nhớ",
        Key::PlaybackViaCloudBadge => "Thẻ nhớ · Đám mây",
        Key::PlaybackPrevDay => "Ngày trước",
        Key::PlaybackNextDay => "Ngày sau",
        Key::PlaybackToday => "Hôm nay",
        Key::PlaybackRefresh => "Tải lại danh sách bản ghi",
        Key::PlaybackLoading => "Đang tải danh sách bản ghi…",
        Key::PlaybackUnsupportedTitle => "Chưa hỗ trợ xem lại",
        Key::PlaybackUnsupportedDetail => {
            "Camera LAN chưa hỗ trợ xem lại. Đăng nhập tài khoản đám mây để xem thẻ nhớ từ xa."
        }
        Key::PlaybackEmptyTitle => "Không có bản ghi trong ngày này",
        Key::PlaybackEmptyDetail => "Chọn ngày khác ở thanh phía trên để kiểm tra.",
        Key::PlaybackNoCardTitle => "Camera này không có thẻ SD",
        Key::PlaybackFailedTitle => "Không tải được danh sách bản ghi",
        Key::PlaybackPickSegment => "Chọn một đoạn trên dòng thời gian bên dưới để phát",
        Key::PlaybackPlayLatest => "Phát bản ghi mới nhất",
        Key::PlaybackSegmentsCount => "{count} đoạn ghi hình",
        Key::PlaybackCloudLegend => "Đám mây",
        Key::PlaybackCloudNotPlayable => "Bản ghi cloud chưa phát được trong Peeper",
        Key::PlaybackJumpToEvent => "Nhảy tới sự kiện",
        Key::PlaybackEventsLoading => "Đang tải sự kiện…",
        Key::PlaybackLegendRecorded => "Có bản ghi",
        Key::PlaybackLegendPerson => "Người",
        Key::PlaybackLegendOther => "Chuyển động, khác",
        Key::PlaybackSnapshot => "Lưu ảnh",
        Key::ClipExport => "Lưu đoạn video",
        Key::PlaybackPause => "Tạm dừng",
        Key::PlaybackResume => "Phát tiếp",
        Key::PlaybackBack10 => "Lùi 10 giây",
        Key::PlaybackForward10 => "Tới 10 giây",
        Key::PlaybackSpeedUnsupported => "Bản ghi của camera này chưa đổi được tốc độ phát",
        Key::PlaybackPlaySelection => "Phát từ đầu đoạn chọn",
        Key::PlaybackClearSelection => "Bỏ chọn (Esc)",
        Key::PlaybackSelectHint => "Kéo trên thanh thời gian để chọn một đoạn",
        Key::PlaybackPaused => "Đã tạm dừng",
        Key::PlaybackSpeedHalf => "0,5×",
        Key::PlaybackSpeedGroup => "Tốc độ phát",
        Key::ClipFrom => "Bắt đầu",
        Key::ClipTo => "Kết thúc",
        Key::ClipFolder => "Thư mục",
        Key::ClipHint => "Giờ dạng HH:MM:SS, tối đa 10 phút.",
        Key::ClipSave => "Lưu",
        Key::ClipBadTime => "Nhập giờ dạng HH:MM:SS.",
        Key::ClipOrder => "Giờ kết thúc phải sau giờ bắt đầu.",
        Key::ClipTooLong => "Đoạn video dài tối đa 10 phút.",
        Key::ClipSaving => "Đang lưu đoạn video… {percent}%",
        Key::ClipSaved => "Đã lưu đoạn video: {path}",
        Key::ClipOpenFolder => "Mở thư mục",
        Key::ClipNoVideo => "Không có video trong khoảng này.",
        Key::ClipDiskFull => "Ổ đĩa đầy, chưa lưu được đoạn video.",
        Key::ClipIoFailed => "Không lưu được đoạn video.",

        // Verify code dialog
        Key::VerifyCodeTitle => "Mã xác minh",
        Key::VerifyCodeDetail => "Nhập mã 6 ký tự trên nhãn camera.",
        Key::VerifyCodeTooltip => "Hoặc mã bạn đã đổi trong ứng dụng EZVIZ.",
        Key::VerifyCodeHint => "Mã xác minh",

        // Settings dialog
        Key::SettingsAppearance => "Giao diện",
        Key::SettingsLanguage => "Ngôn ngữ",
        Key::SettingsTheme => "Chế độ màu",
        Key::SettingsAccent => "Màu nhấn",
        Key::SettingsAccentHint => "Màu của phần được chọn, nổi bật và các nút.",
        Key::SettingsSystemTitleBar => "Dùng thanh tiêu đề hệ thống",
        Key::SettingsPopupsOnTop => "Giữ cửa sổ bật lên trên các cửa sổ khác",
        Key::SettingsPopupsOnTopHint => {
            "Bật: cửa sổ bật lên luôn nằm trên các ứng dụng khác, kể cả khi bạn chuyển đi. Tắt: chúng đi cùng Peeper và nằm sau ứng dụng khác khi bạn bấm Alt+Tab."
        }
        Key::SettingsStorage => "Lưu trữ",
        Key::SettingsAdvanced => "Nâng cao",
        Key::SettingsAccounts => "Tài khoản & cầu nối",
        Key::SettingsBrowse => "Duyệt…",
        Key::CameraLabelChannel => "Kênh",
        Key::SettingsGamepad => "Tay cầm",
        Key::PadEnable => "Dùng tay cầm",
        Key::DetectTitle => "Nhận diện",
        Key::DetectModeOff => "Tắt",
        Key::DetectModeMotion => "Chuyển động",
        Key::DetectModeObjects => "Vật thể",
        Key::DetectPerson => "Người",
        Key::DetectVehicle => "Xe",
        Key::DetectAnimal => "Động vật",
        Key::DetectMotion => "Chuyển động",
        Key::SettingsDetection => "Nhận diện cục bộ",
        Key::DetectEnable => "Nhận diện người, xe và chuyển động ngay trên máy này",
        Key::DetectDevice => "Thiết bị nhận diện",
        Key::DetectDeviceNote => {
            "Tự động dùng card đồ họa khi chạy được, nếu không thì dùng bộ xử lý. Chế độ tiết kiệm chạy Tự động trên bộ xử lý để đỡ tốn bộ nhớ."
        }
        Key::DetectDeviceAuto => "Tự động",
        Key::DetectDeviceGpu => "GPU",
        Key::DetectDeviceCpu => "CPU",
        Key::DetectSpeed => "Tốc độ nhận diện",
        Key::DetectSpeedNote => {
            "Tốc độ cao bám vật thể chuyển động sát hơn nhưng tốn nhiều CPU hoặc GPU hơn."
        }
        Key::DetectSpeedSaver => "Tiết kiệm",
        Key::DetectSpeedBalanced => "Cân bằng",
        Key::DetectSpeedRealtime => "Thời gian thực",
        Key::DetectBackendGpu => "GPU (DirectML)",
        Key::DetectBackendCpu => "CPU",
        Key::DetectBackendCpuFallback => "CPU (không dùng được GPU)",
        Key::DetectBackendCpuEco => "CPU (chế độ tiết kiệm)",
        Key::DetectStatusDevice => "Thiết bị:",
        Key::DetectMaxCameras => "Số camera cùng lúc",
        Key::DetectSensitivity => "Độ nhạy chuyển động",
        Key::DetectBorder => "Tô viền ô camera",
        Key::DetectNotify => "Thêm nhận diện vào thông báo",
        Key::DetectStatusOff => "Nhận diện cục bộ đang tắt.",
        Key::DetectStatusNoCameraAdded => {
            "Đã bật nhận diện. Hãy thêm camera trước, rồi đặt sang Chuyển động hoặc Vật thể."
        }
        Key::DetectStatusNoCamera => {
            "Đã bật nhận diện nhưng chưa có camera nào dùng. Hãy đặt một camera sang Chuyển động hoặc Vật thể."
        }
        Key::DetectStatusWorkerFailed => "Không khởi động được nhận diện; xem nhật ký.",
        Key::DetectStatusStarting => "Đang chờ hình đầu tiên.",
        Key::DetectStatusRunning => "Nhận diện đang chạy.",
        Key::DetectStatusNoFrames => {
            "Gần đây chưa phân tích được hình nào. Camera đặt Chuyển động hoặc Vật thể phải đang hiện trong lưới."
        }
        Key::DetectModelMissing => {
            "Chế độ Vật thể không dùng được: thiếu tệp mô hình. Chuyển động vẫn hoạt động; hãy cài lại Peeper để dùng lại Vật thể."
        }
        Key::DetectModelFailed => {
            "Chế độ Vật thể không dùng được: không nạp được mô hình (xem nhật ký). Chuyển động vẫn hoạt động."
        }
        Key::DetectPerCameraHint => "Chọn chế độ cho từng camera trong menu Thêm của camera.",
        Key::DetectAllCameras => "Bật Vật thể cho mọi camera",
        Key::DetectTileModel => "Vật thể: không có mô hình",
        Key::DetectTileWorkerFailed => "Không khởi động được nhận diện",
        Key::DetectTileLimit => "Chưa phân tích: đã đủ giới hạn {n} camera",
        Key::DetectLimitNote => {
            "{on} camera đang đặt Chuyển động hoặc Vật thể, nhưng chỉ phân tích {n} camera cùng lúc. Hãy tăng \"Số camera cùng lúc\" để gồm cả các camera còn lại."
        }
        Key::PadNone => "Chưa thấy tay cầm nào",
        Key::PadKindXbox => "Kiểu Xbox",
        Key::PadKindPlayStation => "Kiểu PlayStation",
        Key::PadKindGeneric => "Tay cầm khác",
        Key::PadDeadzone => "Vùng chết",
        Key::PadSpeed => "Tốc độ PTZ",
        Key::PadInvertY => "Đảo trục dọc",
        Key::PadBackground => "Vẫn nhận khi cửa sổ ở nền",
        Key::PadButtons => "Nút bấm",
        Key::PadPressButton => "Bấm một nút…",
        Key::PadBindTip => "Bấm vào đây rồi bấm một nút trên tay cầm",
        Key::PadTest => "Thử tay cầm",
        Key::PadReset => "Khôi phục mặc định",
        Key::PadSticks => "Cần trái xoay camera, cần phải dời khung zoom, LT/RT (L2/R2) zoom.",
        Key::PadPresetHint => "Giữ {button} + D-pad: vị trí đặt sẵn 1–4",
        Key::PadConnected => "Đã kết nối {name}",
        Key::PadDisconnected => "Đã ngắt {name}",
        Key::PadNoPtz => "Camera này không xoay được",
        Key::PadNoPreset => "Chưa có vị trí đặt sẵn {n}",
        Key::PadActFullscreen => "Toàn màn hình",
        Key::PadActBack => "Quay lại",
        Key::PadActSnapshot => "Chụp ảnh",
        Key::PadActAudio => "Bật/tắt tiếng",
        Key::PadActMore => "Menu thêm",
        Key::PadActLayout => "Đổi lưới",
        Key::PadActPrev => "Trang/camera trước",
        Key::PadActNext => "Trang/camera sau",
        Key::PadActUp => "Lên",
        Key::PadActDown => "Xuống",
        Key::PadActLeft => "Trái",
        Key::PadActRight => "Phải",
        Key::SettingsShortcuts => "Phím tắt",
        Key::ShortcutsIntro => {
            "Các phím dùng trong cửa sổ chính. Phím tắt tạm dừng khi bạn đang gõ vào ô nhập chữ."
        }
        Key::ShortcutCatView => "Hiển thị",
        Key::ShortcutCatLayout => "Bố cục",
        Key::ShortcutCatCamera => "Camera",
        Key::ShortcutCatPtz => "Di chuyển camera",
        Key::ShortcutCatApp => "Ứng dụng",
        Key::ShortcutChange => "Đổi",
        Key::ShortcutResetAll => "Đặt lại mọi phím tắt",
        Key::ShortcutPress => "Bấm một phím cho “{action}”. Bấm Esc để hủy.",
        Key::ShortcutUnbound => "Chưa gán",
        Key::ShortcutReserved => "{key} đã được dành riêng, không dùng được.",
        Key::ShortcutUsedBy => "Trùng phím: {key} đang dùng cho “{action}”.",
        Key::ShortcutHoldHint => "Giữ phím",
        Key::ShortcutPressKey => "Bấm một phím…",
        Key::ShortcutUseHere => "Dùng {key} ở đây",
        Key::ShortcutConflictUnset => "“{action}” sẽ thành Chưa gán.",
        Key::ShortcutConflictLose => "“{action}” sẽ mất {key}.",
        Key::ShortcutResetAllAsk => "Đặt lại mọi phím tắt?",
        Key::ShortcutKeyCtrl => "Control",
        Key::ShortcutKeyShift => "Shift",
        Key::ShortcutKeyAlt => "Alt",
        Key::ShortcutKeyJoin => " cộng ",
        Key::ShortcutKeyUp => "Mũi tên lên",
        Key::ShortcutKeyDown => "Mũi tên xuống",
        Key::ShortcutKeyLeft => "Mũi tên trái",
        Key::ShortcutKeyRight => "Mũi tên phải",
        Key::ShortcutKeyComma => "Dấu phẩy",
        Key::ShortcutKeyPeriod => "Dấu chấm",
        Key::ShortcutKeyMinus => "Dấu trừ",
        Key::ShortcutKeyPlus => "Dấu cộng",
        Key::ShortcutKeyEquals => "Dấu bằng",
        Key::ShortcutKeySpace => "Phím cách",
        Key::ActFullscreen => "Toàn màn hình camera đang chọn",
        Key::ActFocusNext => "Chọn camera kế tiếp",
        Key::ActFocusPrev => "Chọn camera trước đó",
        Key::ActSearch => "Tìm camera",
        Key::ActLayout1 => "Bố cục 1 camera",
        Key::ActLayout4 => "Bố cục 4 camera",
        Key::ActLayout9 => "Bố cục 9 camera",
        Key::ActLayout16 => "Bố cục 16 camera",
        Key::ActSnapshot => "Chụp ảnh",
        Key::ActRecord => "Bắt đầu hoặc dừng ghi hình",
        Key::ActMute => "Bật hoặc tắt tiếng",
        Key::ActTalk => "Giữ để nói",
        Key::ActPtzUp => "Nhìn lên",
        Key::ActPtzDown => "Cúi xuống",
        Key::ActPtzLeft => "Xoay trái",
        Key::ActPtzRight => "Xoay phải",
        Key::ActPtzZoomIn => "Zoom vào",
        Key::ActPtzZoomOut => "Zoom ra",
        Key::ActEco => "Bật hoặc tắt chế độ tiết kiệm",
        Key::ActSettings => "Mở cài đặt",
        Key::ActNotifications => "Hiện hoặc ẩn thông báo",
        Key::ActQuickPrivacy => "Bật hoặc tắt chế độ riêng tư",
        Key::ActQuickTracking => "Bật hoặc tắt tự động theo dõi",
        Key::ActQuickAlarmLight => "Bật hoặc tắt đèn báo động",
        Key::ActQuickImageFlip => "Lật hình ảnh",
        Key::ActQuickStatusLed => "Bật hoặc tắt đèn trạng thái",
        Key::ActQuickSiren => "Hú còi báo động",
        Key::ActPresetSchedule => "Mở lịch vị trí",
        Key::ActDeviceSheet => "Mở thông tin thiết bị",
        Key::PinSection => "Ghim lên thanh nút",
        Key::PinSound => "Âm thanh",
        Key::PinAction => "Ghim {name} lên thanh nút",
        Key::UnpinFromBar => "Bỏ ghim khỏi thanh nút",
        Key::AudioVolumeAt => "Âm lượng {pct}%",
        Key::LangSystem => "Theo hệ thống",
        Key::LangVi => "Tiếng Việt",
        Key::LangEn => "English",
        Key::ThemeSystem => "Theo hệ thống",
        Key::ThemeLight => "Sáng",
        Key::ThemeDark => "Tối",
        Key::AccentBlue => "Xanh dương",
        Key::AccentTeal => "Xanh ngọc",
        Key::AccentGreen => "Xanh lá",
        Key::AccentAmber => "Hổ phách",
        Key::AccentRose => "Hồng",
        Key::AccentViolet => "Tím",
        Key::AccentGraphite => "Xám than",
        Key::AccentWindows => "Theo màu nhấn Windows",
        Key::SettingsSnapshotsDir => "Ảnh chụp",
        Key::SettingsDirTooltip => {
            "Nhập đường dẫn đầy đủ rồi bấm Áp dụng. Ổ C: dùng được, nhưng nên chọn ổ khác."
        }
        Key::SettingsEco => "Chế độ tiết kiệm",
        Key::SettingsEcoHint => {
            "Dùng ít CPU và điện nhất có thể. Cảnh báo vẫn đến. Chất lượng Tự động phát luồng phụ, số lần vẽ lại bị giới hạn, nhận diện cục bộ chạy ở tốc độ Tiết kiệm, và camera không có nhận diện sẽ dừng khi cửa sổ bị ẩn hoặc không được chọn."
        }
        Key::SettingsMcpAllow => "Cho phép tác nhân AI (MCP)",
        Key::SettingsMcpAllowHint => {
            "Cho một ứng dụng AI chạy trên máy này, như Claude, đọc danh sách camera, ảnh chụp, cảnh báo gần đây và tình trạng cập nhật. Ứng dụng chỉ kết nối tới một địa chỉ web trên máy này (127.0.0.1) và cần một mã bí mật. Chương trình và người dùng khác trên máy này có thể truy cập địa chỉ đó, chỉ mã bí mật chặn được họ, nên hãy tắt trên tài khoản Windows dùng chung. Mặc định tắt."
        }
        Key::SettingsMcpControl => "Cho phép tác nhân AI điều khiển Peeper",
        Key::SettingsMcpControlHint => {
            "Cho phép thêm việc mở camera, đổi bố cục, bắt đầu hoặc dừng ghi hình, bật tắt chế độ tiết kiệm và nhận diện, và xoay camera PTZ. Cần bật mục ở trên."
        }
        Key::McpConfirmation => "Hỏi trước khi AI hành động",
        Key::McpConfirmationHint => {
            "Điều khiển: hỏi trước khi ứng dụng AI thay đổi gì đó. Tất cả: hỏi cả khi chỉ đọc. Yêu cầu không trả lời trong 60 giây sẽ bị từ chối."
        }
        Key::McpConfirmNever => "Không bao giờ",
        Key::McpConfirmControl => "Điều khiển",
        Key::McpConfirmAll => "Tất cả",
        Key::McpPromptTitle => "Yêu cầu từ tác nhân AI",
        Key::McpPromptWants => "muốn:",
        Key::McpAllowOnce => "Cho phép một lần",
        Key::McpAllowSession => "Cho phép trong phiên này",
        Key::McpAllowSessionHint => {
            "Áp dụng cho kết nối của tác nhân này cho đến khi nó đóng hoặc quy tắc thay đổi."
        }
        Key::McpDeny => "Từ chối",
        Key::McpActHello => "Tự giới thiệu",
        Key::McpActAppStatus => "Đọc trạng thái ứng dụng",
        Key::McpActListCameras => "Liệt kê các camera",
        Key::McpActSnapshot => "Chụp ảnh từ {camera}",
        Key::McpActAlarms => "Đọc {n} cảnh báo mới nhất",
        Key::McpActAlarmsPictures => "Đọc {n} cảnh báo mới nhất kèm ảnh",
        Key::McpActGetEco => "Đọc chế độ Eco",
        Key::McpActUpdateStatus => "Kiểm tra trạng thái cập nhật",
        Key::McpActFocus => "Hiện {camera} trong cửa sổ chính",
        Key::McpActLayoutNone => "Đổi bố cục",
        Key::McpActLayoutGrid => "Hiện {grid} ô mỗi trang",
        Key::McpActLayoutPage => "Chuyển đến trang {page}",
        Key::McpActLayoutGridPage => "Hiện {grid} ô mỗi trang và chuyển đến trang {page}",
        Key::McpActRecordOn => "Bắt đầu ghi hình {camera}",
        Key::McpActRecordOff => "Dừng ghi hình {camera}",
        Key::McpActEcoOn => "Bật chế độ Eco",
        Key::McpActEcoOff => "Tắt chế độ Eco",
        Key::McpActDetectOn => "Bật phát hiện cho {camera}",
        Key::McpActDetectOff => "Tắt phát hiện cho {camera}",
        Key::McpActPtzMove => "Xoay {camera}: {direction}, trong {ms} ms",
        Key::McpActPtzGoto => "Xoay {camera} đến vị trí {preset}",
        Key::McpCameraFallback => "một camera",
        Key::McpDirLeft => "sang trái",
        Key::McpDirRight => "sang phải",
        Key::McpDirUp => "lên",
        Key::McpDirDown => "xuống",
        Key::McpDirZoomIn => "zoom vào",
        Key::McpDirZoomOut => "zoom ra",
        Key::SettingsMcpConnected => "Đang có một tác nhân AI kết nối.",
        Key::SettingsMcpConnectTitle => "Kết nối ứng dụng AI",
        Key::SettingsMcpConnectHint => {
            "Peeper phải đang mở. Chọn ứng dụng AI của bạn và sao chép cấu hình. Các bản sao không chứa mã bí mật: hãy đặt mã như hướng dẫn, hoặc dán mã từ nút Sao chép mã."
        }
        Key::SettingsMcpCopy => "Sao chép",
        Key::SettingsMcpCopyWhat => "Sao chép: {what}",
        Key::SettingsMcpCopied => "Đã sao chép",
        Key::McpHttpTitle => "Kết nối cục bộ",
        Key::McpHttpStatusRunning => "Máy chủ HTTP đang chạy.",
        Key::McpHttpStatusPortBusy => {
            "Một chương trình khác đang dùng cổng này. Hãy chọn cổng khác."
        }
        Key::McpHttpStatusFailed => {
            "Máy chủ HTTP không khởi động được hoặc dừng quá nhiều lần. Hãy tắt rồi bật lại mục Cho phép tác nhân AI để thử lại."
        }
        Key::McpHttpStatusNoToken => "Windows không lưu được mã bí mật, nên máy chủ HTTP đang tắt.",
        Key::McpHttpStatusBroken => {
            "Một yêu cầu của tác nhân AI bị lỗi bên trong Peeper, nên quyền truy cập của tác nhân đang tắt. Hãy khởi động lại Peeper để bật lại."
        }
        Key::McpHttpUrl => "Địa chỉ",
        Key::McpHttpPort => "Cổng: {port}",
        Key::McpHttpNewPort => "Chọn cổng khác",
        Key::McpHttpToken => "Mã bí mật (hãy giữ kín)",
        Key::McpHttpReveal => "Hiện",
        Key::McpHttpHide => "Ẩn",
        Key::McpHttpCopyToken => "Sao chép mã",
        Key::McpHttpRegenerate => "Tạo mã mới",
        Key::McpHttpRegenerateAsk => {
            "Tạo mã mới? Các ứng dụng AI đang kết nối sẽ bị ngắt cho đến khi bạn đưa mã mới cho chúng."
        }
        Key::McpHttpRegenerated => {
            "Đã tạo mã mới. Mã cũ không còn dùng được; hãy cập nhật các ứng dụng AI."
        }
        Key::McpAccessMigratedOff => {
            "Quyền cho tác tử AI đã tắt. Tác tử AI giờ kết nối qua một cổng HTTP cục bộ, nên hãy bật lại trong Cài đặt > MCP nếu bạn muốn."
        }
        Key::McpHttpRegenerateFailed => {
            "Windows không lưu được mã mới. Máy chủ HTTP đã tắt; mã cũ vẫn giữ nguyên."
        }
        Key::McpHttpClaudeCode => {
            "Claude Code: chạy lệnh này trong terminal (hãy đặt biến môi trường PEEPER_MCP_TOKEN bằng mã bí mật trước)"
        }
        Key::McpHttpClaudeCodeJson => {
            "Claude Code: .mcp.json (hãy đặt biến môi trường PEEPER_MCP_TOKEN bằng mã bí mật trước)"
        }
        Key::McpHttpVsCode => "VS Code: mcp.json (hỏi mã bí mật một lần)",
        Key::McpHttpCursor => {
            "Cursor: mcp.json (hãy đặt biến môi trường PEEPER_MCP_TOKEN bằng mã bí mật trước)"
        }
        Key::McpCodex => {
            "Codex: chạy lệnh này trong terminal (hãy đặt biến môi trường PEEPER_MCP_TOKEN bằng mã bí mật trước)"
        }
        Key::McpGemini => {
            "Gemini CLI: settings.json (thay <token> bằng mã bí mật; dùng nút Sao chép mã ở trên)"
        }
        Key::McpOrca => {
            "Orca: Settings > MCP servers > Add a server, dán đoạn này (thay <token> bằng mã bí mật; dùng nút Sao chép mã ở trên). Chỉ dán URL thì không kết nối được"
        }
        Key::McpDesktopTitle => "Claude Desktop",
        Key::McpDesktopInstall => "Cài vào Claude Desktop",
        Key::McpDesktopStep1 => {
            "1. Claude Desktop mở ra và hỏi có cài tiện ích Peeper không. Hãy đồng ý."
        }
        Key::McpDesktopStep2 => {
            "2. Khi được hỏi, nhập cổng {port} và dán mã bí mật (dùng nút Sao chép mã ở trên)."
        }
        Key::McpDesktopMissing => {
            "Bản dựng này không có tiện ích Claude Desktop (peeper.mcpb) nằm cạnh peeper.exe."
        }
        Key::McpDesktopOpenFailed => "Không mở được tiện ích. Claude Desktop đã được cài chưa?",
        Key::McpHttpCopyHint => {
            "Mã bí mật phải được giữ kín. Chỉ dán vào ứng dụng AI của bạn. Mã được sao chép sẽ không vào lịch sử hay đồng bộ đám mây, rồi bị xóa sau 30 giây nếu vẫn chưa thay đổi."
        }
        Key::McpHttpCopyFailed => {
            "Không thể sao chép mã một cách an toàn. Hãy kiểm tra quyền truy cập clipboard rồi thử lại."
        }
        Key::McpEcoStopped => {
            "Chế độ tiết kiệm (Eco) đã dừng luồng của camera này vì cửa sổ Peeper không được xem, nên không có ảnh. Hãy tắt chế độ Eco (set_eco_mode) hoặc mở lại cửa sổ rồi thử lại."
        }
        Key::SettingsDecode => "Giải mã",
        Key::SettingsDecodeAuto => "Tự động",
        Key::SettingsDecodeCpu => "CPU",
        Key::SettingsDecodeTooltip => {
            "Tự động dùng GPU nếu được, không thì dùng CPU. GPU luôn thử dùng GPU. CPU không dùng GPU."
        }
        Key::SettingsDecodeGpu => "GPU",
        Key::SettingsDecodeAdapter => "Card đồ họa xử lý video",
        Key::SettingsDecodeAdapterDefault => "Mặc định của hệ thống",
        Key::SettingsDecodeAdapterMissing => "Không tìm thấy GPU đã chọn, đang dùng {name}",
        Key::DecodeNowGpuAll => "Hiện tại: GPU ({adapter}) cho cả {n} camera",
        Key::DecodeNowGpuOne => "Hiện tại: GPU ({adapter}) cho 1 camera",
        Key::DecodeNowMixed => {
            "Hiện tại: GPU ({adapter}) cho {gpu}/{total} camera; {cpu} camera dùng CPU: {reason}"
        }
        Key::DecodeNowCpu => "Hiện tại: CPU ({reason})",
        Key::DecodeNowNone => "Hiện tại: chưa có camera nào đang phát",
        Key::DecodeReasonModeCpu => "Giải mã đang đặt là CPU",
        Key::DecodeReasonEnvOverride => "bị ép bởi CAMDECK_DECODE",
        Key::DecodeReasonNoHardwareGpu => "không tìm thấy GPU phần cứng",
        Key::DecodeReasonSoftwareAdapter => "card đồ họa chỉ chạy bằng phần mềm",
        Key::DecodeReasonUnsupported => "GPU này không hỗ trợ {what}",
        Key::DecodeReasonOpenFailed => "GPU không bắt đầu phát được video",
        Key::DecodeReasonNoFirstFrame => "GPU không ra hình",
        Key::DecodeReasonDeviceLost => "GPU ngừng phản hồi",
        Key::SettingsSharperZoom => "Phóng to sắc nét",
        Key::SettingsSharperZoomAuto => "Tự động",
        Key::SettingsSharperZoomOff => "Tắt",
        Key::SettingsSharperZoomTooltip => {
            "Làm nét hình khi phóng to camera. Tắt dùng hình thường và ít CPU nhất."
        }
        Key::SettingsMuteWhileTalking => "Tắt tiếng trực tiếp khi đàm thoại (giảm tiếng vọng)",
        Key::SettingsMuteWhileTalkingHint => {
            "Tắt: bạn nghe camera trong lúc nói. Bật nếu camera bị vọng lại tiếng của chính nó."
        }
        Key::SettingsLogLevel => "Mức nhật ký",
        Key::SettingsLogDefault => "Mặc định",
        Key::SettingsLogRestartTip => "Áp dụng sau khi khởi động lại.",
        Key::SettingsDataDir => "Thư mục dữ liệu",
        Key::DirRejectedNotAbsolute => "Nhập đường dẫn đầy đủ (vd. E:\\Peeper).",

        // Notification settings
        Key::SettingsNotifications => "Thông báo",
        Key::SettingsNotificationsEnabled => "Bật thông báo hệ thống",
        Key::SettingsNotificationsDnd => "Không làm phiền",
        Key::SettingsNotificationsCameras => "Camera nhận thông báo",
        Key::SettingsNotificationsKinds => "Loại sự kiện",

        // Notification centre & events
        Key::NotificationsTitle => "Thông báo",
        Key::NotificationsBellTooltip => "Thông báo",
        Key::NotificationsMarkAllRead => "Đánh dấu đã đọc",
        Key::NotificationsFilterAllCameras => "Tất cả camera",
        Key::NotificationsFilterAllKinds => "Tất cả sự kiện",
        Key::NotificationsFilterCamera => "Camera",
        Key::NotificationsFilterKind => "Sự kiện",
        Key::NotificationsViewPicture => "Xem ảnh",
        Key::NotificationsViewPlayback => "Xem lại",
        Key::NotificationsPictureError => "Không hiển thị được ảnh.",
        Key::NotificationsPictureLoading => "Đang tải ảnh…",
        Key::NotificationsPrevPicture => "Ảnh trước",
        Key::NotificationsNextPicture => "Ảnh sau",
        Key::NotificationsPlaybackAt => "Xem lại lúc này",
        Key::NotificationsEnlargePicture => "Phóng to ảnh",
        Key::NotificationsPreviewUnavailable => "Không có ảnh xem trước. Bấm để thử mở ảnh.",
        Key::ErrorEventsNotSupported => "Thiết bị không hỗ trợ xem ảnh sự kiện.",
        Key::ErrorDeviceNotFound => "Không tìm thấy thiết bị.",
        Key::EventKindMotion => "Phát hiện chuyển động",
        Key::EventKindPerson => "Phát hiện người",
        Key::EventKindVehicle => "Phát hiện phương tiện",
        Key::EventKindPet => "Phát hiện thú cưng",
        Key::EventKindFace => "Phát hiện khuôn mặt",
        Key::EventKindLineCrossing => "Vượt đường kẻ",
        Key::EventKindIntrusion => "Xâm nhập khu vực",
        Key::EventKindPir => "Cảm biến hồng ngoại",
        Key::EventKindSound => "Phát hiện âm thanh",
        Key::EventKindBabyCry => "Em bé khóc",
        Key::EventKindDoorbell => "Chuông cửa",
        Key::EventKindTamper => "Ống kính bị che",
        Key::EventKindSceneChange => "Cảnh thay đổi",
        Key::EventKindVideoLoss => "Mất hình",
        Key::EventKindDoorContact => "Cảm biến cửa",
        Key::EventKindEmergency => "Khẩn cấp",
        Key::EventKindSmoke => "Khói",
        Key::EventKindGas => "Rò rỉ khí gas",
        Key::EventKindWaterLeak => "Rò rỉ nước",
        Key::EventKindLowBattery => "Pin yếu",
        Key::EventKindStorage => "Lỗi thẻ nhớ",
        Key::EventKindOffline => "Mất kết nối",
        Key::EventKindOnline => "Đã kết nối lại",
        Key::EventKindPrivacy => "Đổi chế độ riêng tư",
        Key::EventKindDefence => "Đổi chế độ bảo vệ",
        Key::EventKindOther => "Cảnh báo",
        Key::EventKindRawCode => "Mã của hãng: {code}",
        Key::CameraGeneric => "Camera",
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
        Key::AddCamScanFailed => {
            "Không quét xong được. Kiểm tra máy tính đang cùng mạng với camera rồi quét lại."
        }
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
        Key::AddCamRtspPort => "Cổng video (RTSP)",
        Key::AddCamOnvifPort => "Cổng điều khiển (ONVIF)",
        Key::AddCamMainPath => "Luồng chính",
        Key::AddCamSubPath => "Luồng phụ",
        Key::AddCamPresetHintEzviz => {
            "Bật phát video qua mạng LAN (RTSP) trong ứng dụng EZVIZ. Mật khẩu là mã xác minh 6 ký tự trên nhãn camera."
        }
        Key::AddCamPresetHintImou => {
            "Mật khẩu là mã an toàn (Safety Code) trên nhãn camera hoặc mật khẩu bạn đã đặt."
        }
        Key::AddCamPresetHintGeneric => {
            "Nhập đường dẫn video (RTSP) theo tài liệu của hãng camera."
        }
        Key::AddCamTest => "Thử",
        Key::AddCamTesting => "Đang thử kết nối…",
        Key::AddCamTestOk => "Kết nối được. {summary}",
        Key::AddCamTestFailed => {
            "Không kết nối được. Kiểm tra địa chỉ, cổng và mật khẩu rồi thử lại."
        }
        Key::AddCamAdd => "Thêm",
        Key::AddCamPasswordSection => "Mật khẩu",
        Key::AddCamNewPasswordHint => "Mật khẩu mới",
        Key::AddCamClearPassword => "Xóa mật khẩu",
        Key::AddCamPasswordSaved => "Đã lưu mật khẩu mới.",
        Key::AddCamPasswordCleared => "Đã xóa mật khẩu đã lưu.",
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
        Key::BridgeAddAccount => "Thêm tài khoản",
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
        Key::ImportLoadFailed => {
            "Không đọc được dữ liệu EZVIZ Studio. Hãy đóng EZVIZ Studio rồi thử lại."
        }
        Key::ImportNotFound => "Không tìm thấy dữ liệu EZVIZ Studio.",
        Key::ImportStudioDirHint => {
            "Để nhập từ thư mục khác, đặt CAMDECK_STUDIO_DIR là thư mục đó rồi khởi động lại Peeper."
        }
        Key::ImportEmpty => "Không có camera nào trong EZVIZ Studio.",
        Key::ImportColName => "Tên",
        Key::ImportColSerial => "Sê-ri",
        Key::ImportColIp => "IP",
        Key::ImportIpLabel => "Địa chỉ IP",
        Key::ImportIpFoundTip => "Tự tìm thấy trên mạng",
        Key::ImportIpInvalid => "IP sai",
        Key::ImportScanning => "Đang quét…",
        Key::ImportScanFailed => {
            "Quét mạng không thành công. Kiểm tra mạng hoặc nhập IP camera thủ công."
        }
        Key::ImportFoundDevices => "Tìm thấy {count} trên mạng",
        Key::Details => "Chi tiết",
        Key::ImportCamerasHeading => "Camera sẽ nhập",
        Key::BridgesAccountsHeading => "Tài khoản",
        Key::BridgesCloudHeading => "Camera đám mây",
        Key::ImportSource => "Nguồn: {path}",
        Key::ImportPrevious => "Đã nhập lúc {at}. Nhập lại sẽ thêm camera mới.",
        Key::ImportLayout => "Bố cục Studio: {cells} ô, {assigned} camera",
        Key::ImportPhotoAccepted => "Thư mục ảnh: {path}",
        Key::ImportPhotoSkipped => "Bỏ qua thư mục ảnh {path} ({reason}).",
        Key::ImportSkipReasonRelative => "đường dẫn chưa đầy đủ",
        Key::ImportActionCount => "Nhập ({count})",
        Key::ImportNeedIpTip => "Cần ít nhất 1 địa chỉ IP.",

        // Start-up and updates (settings), About
        Key::SettingsStartup => "Khởi động và cập nhật",
        Key::SettingsRunOnStartup => "Mở Peeper khi tôi đăng nhập Windows",
        Key::SettingsRunOnStartupFailed => "Không đổi được cài đặt khởi động cùng Windows.",
        Key::SettingsStartMinimized => "Khởi động thu nhỏ vào khay hệ thống",
        Key::SettingsStartMinimizedHint => "Mở ẩn trong khay hệ thống khi Windows khởi động.",
        Key::SettingsCloseToTray => "Nút đóng thu Peeper vào khay hệ thống",
        Key::SettingsCloseToTrayHint => {
            "Ẩn cửa sổ thay vì thoát để nhận diện, lịch hẹn và MCP tiếp tục chạy."
        }
        Key::TrayOpen => "Mở Peeper",
        Key::TrayQuit => "Thoát",
        Key::SettingsAutoUpdates => "Tự động kiểm tra cập nhật",
        Key::SettingsAutoDownload => "Tải bản cập nhật trong nền",
        Key::SettingsAbout => "Giới thiệu Peeper...",
        Key::AboutTitle => "Giới thiệu Peeper",
        Key::AboutVersion => "Phiên bản {version}",
        Key::AboutMadeBy => "Tác giả: Le Thuc Thanh Tu",
        Key::AboutLicense => "Giấy phép: MIT OR Apache-2.0",
        Key::AboutNotices => "Giấy phép bên thứ ba",
        Key::AboutNoticesFailed => "Không mở được THIRD_PARTY_NOTICES.md.",
        Key::UpdateCheck => "Kiểm tra cập nhật",
        Key::UpdateChecking => "Đang kiểm tra cập nhật...",
        Key::UpdateUpToDate => "Peeper đã là bản mới nhất.",
        Key::UpdateNoReleases => "Chưa có bản phát hành nào.",
        Key::UpdateAvailable => "Đã có Peeper {version}.",
        Key::UpdateNotes => "Có gì mới",
        Key::UpdateDownload => "Tải về và cài đặt",
        Key::UpdateDownloading => "Đang tải Peeper {version}...",
        Key::UpdateInstalling => "Đang cài bản cập nhật. Peeper sẽ tự khởi động lại.",
        Key::UpdateReleasePage => "Trang phát hành",
        Key::UpdateBanner => "Đã có Peeper {version}. Mở Cài đặt > Giới thiệu Peeper để cài.",
        Key::UpdateFailed => "Cập nhật thất bại: {reason}",
        Key::UpdateErrOffline => "Không kết nối được GitHub. Kiểm tra kết nối mạng.",
        Key::UpdateErrTls => "Kết nối bảo mật tới GitHub bị lỗi.",
        Key::UpdateErrRateLimited => "GitHub đang giới hạn yêu cầu. Hãy thử lại sau.",
        Key::UpdateErrHttp => "GitHub trả về HTTP {code}.",
        Key::UpdateErrMalformed => "GitHub gửi dữ liệu mà Peeper không hiểu.",
        Key::UpdateErrMissingAssets => "Bản phát hành này chưa có bộ cài.",
        Key::UpdateErrUntrusted => "Bản phát hành trỏ ra ngoài kho mã của Peeper.",
        Key::UpdateErrSize => "Bộ cài tải về có kích thước sai.",
        Key::UpdateErrHash => "Bộ cài tải về không khớp mã kiểm tra nên đã bị xóa.",
        Key::UpdateErrIo => {
            "Không lưu hoặc không mở được bộ cài. Giải phóng dung lượng ổ đĩa rồi thử lại."
        }
        Key::UpdateErrWrongPackage => "Tệp tải về không phải bộ cài Peeper nên đã bị xóa.",
        Key::UpdateErrMissingSignature => {
            "Bản phát hành này không có chữ ký nên không được cài. Hãy tải về từ trang phát hành."
        }
        Key::UpdateErrBadSignature => {
            "Chữ ký của bộ cài không hợp lệ nên bộ cài đã bị xóa và không được cài."
        }
        Key::UpdateErrNoReleaseKey => {
            "Bản này không kiểm tra được chữ ký bản phát hành nên không tự cài cập nhật. Hãy tải bản cập nhật từ trang phát hành."
        }
        Key::UpdateOpenReleasePage => "Mở trang phát hành",
        Key::UpdateTitle => "Cập nhật Peeper",
        Key::UpdateReady => "Peeper {version} đã sẵn sàng để cài",
        Key::UpdateVerified => "Gói cài đặt được kiểm tra chữ ký và SHA-256 trước khi chạy.",
        Key::UpdateInstallRestart => "Cài đặt và khởi động lại",
        Key::UpdateLater => "Để sau",
        Key::UpdateSkip => "Bỏ qua phiên bản này",
        Key::UpdateSubtitle => "Bạn đang dùng {current}. Gói cài đặt {size} MB.",
        Key::UpdateDevBuild => {
            "Đây là bản dành cho nhà phát triển nên không tự cập nhật. Hãy tải bộ cài về."
        }
        Key::UpdateDownloadPage => "Tải về",
        Key::UpdateView => "Xem bản cập nhật",
        Key::UpdateProgress => "{done} / {total} MB",
        Key::UpdateInstalled => "Đã cập nhật lên Peeper {version}.",
        Key::UpdateInstallFailed => {
            "Không cài được bản cập nhật nên Peeper vẫn dùng bản cũ. Hãy thử lại sau. Nhật ký: {log}"
        }
        Key::UpdateInstallNotStarted => "Trình cài bản cập nhật không chạy được. Nhật ký: {log}",
        Key::UpdateInstallStillRunning => {
            "Peeper đóng quá lâu nên bản cập nhật chưa được cài. Hãy thử lại."
        }
        Key::UpdateInstalledRestart => {
            "Đã cập nhật lên Peeper {version}. Hãy khởi động lại Windows để hoàn tất."
        }
        Key::UpdateInstallFolderBusy => {
            "Một chương trình phụ của Peeper chưa đóng nên bản cập nhật chưa được cài. Hãy thử lại."
        }
        Key::UpdateInstallUnverified => {
            "Tệp cập nhật đã bị thay đổi sau khi tải nên không được cài. Nhật ký: {log}"
        }

        // Detection area
        Key::AreaGroup => "Vùng phát hiện",
        Key::AreaShow => "Hiện vùng phát hiện",
        Key::AreaShowTip => "Vẽ các ô camera theo dõi lên hình.",
        Key::AreaEdit => "Sửa vùng phát hiện…",
        Key::AreaReadOnlyHint => "Camera này chỉ cho Peeper đọc vùng phát hiện.",
        Key::AreaHelp => {
            "Kéo trên hình để đánh dấu hoặc bỏ đánh dấu ô. Chỉ ô được đánh dấu mới báo động."
        }
        Key::AreaHumanZone => "Vùng này dùng cho phát hiện người.",
        Key::AreaCells => "Đã đánh dấu {on} / {total} ô",
        Key::AreaGridName => "Lưới vùng phát hiện",
        Key::AreaGridCell => "Hàng {row}, cột {col}",
        Key::AreaHelpKeys => {
            "Bằng bàn phím: Tab tới hình, phím mũi tên di chuyển giữa các ô, Space đánh dấu hoặc bỏ đánh dấu ô, A đánh dấu tất cả."
        }
        Key::AreaSelectAll => "Chọn tất cả",
        Key::AreaClear => "Xóa hết",
        Key::AreaLoading => "Đang đọc vùng từ camera…",
        Key::AreaSaving => "Đang lưu vào camera…",
        Key::AreaSaved => "Đã lưu vào camera.",
        Key::AreaReadFailed => "Không đọc được vùng phát hiện. {error}",
        Key::AreaSaveFailed => "Không lưu được vùng phát hiện. {error} Camera giữ vùng cũ.",
        Key::AreaIssueNoGrid => "Câu trả lời của đám mây không có lưới vùng.",
        Key::AreaIssueGridSize => "Đám mây báo kích thước lưới không hợp lệ.",
        Key::AreaIssueNotMasks => "Dữ liệu vùng ở dạng Peeper chưa hiểu được.",
        Key::AreaIssueMaskCount => "Số hàng của vùng không khớp với chiều cao lưới.",
        Key::AreaIssueMaskTooWide => "Một hàng của vùng rộng hơn lưới.",
        Key::AreaEmptyWarn => "Chưa đánh dấu ô nào: camera sẽ không báo động khi có chuyển động.",
        Key::AreaNoPicture => "Chưa có hình: lưới hiện trên nền trống.",
        Key::AreaTarget => "Vùng cho",
        Key::AreaTargetCamera => "Camera (mọi góc nhìn)",
        Key::AreaPresetHelp => {
            "Lưu trong Peeper: phát hiện cục bộ chỉ xét các ô này khi camera ở vị trí này."
        }
        Key::AreaMoveToPreset => "Xoay tới vị trí",
        Key::AreaMoveToPresetTip => "Xoay camera tới vị trí này để lưới khớp với hình.",
        Key::AreaTrackingNote => {
            "Đang bật tự theo dõi: camera tự xoay nên vùng theo vị trí bị tắt, dùng vùng của camera."
        }
        Key::AreaPresetSaved => "Đã lưu cho vị trí này.",
        Key::AreaPresetEmptyWarn => "Chưa đánh dấu ô nào: phát hiện cục bộ bỏ qua vị trí này.",
        Key::AreaPresetSync => "Đặt luôn vùng của camera",
        Key::AreaPresetSyncTip => {
            "Mỗi lần xoay tới một vị trí, Peeper ghi vùng của vị trí đó vào camera để cảnh báo của chính camera cũng theo vùng này. Vùng được ghi ngay khi camera tới nơi; cùng một vùng không ghi lại trong vòng 30 giây."
        }
        Key::AreaPresetSyncTitle => "Vùng theo vị trí",
        Key::AreaPresetSyncFailed => {
            "Không đặt được vùng của camera cho vị trí đặt sẵn này. {error}"
        }

        // Preset schedules
        Key::PresetScheduleTitle => "Lịch vị trí",
        Key::PresetScheduleEnable => "Bật lịch cho camera này",
        Key::PresetScheduleHint => "Chạy khi Peeper đang mở, theo giờ địa phương trên máy.",
        Key::PresetScheduleEmpty => "Chưa có lịch vị trí nào.",
        Key::PresetScheduleAdd => "Thêm lịch",
        Key::PresetScheduleTime => "Giờ",
        Key::PresetSchedulePreset => "Vị trí",
        Key::PresetScheduleDays => "Ngày",
        Key::PresetScheduleRemove => "Xóa lịch",
        Key::PresetScheduleInvalidTime => "Dùng định dạng 24 giờ HH:MM (vd. 07:00).",
        Key::PresetScheduleNoDays => "Chọn ít nhất một ngày.",
        Key::PresetScheduleInvalidPreset => "Hãy chọn một vị trí trong danh sách.",
        Key::PresetScheduleMissingPreset => "Vị trí đã bị xóa",
        Key::PresetScheduleMissingPresetHint => {
            "Camera không còn vị trí này. Hãy chọn vị trí khác."
        }
        Key::PresetScheduleRowEnabled => "Chạy lịch này",
        Key::PresetScheduleFailed => {
            "Vị trí đặt sẵn #{preset} lúc {time} chưa chuyển được. {error}"
        }
        Key::PresetScheduleCameras => "Camera",
        Key::PresetScheduleCountNone => "Chưa có lịch",
        Key::PresetScheduleCountOne => "1 lịch",
        Key::PresetScheduleCountMany => "{n} lịch",
        Key::PresetScheduleNextRun => "Lần chạy kế tiếp: {when}, về {preset}",
        Key::PresetScheduleNextNone => "Chưa có lần chạy nào",
        Key::PresetScheduleToday => "{time} hôm nay",
        Key::PresetScheduleTomorrow => "{time} ngày mai",
        Key::PresetScheduleOnDay => "{time} vào {day}",
        Key::PresetScheduleHoldHint => {
            "Nếu bạn tự xoay camera, camera giữ nguyên vị trí đó đến lần đổi tiếp theo của lịch."
        }
        Key::PresetScheduleRunNow => "Chạy thử",
        Key::PresetScheduleShadowed => {
            "Trùng với một lịch bên dưới vào {days}. Lịch bên dưới sẽ chạy thay."
        }
        Key::PresetScheduleSaveBlocked => "Chưa lưu được. {reason}",
        Key::PresetScheduleEveryDay => "mỗi ngày",
        Key::PresetScheduleDayRange => "{from} đến {to}",
        Key::PresetScheduleStripLabel => "Vị trí trong ngày",
        Key::PresetScheduleUnsavedKept => "Sửa các dòng được đánh dấu trước khi đổi camera.",
        Key::WeekdayMon => "T2",
        Key::WeekdayTue => "T3",
        Key::WeekdayWed => "T4",
        Key::WeekdayThu => "T5",
        Key::WeekdayFri => "T6",
        Key::WeekdaySat => "T7",
        Key::WeekdaySun => "CN",
        Key::WeekdayMonFull => "Thứ Hai",
        Key::WeekdayTueFull => "Thứ Ba",
        Key::WeekdayWedFull => "Thứ Tư",
        Key::WeekdayThuFull => "Thứ Năm",
        Key::WeekdayFriFull => "Thứ Sáu",
        Key::WeekdaySatFull => "Thứ Bảy",
        Key::WeekdaySunFull => "Chủ Nhật",
        Key::RailGrid => "Lưới camera",
        Key::RailSchedule => "Lịch vị trí đặt sẵn của camera",
        Key::ListSearchHint => "Tìm camera",
        Key::ListNoMatch => "Không có camera nào khớp",
        Key::ListWatching => "Đang xem {live}/{total}",
        Key::StateLive => "Trực tiếp",
        Key::StateWaking => "Đang đánh thức",
        Key::StateAlarm => "Báo động",
        Key::StateFailed => "Lỗi kết nối",
        Key::ContentTitle => "Tất cả camera",
        Key::ContentGridSummary => "Lưới {n}×{n}",
        Key::ListTitle => "Nhà bạn",
        Key::HeaderEcoOn => "Chế độ tiết kiệm đang bật. Bấm để tắt (Ctrl+E)",
        Key::HeaderEcoOff => "Chế độ tiết kiệm đang tắt. Bấm để bật (Ctrl+E)",
        Key::HeaderRefresh => "Kết nối lại các camera chưa phát trên trang này",
        Key::HeaderRefreshNone => "Mọi camera trên trang này đang phát",
        Key::HeaderFullscreen => "Toàn màn hình camera đang chọn",
        Key::GroupDialogTitle => "Nhóm camera",
        Key::GroupHint => "Ví dụ: Trong nhà",
        Key::GroupPick => "Chọn nhóm có sẵn",
        Key::GroupNote => "Để trống để bỏ nhóm.",
        Key::ListSetGroup => "Đặt nhóm…",
        Key::ListMoveToArea => "Chuyển sang khu vực",
        Key::ListRemoveFromArea => "Gỡ khỏi khu vực",
        Key::ListGroupA11yOne => "Nhóm {name}, 1 camera, {state}",
        Key::ListGroupA11y => "Nhóm {name}, {n} camera, {state}",
        Key::ListGroupOpen => "đang mở",
        Key::ListGroupClosed => "đang thu gọn",
        Key::SideLinkConnected => "Đã kết nối",
        Key::SideLinkConnecting => "Đang kết nối",
        Key::SideLinkError => "Lỗi",
        Key::SideLinkSignedOut => "Chưa đăng nhập",
        Key::SideLinkDisabled => "Đã tắt do lỗi liên tiếp",
        Key::SideLinkNotInstalled => "Chưa cài đặt",
        Key::SideLinkIdle => "Không phát",
        Key::SideLanName => "Mạng nhà (LAN)",
        Key::SideBridgeCameras => "{n} camera",
        Key::SideBridgeCamerasOne => "1 camera",
        Key::SideBridgeReconnect => "Kết nối lại",
        Key::SideBridgeOpenSettings => "Mở cài đặt",
        Key::SideBridgesA11y => "{name}, {status}, {cameras}",
        Key::SideBridgesMore => "+{n}",
        Key::SideBridgesMoreA11y => "Thêm {n} cầu nối",
        Key::SideBridgeAlerts => "{n} cảnh báo chưa đọc",
        Key::SideBridgeAlertsOne => "1 cảnh báo chưa đọc",
        Key::SideBridgeSignOutConfirm => "Có, đăng xuất khỏi {name}",
        Key::SideAllCameras => "Tất cả camera",
        Key::SideFilterShowing => "Đang xem {name}",
        Key::SideFilterClear => "Xem tất cả",
        Key::ListViewList => "Dạng danh sách",
        Key::ListViewCards => "Dạng thẻ",
        Key::FsBack => "Về lưới",
        Key::FsExit => "Thoát toàn màn hình (Esc)",
        Key::FsTalk => "Giữ để nói",
        Key::FsSchedule => "Lịch vị trí đặt sẵn",
        Key::FsOthers => "Camera khác",
        Key::StateAttempt => "Lần thử {n}",
        Key::PbHeaderTitle => "Phát lại · {name}",
        Key::PbHeaderClose => "Đóng (Esc)",
        Key::PbSourceGroup => "Nguồn ghi hình",
        Key::PbSourceSd => "Thẻ nhớ",
        Key::PbSourceCloud => "Đám mây",
        Key::PbSourceMissing => "Nguồn này không có bản ghi",
        Key::PbSourceNoCard => "Không có thẻ SD",
        Key::SourceLan => "LAN",
        Key::SourceCloud => "Đám mây",
        Key::RecBadge => "Đang ghi",
        // Hearth panels & dialogs
        Key::NotifFilterAll => "Tất cả",
        Key::NotifFilterPeople => "Người",
        Key::NotifFilterMotion => "Chuyển động",
        Key::NotifFilterSystem => "Hệ thống",
        Key::NotifDayToday => "Hôm nay",
        Key::NotifDayYesterday => "Hôm qua",
        Key::NotifSavePicture => "Lưu ảnh",
        Key::NotifOpenSchedule => "Mở lịch",
        Key::NotifReconnect => "Kết nối lại",
        Key::NotifCloseLightbox => "Đóng (Esc)",
        Key::SettingsAccentPreviewSelected => "Đã chọn",
        Key::SettingsAccentPreviewNote => "Xem trước: nút chính, ô đang chọn, công tắc",
        Key::SettingsAccentShortBlue => "Xanh Peeper",
        Key::SettingsAccentShortWindows => "Windows",
        Key::SettingsDetectPrivacy => "Hình ảnh được xử lý ngay trên máy này và không gửi đi đâu.",
        Key::SettingsStartupRunHint => "Tự mở khi bạn đăng nhập Windows.",
        Key::SettingsStartupGroup => "Khởi động",
        Key::SettingsUpdatesGroup => "Cập nhật",
        Key::SettingsCurrentVersion => "Phiên bản hiện tại {version}.",
        Key::SettingsNotificationsEnabledHint => "Hiện kèm ảnh chụp khi có sự kiện.",
        Key::SettingsNotificationsDndHint => "Chỉ ghi sự kiện, không bật thông báo.",
        Key::NotifyStartupSummary => "{n} sự kiện khi Peeper đang đóng",
        Key::SettingsNotificationsGeneral => "Chung",
        Key::SettingsNotificationsAtStartup => "Khi khởi động",
        Key::SettingsNotificationsAtStartupHint => "Cho các sự kiện xảy ra khi Peeper đang đóng.",
        Key::SettingsNotificationsAtStartupSummary => "Tóm tắt",
        Key::SettingsNotificationsAtStartupNothing => "Không hiện",
        Key::SettingsNotificationsKindsHint => {
            "Chọn sự kiện nào sẽ thông báo. Áp dụng cho mọi camera."
        }
        Key::SettingsNotificationsGroupPeople => "Người và chuyển động",
        Key::SettingsNotificationsGroupSound => "Âm thanh và cửa",
        Key::SettingsNotificationsGroupSafety => "An toàn",
        Key::SettingsNotificationsGroupSystem => "Camera và hệ thống",
        Key::SettingsNotificationsCamerasHint => {
            "Tắt một camera để không nhận thông báo từ nó. Các loại sự kiện ở trên áp dụng cho camera còn bật."
        }
        Key::EventDescMotion => "Có vật chuyển động trong khung hình.",
        Key::EventDescPerson => "Phát hiện có người.",
        Key::EventDescVehicle => "Phát hiện ô tô, xe máy hoặc phương tiện khác.",
        Key::EventDescPet => "Phát hiện thú cưng.",
        Key::EventDescFace => "Phát hiện khuôn mặt.",
        Key::EventDescLineCrossing => "Có vật đi qua vạch bạn đã vẽ.",
        Key::EventDescIntrusion => "Có vật đi vào vùng được canh.",
        Key::EventDescPir => "Cảm biến thân nhiệt báo động.",
        Key::EventDescSound => "Phát hiện âm thanh lớn.",
        Key::EventDescBabyCry => "Phát hiện tiếng em bé khóc.",
        Key::EventDescDoorbell => "Có người bấm chuông cửa.",
        Key::EventDescDoorContact => "Cảm biến cửa hoặc cửa sổ bị mở.",
        Key::EventDescEmergency => "Có người bấm nút khẩn cấp.",
        Key::EventDescSmoke => "Báo khói kêu.",
        Key::EventDescGas => "Phát hiện rò rỉ khí gas.",
        Key::EventDescWaterLeak => "Phát hiện rò rỉ nước.",
        Key::EventDescTamper => "Ống kính bị che hoặc bị xoay.",
        Key::EventDescSceneChange => "Khung hình thay đổi đột ngột.",
        Key::EventDescVideoLoss => "Camera ngừng gửi hình.",
        Key::EventDescLowBattery => "Pin camera yếu.",
        Key::EventDescStorage => "Thẻ nhớ gặp sự cố.",
        Key::EventDescOffline => "Camera mất kết nối.",
        Key::EventDescOnline => "Camera kết nối lại.",
        Key::EventDescPrivacy => "Chế độ riêng tư được bật hoặc tắt.",
        Key::EventDescDefence => "Chế độ canh gác được bật hoặc tắt.",
        Key::EventDescOther => "Mọi cảnh báo khác từ camera.",
        Key::SettingsGamepadConnected => "Đã kết nối",
        Key::SettingsGamepadMapLeftStick => "Cần trái",
        Key::SettingsGamepadMapPanTilt => "Xoay camera",
        Key::SettingsGamepadMapTriggers => "LT / RT",
        Key::SettingsGamepadMapZoom => "Zoom ra / vào",
        Key::SettingsGamepadMapDpad => "Nút chéo",
        Key::SettingsGamepadMapSelectCam => "Chọn camera",
        Key::SettingsAdvancedBridges => "Cầu nối",
        Key::SettingsAdvancedBridgesHint => "Quản lý tài khoản đám mây EZVIZ, Imou và cầu nối.",
        Key::SettingsAdvancedManage => "Quản lý",
        Key::AddCamStepChoose => "Chọn cách thêm",
        Key::AddCamStepConnect => "Kết nối",
        Key::AddCamStepFinish => "Hoàn tất",
        Key::AddCamStepOf => "Bước {step} trên 3",
        Key::AddCamLead => {
            "Camera LAN không cần tài khoản. Cầu nối của hãng dùng đám mây của hãng."
        }
        Key::AddCamMethodScan => "Tìm trong mạng nhà",
        Key::AddCamMethodScanDesc => "Tự tìm camera đang bật trong cùng Wi-Fi.",
        Key::AddCamMethodManual => "Nhập thủ công",
        Key::AddCamMethodManualDesc => "Điền địa chỉ IP của camera hoặc đường dẫn video (RTSP).",
        Key::AddCamMethodBridge => "Qua cầu nối hãng",
        Key::AddCamMethodBridgeDesc => "EZVIZ, Imou và các camera chỉ dùng đám mây.",
        Key::AddCamMethodImport => "Nhập từ EZVIZ Studio",
        Key::AddCamMethodImportDesc => "Từ hồ sơ EZVIZ Studio trên máy.",
        Key::AddCamRecommended => "Nên dùng",
        Key::AddCamFoundCount => "Tìm thấy {n} camera",
        Key::AddCamFoundPickHint => "Chọn camera bạn muốn thêm",
        Key::AddCamContinue => "Tiếp tục",
        Key::AddCamBack => "Quay lại",
        Key::AddCamFinishAdd => "Thêm camera",
        Key::AddCamConnectedTitle => "Kết nối thành công",
        Key::AddCamReadyTitle => "Sẵn sàng thêm camera",
        Key::AddCamReadyDesc => "Đặt tên hiển thị rồi bấm Thêm camera để đưa lên lưới.",
        Key::AddCamManageExisting => "Quản lý camera LAN đã lưu ({n})",
        Key::AddCamShowPassword => "Hiện mật khẩu",
        Key::AboutTagline => "Xem camera trong nhà bạn. Nhẹ, riêng tư, chạy ngay trên máy.",
        Key::AboutUpToDateChip => "Mới nhất",
        Key::AboutBuiltWith => "Xây dựng với",
        Key::AboutFooterPrivacy => "© 2026 Peeper. Mọi hình ảnh ở lại trên máy của bạn.",
        Key::AboutLicenseShort => "Giấy phép",
        Key::AboutCopyVersionInfo => "Sao chép thông tin phiên bản",
        Key::AboutSectionProject => "Dự án",
        Key::AboutSectionLegal => "Chính sách và giấy phép",
        Key::AboutRepository => "Kho mã nguồn",
        Key::AboutDocumentation => "Tài liệu",
        Key::AboutReleaseNotes => "Ghi chú phát hành",
        Key::AboutReportBug => "Báo lỗi",
        Key::AboutRequestFeature => "Đề xuất tính năng",
        Key::AboutSecurityPolicy => "Chính sách bảo mật",
        Key::AboutPrivacy => "Quyền riêng tư",
        Key::SettingsAreas => "Khu vực",
        Key::AreasIntro => {
            "Gom camera theo vị trí, ví dụ Sân vườn hay Cổng trước. Mỗi camera thuộc tối đa một khu vực, và camera LAN liên kết với đám mây được tính là một."
        }
        Key::AreasNewLabel => "Khu vực mới",
        Key::AreasNewPlaceholder => "Ví dụ: Sân vườn, Cổng trước",
        Key::AreasCreate => "Tạo",
        Key::AreasCreateEmptyTip => "Hãy nhập tên khu vực trước",
        Key::AreasNameDuplicate => "Đã có khu vực trùng tên này.",
        Key::AreasNameEmpty => "Hãy nhập tên khu vực.",
        Key::AreasSuggestionsTitle => "Khu vực gợi ý",
        Key::AreasSuggestionsHint => {
            "Gợi ý từ tên camera, nhóm đã lưu, mạng nội bộ hoặc tài khoản. Không tự áp dụng cho đến khi bạn chấp nhận."
        }
        Key::AreasAccept => "Chấp nhận",
        Key::AreasIgnore => "Bỏ qua",
        Key::AreasAcceptA11y => "Chấp nhận gợi ý: {name}",
        Key::AreasIgnoreA11y => "Bỏ qua gợi ý: {name}",
        Key::AreasListTitle => "Các khu vực của bạn",
        Key::AreasEmpty => {
            "Chưa có khu vực nào. Tạo khu vực ở trên hoặc chấp nhận gợi ý để gom camera."
        }
        Key::AreasNoCamerasYet => "Hãy thêm camera trước, rồi gom chúng vào các khu vực tại đây.",
        Key::AreasAreaEmpty => "Chưa có camera nào trong khu vực này.",
        Key::AreasCameraCountZero => "0 camera",
        Key::AreasCameraCountOne => "1 camera",
        Key::AreasCameraCountMany => "{n} camera",
        Key::AreasAssignA11y => "Gán camera: {name}",
        Key::AreasRenameA11y => "Đổi tên khu vực: {name}",
        Key::AreasDeleteA11y => "Xóa khu vực: {name}",
        Key::AreasDeleteAsk => {
            "Xóa \"{name}\"? Các camera bên trong vẫn ở lại Peeper ở mục chưa gán."
        }
        Key::AreasDeleteConfirm => "Xóa",
        Key::AreasAssignTitle => "Thêm camera vào {name}",
        Key::AreasAssignDone => "Xong",
        Key::AreasAssignAllIn => "Mọi camera đều đã nằm trong khu vực này.",
        Key::AreasAssignAdd => "Thêm",
        Key::AreasAssignMoveHere => "Chuyển",
        Key::AreasAssignAddA11y => "Thêm {camera} vào {area}",
        Key::AreasAssignMoveA11y => "Chuyển {camera} sang {area}",
        Key::AreasInOther => "Đang ở {area}",
        Key::AreasUnassignedLabel => "Chưa gán",
        Key::AreasUnassignedTitle => "Camera chưa gán khu vực",
        Key::AreasMoveUpA11y => "Đưa {camera} lên trong {area}",
        Key::AreasMoveDownA11y => "Đưa {camera} xuống trong {area}",
        Key::AreasRemoveCamA11y => "Gỡ {camera} khỏi {area}",
        Key::AreasSuggestReasonGroup => "Từ nhóm đã lưu",
        Key::AreasSuggestReasonName => "Từ tên camera",
        Key::AreasSuggestReasonNetwork => "Cùng mạng nội bộ",
        Key::AreasSuggestReasonAccount => "Cùng tài khoản",
        Key::AreasOpenMap => "Mở sơ đồ 2D",
        Key::AreasOpenMapHint => {
            "Sắp xếp khu vực và camera trên sơ đồ 2D. Bấm vào camera để mở xem."
        }
        Key::MapTitle => "Sơ đồ khu vực",
        Key::MapSummary => "{areas} · {cameras}",
        Key::MapAreaCountOne => "1 khu vực",
        Key::MapAreaCountMany => "{n} khu vực",
        Key::MapBackToGrid => "Về lưới camera",
        Key::MapManageAreas => "Quản lý khu vực",
        Key::MapAutoArrange => "Tự sắp xếp",
        Key::MapAutoArrangeTip => "Đặt lại các vị trí đã lưu về bố cục tự động",
        Key::MapNewArea => "Khu vực mới",
        Key::MapUnassignedBand => "Chưa gán khu vực",
        Key::MapEmptyCameras => "Hãy thêm camera để đặt lên sơ đồ 2D.",
        Key::MapEmptyAreasTitle => "Chưa có khu vực nào",
        Key::MapEmptyAreasDesc => {
            "Khu vực nhóm camera theo vị trí — như Sân vườn hay Cổng trước — để bạn sắp xếp trên sơ đồ 2D này và mở xem chỉ với một lần bấm."
        }
        Key::MapEmptyAreasSuggestHint => {
            "Tạo khu vực mới bên dưới hoặc chấp nhận một gợi ý phía trên. Không có thay đổi nào được tự động áp dụng."
        }
        Key::MapEmptyCreateArea => "Tạo khu vực",
        Key::MapAreaA11y => "Khu vực: {name}, {count}",
        Key::MapAreaDesc => {
            "Enter hoặc F2 để đổi tên, phím mũi tên để di chuyển, Shift cộng mũi tên để đổi kích thước."
        }
        Key::MapResizeA11y => "Đổi kích thước khu vực: {name}",
        Key::MapResizeDesc => {
            "Phím mũi tên hoặc kéo để đổi kích thước; Enter hoặc Space để mở rộng."
        }
        Key::MapCameraInAreaA11y => "{camera}, {state}, thuộc {area}",
        Key::MapCameraUnassignedA11y => "{camera}, {state}, chưa gán khu vực",
        Key::MapCameraDesc => "Bấm Enter để mở, dùng phím mũi tên để di chuyển.",
        Key::MapDropInArea => "Thả vào {area}",
        Key::MapDropUnassigned => "Thả ngoài khu vực (chưa gán)",
        Key::MapStatusMovedCamIn => "Đã chuyển {camera} sang {area}",
        Key::MapStatusMovedCamOut => "Đã gỡ {camera} khỏi khu vực",
        Key::MapStatusMovedArea => "Đã di chuyển khu vực {area}",
        Key::MapStatusResizedArea => "Đã đổi kích thước khu vực {area}",
        Key::MapStatusRenamedArea => "Đã đổi tên khu vực thành {area}",
        Key::SidebarAreaMap => "Sơ đồ khu vực",
        Key::SyncAccount => "Tài khoản Peeper",
        Key::SyncAccountHint => {
            "Tuỳ chọn. Đăng nhập bằng Google để kết nối máy này với tài khoản Peeper."
        }
        Key::SyncLocalMode => "Chế độ trên máy",
        Key::SyncLocalModeHint => "Dữ liệu của bạn ở lại trên thiết bị này. Không cần tài khoản.",
        Key::SyncSignOutAsk => {
            "Đăng xuất tài khoản Peeper khỏi máy này? Camera, bố cục và cài đặt vẫn ở lại trên máy."
        }
        Key::SyncForgetData => "Đồng thời xóa dữ liệu đồng bộ trên thiết bị này",
        Key::SyncForgetDataHint => {
            "Ngắt đồng bộ trên máy này và xóa khóa đồng bộ của máy. Để kết nối lại, bạn cần thiết bị khác duyệt hoặc mã khôi phục."
        }
        Key::SyncForgetLocal => "Xóa dữ liệu đồng bộ trên thiết bị này",
        Key::SyncForgetLocalAsk => {
            "Ngắt đồng bộ trên máy này? Khóa đồng bộ và mã thiết bị của máy sẽ bị xóa. Camera và cài đặt vẫn giữ nguyên. Không gửi gì đi."
        }
        Key::SyncForgetLocalButton => "Xóa",
        Key::SyncSignInGoogle => "Đăng nhập bằng Google",
        Key::SyncSignInBrowserHint => {
            "Mở trình duyệt của bạn. Peeper không bao giờ thấy mật khẩu Google của bạn."
        }
        Key::SyncWaitingForBrowser => "Hoàn tất đăng nhập trong trình duyệt rồi quay lại đây.",
        Key::SyncCancelSignIn => "Huỷ đăng nhập",
        Key::SyncSignOut => "Đăng xuất",
        Key::SyncNow => "Đồng bộ ngay",
        Key::SyncRetry => "Thử lại",
        Key::SyncStatusUnavailable => "Chưa có đăng nhập",
        Key::SyncStatusSignedOut => "Chế độ trên máy",
        Key::SyncStatusSigningIn => "Đang đăng nhập…",
        Key::SyncStatusSyncing => "Đang đồng bộ…",
        Key::SyncStatusUpToDate => "Đã cập nhật",
        Key::SyncStatusOffline => "Đang ngoại tuyến. Peeper sẽ tự thử lại.",
        Key::SyncStatusFailed => "Đồng bộ lỗi",
        Key::SyncSignedInAs => "Đã đăng nhập: {email}",
        Key::SyncErrorBadCredentials => "Đăng nhập bị từ chối hoặc đã hết hạn. Hãy đăng nhập lại.",
        Key::SyncErrorCancelled => "Đã huỷ đăng nhập.",
        Key::SyncErrorNetwork => {
            "Peeper không kết nối được dịch vụ đồng bộ. Kiểm tra mạng rồi thử lại."
        }
        Key::SyncErrorKey => "Không mở khoá được dữ liệu đồng bộ trên máy này.",
        Key::SyncErrorUnavailable => "Phiên bản này chưa có đăng nhập.",
        Key::SyncPreviewTitle => "Đang lưu trong tài khoản",
        Key::SyncPreviewCounts => {
            "Camera: {cameras} · Tài khoản đám mây: {accounts} · Cài đặt: {preferences}"
        }
        Key::SyncIndicatorTip => "Đồng bộ: {status}",
        Key::SyncStatusNeedsKey => "Cần bạn xác nhận",
        Key::SyncErrorBadRecoveryCode => "Mã khôi phục chưa đúng. Kiểm tra rồi thử lại.",
        Key::SyncErrorLastDevice => {
            "Đây là thiết bị duy nhất của tài khoản nên không gỡ được. Hãy đăng xuất."
        }
        Key::SyncErrorStorageFull => {
            "Bộ nhớ đồng bộ đã đầy. Xóa các camera không dùng nữa rồi thử lại."
        }
        Key::SyncErrorRefused => {
            "Dịch vụ đồng bộ từ chối thay đổi này. Hãy cập nhật Peeper rồi thử lại."
        }
        Key::SyncErrorClock => "Đồng hồ của máy có vẻ sai. Chỉnh ngày giờ rồi thử lại.",
        Key::SyncErrorDisk => {
            "Peeper không lưu được trạng thái đồng bộ trên máy này. Kiểm tra dung lượng đĩa rồi thử lại."
        }
        Key::SyncLastSynced => "Đồng bộ lần cuối: {time}",
        Key::SyncConflictNotice => {
            "{n} thay đổi được sửa cùng lúc trên hai thiết bị; Peeper giữ bản mới nhất."
        }
        Key::SyncSkippedNotice => {
            "{n} mục đồng bộ không dùng được trên máy này. Hãy cập nhật Peeper trên mọi thiết bị."
        }
        Key::SyncRecoveryTitle => "Mã khôi phục của bạn",
        Key::SyncRecoveryHint => {
            "Hãy ghi lại hoặc lưu vào trình quản lý mật khẩu. Mã chỉ hiện lần này. Bạn cần mã này để đồng bộ lại nếu mất hết thiết bị."
        }
        Key::SyncRecoveryCopy => "Sao chép",
        Key::SyncRecoveryCopyFailed => "Không sao chép mã an toàn được. Hãy ghi mã ra giấy.",
        Key::SyncRecoverySaved => "Tôi đã lưu",
        Key::SyncRecoveryReplaced => {
            "Mã khôi phục cũ không còn dùng được. Hãy hủy bản giấy và xóa mọi bản đã lưu của mã cũ."
        }
        Key::SyncApprovalTitle => "Duyệt máy này trên thiết bị khác",
        Key::SyncApprovalHint => {
            "Trên thiết bị đã đăng nhập, mở Cài đặt > Tài khoản & cầu nối rồi duyệt yêu cầu có mã này."
        }
        Key::SyncApprovalCode => "Mã: {code}",
        Key::SyncApprovalCheck => "Kiểm tra lại",
        Key::SyncApprovalWaiting => {
            "Đang chờ thiết bị kia thấy yêu cầu này. Mở Cài đặt > Tài khoản & cầu nối trên thiết bị đó, rồi bấm Kiểm tra lại ở đây để lấy mã."
        }
        Key::SyncCodesMatch => "Mã khớp",
        Key::SyncCodesMatchHint => {
            "Kiểm tra thiết bị kia hiện đúng mã này, rồi bấm Mã khớp. Nếu thiết bị kia không hiện mã nào hoặc hiện mã khác, đừng bấm nút này."
        }
        Key::SyncCodesConfirmed => {
            "Đã xác nhận mã. Duyệt máy này trên thiết bị kia, rồi bấm Kiểm tra lại."
        }
        Key::SyncDevicesRemoved => {
            "Thiết bị đã thay đổi: đã gỡ {names}. Nếu không phải bạn làm, hãy kiểm tra các thiết bị khác."
        }
        Key::SyncDevicesAdded => "Thiết bị đã thay đổi: đã thêm {names}.",
        Key::SyncNoticeSeen => "Đã hiểu",
        Key::SyncRecoverTitle => "Không còn thiết bị nào khác? Dùng mã khôi phục",
        Key::SyncRecoverField => "Mã khôi phục",
        Key::SyncRecoverButton => "Mở khoá",
        Key::SyncPendingTitle => "{name} muốn đồng bộ",
        Key::SyncPendingHint => "Chỉ duyệt khi thiết bị đó hiện mã {code}.",
        Key::SyncPendingWaiting => {
            "Đang chờ thiết bị đó hiện mã. Bấm Kiểm tra lại trên thiết bị đó, rồi bấm Kiểm tra lại ở đây."
        }
        Key::SyncApprove => "Duyệt",
        Key::SyncDeny => "Từ chối",
        Key::SyncDevicesTitle => "Thiết bị đang đồng bộ",
        Key::SyncDevicesHint => {
            "Mật khẩu camera và mã xác minh không được đồng bộ. Hãy nhập lại trên từng thiết bị."
        }
        Key::SyncThisDevice => "{name} (máy này)",
        Key::SyncRemoveDevice => "Gỡ",
        Key::SyncRemoveAsk => {
            "Gỡ {name}? Thiết bị đó sẽ ngừng đồng bộ và phải được duyệt lại nếu muốn dùng tiếp. Bạn sẽ nhận mã khôi phục mới, mã cũ không dùng được nữa."
        }
        Key::SyncRegenerate => "Tạo mã khôi phục mới",
        Key::SyncRegenerateHint => "Mất mã khôi phục? Tạo mã mới. Mã cũ sẽ không dùng được nữa.",
        Key::SyncRegenerateAsk => "Tạo mã khôi phục mới? Mã cũ sẽ không dùng được nữa.",
        Key::SyncRegenerateConfirm => "Tạo mã mới",
        // --- lane 2: ptz ---
        Key::PtzPresetDeleteAsk => {
            "Xóa {preset}? Lịch vị trí đặt sẵn đưa camera tới vị trí này lúc:"
        }
        Key::PtzPresetDeleteYes => "Xóa vị trí",
        Key::PresetScheduleSave => "Lưu lịch",
        Key::PresetScheduleDiscard => "Bỏ thay đổi",
        Key::PtzSavePositionConfirm => "Lưu vị trí",
        Key::PtzSavePositionCancel => "Không lưu",
        Key::PtzRenameConfirm => "Lưu tên",
        Key::PtzFailedUnreachable => {
            "{camera} không nhận được lệnh xoay. Kiểm tra camera đã bật và cùng mạng chưa, rồi thử lại."
        }
        Key::PtzFailedAuth => {
            "{camera} không chấp nhận lệnh xoay. Kiểm tra mật khẩu camera trong phần cài đặt của nó."
        }
        Key::PtzFailedRefused => {
            "{camera} từ chối lệnh xoay. Có thể camera không hỗ trợ lệnh này. Hãy thử lệnh khác."
        }
        Key::PtzFailedOther => {
            "Lệnh xoay trên {camera} không thành công. Hãy thử lại sau giây lát."
        }
        Key::PtzNotResponding => "Không phản hồi. Thử lại",
        Key::PtzNotRespondingHint => "Camera chưa nhận lệnh vừa rồi. Bấm để gửi lại.",
        Key::PtzPresetDeletedUndoable => {
            "Đã xóa {preset}. Bấm Hoàn tác trước khi thông báo này tắt để lấy lại."
        }
        Key::PtzPresetUndo => "Hoàn tác",
        // --- lane 2: add camera and import ---
        Key::ImportSkipNoSerial => {
            "Danh sách Studio không có số sê-ri nên không ghép được với camera trong mạng."
        }
        Key::ImportSkipNoAddress => "Chưa có địa chỉ: không thấy trong mạng và bạn chưa nhập.",
        Key::ImportSkipDuplicate => "Trùng số sê-ri với một camera khác trong danh sách.",
        Key::ImportSummaryAdded => "Đã thêm {added}",
        Key::ImportSummaryAddedSkipped => "Đã thêm {added}, bỏ qua {skipped}",
        Key::ImportSummarySkippedHeading => "Camera bị bỏ qua",
        Key::ImportSummaryNeedPassword => {
            "Camera đã nhập vẫn cần mật khẩu. Mở cài đặt của camera để nhập một lần; bạn có thể dùng lại cho các camera đã nhập còn lại."
        }
        Key::AddCamDeleteAsk => {
            "Xóa {name}? Camera sẽ bị gỡ khỏi lưới, các khu vực và lịch. Không hoàn tác được."
        }
        Key::AddCamDeleteYes => "Xóa camera",
        Key::AddCamClearAsk => {
            "Xóa mật khẩu đã lưu? Mật khẩu bị xóa khỏi máy này và không khôi phục được, nên camera sẽ hỏi lại mật khẩu."
        }
        Key::AddCamTestFailedTitle => "Thử kết nối không thành công",
        Key::AddCamTestFailedHint => "Bạn vẫn có thể thêm camera và sửa thông tin sau.",
        Key::AddCamBrandEzviz => "EZVIZ",
        Key::AddCamBrandImou => "Imou / Dahua",
        Key::AddCamBrandGeneric => "Hãng khác, tự nhập đường dẫn video (RTSP)",
        Key::AddCamScanTipsHeading => "Nếu không thấy camera:",
        Key::AddCamScanTipNetwork => "Máy tính và camera phải dùng cùng Wi-Fi hoặc cùng mạng.",
        Key::AddCamScanTipPower => "Kiểm tra camera đã cấp nguồn và khởi động xong.",
        Key::AddCamScanTipOnvif => {
            "Một số camera không trả lời khi quét. Bật truy cập LAN (ONVIF) trong ứng dụng của camera, hoặc thêm camera bằng địa chỉ IP."
        }
        Key::AddCamScanTipVpn => {
            "VPN hoặc tường lửa trên máy này có thể chặn việc quét. Tạm tắt rồi quét lại."
        }
        Key::AddCamUseForAll => {
            "Dùng mật khẩu này cho cả các camera khác đang cần mật khẩu ({count})"
        }
        Key::AddCamPasswordSavedFor => "Đã lưu mật khẩu cho {count} camera.",
        // --- lane 2: playback ---
        Key::PlaybackZoomReset => "Cả ngày",
        Key::PlaybackZoomHint => "Cuộn để phóng to",
        Key::PlaybackPickDay => "Chọn ngày",
        Key::PlaybackMonthPrev => "Tháng trước",
        Key::PlaybackMonthNext => "Tháng sau",
        Key::PlaybackDayHasRecordings => "Có bản ghi",
        Key::PlaybackCalendarNote => "Dấu chấm đánh dấu những ngày bạn đã mở ở đây và có bản ghi.",
        // --- lane 2: detection, talk and map ---
        Key::TalkToggleIdle => "Nói. Bấm để bắt đầu, hoặc giữ để nói",
        Key::TalkToggleHeld => "Đang nói. Thả ra để dừng",
        Key::TalkToggleOn => "Đang nói. Bấm để dừng",
        Key::AreaDiscardAsk => "Bỏ thay đổi? Các chỉnh sửa vùng phát hiện chưa được lưu.",
        Key::AreaDiscard => "Bỏ thay đổi",
        Key::AreaKeepEditing => "Tiếp tục chỉnh sửa",
        Key::MapHelpLine => "Bản phác vị trí các camera. Bấm camera để mở, kéo để đặt vị trí.",
        Key::MapHelpKeys => {
            "Khi đã chọn camera hoặc khu vực: phím mũi tên để di chuyển, Shift+mũi tên để đổi kích thước khu vực, F2 để đổi tên khu vực."
        }

        // --- lane 3 ---
        Key::SettingsDirOnSystemDrive => {
            "Thư mục này nằm trên ổ C:. Bản ghi có thể làm đầy ổ hệ thống và làm Windows chậm đi."
        }
        Key::UpdateDownloadingButton => "Đang tải...",
        Key::UpdateRestartingButton => "Đang khởi động lại...",
        Key::PadResetConfirm => {
            "Khôi phục vùng chết, tốc độ, trục Y, nhập liệu nền và các nút về mặc định?"
        }
        Key::PadResetYes => "Khôi phục",
        Key::PadSwapNote => "{a} và {b} đã đổi nút cho nhau, nên không nút nào có hai hành động.",
        Key::BridgesSignOutQuestion => {
            "Đăng xuất khỏi tài khoản này? Bạn sẽ phải đăng nhập lại để dùng camera của tài khoản."
        }
        Key::SettingsThemeHintSystem => "Theo Windows khi bạn chọn Theo hệ thống.",
        Key::SettingsStatusError => "Lỗi",
        Key::SettingsStatusWarning => "Cảnh báo",
        Key::SettingsStartMinimizedNeedsRun => "Hãy bật công tắc phía trên trước.",
        Key::SyncCloudSwitchTitle => "Đồng bộ đám mây",
        Key::SyncCloudSwitchHint => {
            "Tắt để ẩn đăng nhập và không bao giờ kết nối dịch vụ đồng bộ. Mọi thứ vẫn ở trên máy này."
        }
        Key::SyncNeedsKeyRecovery => {
            "Chưa có gì được đồng bộ. Hãy lưu mã khôi phục mới bên dưới, rồi bấm Tôi đã lưu."
        }
        Key::SyncNeedsKeyApproval => {
            "Chưa có gì được đồng bộ vì máy này chưa được duyệt. Hãy duyệt trên thiết bị đã đăng nhập, hoặc dùng mã khôi phục bên dưới."
        }
        Key::SyncNeedsKeyCheck => "Kiểm tra việc duyệt",
        Key::SyncDenyAsk => {
            "Từ chối thiết bị này? Thiết bị đó không đồng bộ được dữ liệu của bạn trừ khi nó yêu cầu lại và bạn duyệt."
        }
        Key::SyncDevicesRemoveNote => {
            "Gỡ một thiết bị sẽ tạo mã khôi phục mới. Mã cũ không dùng được nữa."
        }
        Key::SyncRecoverySaveFile => "Lưu ra tệp",
        Key::SyncRecoverySaveFileHint => {
            "Tệp là văn bản thường. Hãy cất ở nơi riêng tư, như trình quản lý mật khẩu hoặc USB."
        }
        Key::SyncRecoveryFileSaved => "Đã lưu vào thư mục bạn chọn.",
        Key::SyncRecoveryFileFailed => "Không lưu được tệp. Hãy sao chép mã hoặc ghi ra giấy.",
        Key::McpHttpErrorWord => "Lỗi",
        Key::McpHttpRestart => "Khởi động lại",
        Key::McpHttpRestartHint => "Khởi động lại máy chủ ở một cổng khác.",
        Key::SettingsNotificationsDndStart => "Giờ bắt đầu không làm phiền",
        Key::SettingsNotificationsDndEnd => "Giờ kết thúc không làm phiền",
        Key::SettingsNotificationsHour => "giờ",
        Key::SettingsNotificationsMinute => "phút",
        Key::SettingsNotificationsOffReason => "Bật thông báo ở trên để đổi các mục này.",
        Key::McpAssistantsTitle => "Trợ lý AI",
        Key::McpAssistantsIntro => {
            "Cho một trợ lý AI như Claude hay VS Code xem và điều khiển camera của bạn. Sao chép cấu hình dựng sẵn bên dưới rồi dán vào trợ lý."
        }
        Key::McpCopySetupClaudeDesktop => "Sao chép cấu hình cho Claude Desktop",
        Key::McpCopySetupVsCode => "Sao chép cấu hình cho VS Code",
        Key::McpSetupCopied => {
            "Đã sao chép cấu hình. Cấu hình có chứa mã của bạn, nên chỉ dán vào trợ lý của bạn."
        }
        Key::BridgesInstall => "Cài cầu nối",
        Key::SettingsVideo => "Video và âm thanh",
        Key::SettingsVideoPerformance => "Hiệu năng",
        Key::SettingsVideoSound => "Âm thanh",
        Key::SettingsMcpControlAsk => {
            "Cho phép tác nhân AI điều khiển Peeper? Chúng có thể mở camera, đổi bố cục, ghi hình và điều khiển camera PTZ."
        }
        Key::SettingsMcpControlAskYes => "Bật",
        Key::NotificationsEmptyHint => "Cảnh báo từ camera sẽ hiện ở đây khi có sự kiện.",
        Key::NotificationsEmptyFiltered => "Không có thông báo nào khớp với bộ lọc này.",
        Key::SettingsSearchHint => "Tìm trong cài đặt",
        Key::SettingsSearchResults => "Kết quả tìm kiếm",
        Key::SettingsSearchNone => "Không có cài đặt nào khớp với từ khóa.",
        // --- lane mapp0a ---
        Key::StoryTitle => "Theo dõi di chuyển",
        Key::StoryEmpty => "Hiện không theo dõi ai.",
        Key::StoryRamNote => "Chỉ lưu trong bộ nhớ và tự xóa sau 10 phút.",
        Key::StoryPerson => "Người",
        Key::StoryVehicle => "Xe",
        Key::StoryAnimal => "Con vật",
        Key::StoryLeft => "{what} rời {camera}",
        Key::StoryLearning => "Đang học ({k}/{n} lượt đi qua)",
        Key::StoryExpectedAt => "Dự kiến tới {camera} sau {lo}–{hi} giây",
        Key::StoryExpected => "Dự kiến xuất hiện sau {lo}–{hi} giây",
        Key::StoryOverdueAt => "Chưa thấy ở {camera} sau khoảng thời gian thường lệ",
        Key::StoryOverdue => "Chưa thấy lại sau khoảng thời gian thường lệ",
        Key::StoryArrivedAt => "Đã thấy lại ở {camera}",
        Key::StoryArrived => "Đã thấy lại",
        Key::StoryMoved => "{camera} đã bị di chuyển, đang chờ định vị lại",
        Key::StorySlow => "{camera} gửi quá ít khung hình để theo dõi",
        Key::StoryAtCamera => "Ở {camera}",
        Key::StoryBlindSpot => "Ở một điểm mù",
        Key::StoryBetween => "Giữa {a} và {b}",
        Key::StoryLeftSite => "Có thể đã rời khỏi khu vực",
        Key::StoryIndoors => "Có thể đã vào trong nhà",
        Key::StoryStill => "Có thể đang đứng yên ngoài tầm nhìn",
        Key::StoryLikely => "nhiều khả năng",
        Key::StoryPossible => "có thể",
        Key::StoryCameras => "Camera",
        Key::StoryNotLinked => "chưa liên kết",
        Key::StoryLinked => "đã liên kết",
        Key::StoryLinkA11y => "{a} và {b}: {state}",
        // --- lane 1 ---
        // lane 1: shell
        Key::ShellSearchClear => "Xóa tìm kiếm",
        Key::ShellAlertsOn => "Cảnh báo: Bật",
        Key::ShellAlertsOff => "Cảnh báo: Tắt",
        Key::ShellAlertsTip => "Cảnh báo cho {camera}. Chế độ: {mode}. Bấm để chuyển sang {next}.",
        Key::ShellRowRename => "Đổi tên",
        Key::ShellRowEdit => "Sửa camera…",
        Key::ShellRowRemove => "Xóa camera…",
        Key::ShellRenameLabel => "Tên mới cho {camera}",
        Key::ShellRemoveAsk => "Xóa \"{name}\" khỏi Peeper?",
        Key::ShellRemoveConfirm => "Xóa",
        Key::ShellHeaderMore => "Thêm thao tác",
        // lane 1: grid
        Key::GridSlotEmpty => "Ô trống",
        Key::GridCameraRemoved => "Đã bỏ camera khỏi lưới",
        Key::GridUndo => "Hoàn tác",
        Key::EmptyTip1Title => "Thêm camera",
        Key::EmptyTip1Detail => "Quét mạng hoặc nhập địa chỉ của camera.",
        Key::EmptyTip2Title => "Sắp xếp lưới",
        Key::EmptyTip2Detail => "Chọn 1, 4, 9 hoặc 16 ô rồi gán camera vào.",
        Key::EmptyTip3Title => "Xem toàn màn hình",
        Key::EmptyTip3Detail => "Bấm đúp vào một ô để phóng to.",
        // lane 1: tile
        Key::TileMoreActions => "Thêm thao tác",
        Key::TileHowToFix => "Cách khắc phục",
        // lane 1: keys
        Key::ActShowShortcuts => "Xem phím tắt",
        Key::ShortcutSheetTitle => "Phím tắt",
        Key::ShortcutSheetClose => "Đóng",
        Key::ShortcutSheetHint => "Bấm ? để mở danh sách này, Esc để đóng.",
        Key::ShortcutSheetSingleOff => {
            "Phím tắt một phím đang tắt, nên các phím không kèm Ctrl hoặc Alt trong danh sách không có tác dụng. Bật lại trong Cài đặt, Phím tắt."
        }
        Key::ShortcutSingleKeys => "Phím tắt một phím",
        Key::ShortcutSingleKeysHint => {
            "Chữ, số và dấu câu có tác dụng mà không cần Ctrl hoặc Alt. Khi tắt, chỉ phím tắt có Ctrl hoặc Alt, phím mũi tên, Space và bảng trợ giúp ? còn hoạt động. Chúng không bao giờ chạy khi bạn đang gõ."
        }
        Key::TrayAlertsOn => "Thông báo: bật",
        Key::TrayAlertsOff => "Thông báo: tắt",
        Key::TraySnapshotAll => "Chụp ảnh mọi camera",
        Key::TraySnapshotsSaved => "Đã lưu {saved}/{total} ảnh",
        Key::TrayOpenSettings => "Mở cài đặt",
        Key::TrayStatusNone => "Chưa có camera",
        Key::TrayStatusOne => "1 camera, {live} đang phát",
        Key::TrayStatusMany => "{n} camera, {live} đang phát",
        // lane 1: motion
        Key::FsPtz => "Điều khiển PTZ",
        Key::SettingsReduceMotion => "Giảm chuyển động",
        Key::SettingsReduceMotionHint => {
            "Không có hiệu ứng mờ dần hay vòng xoay. Peeper cũng giảm chuyển động khi Windows tắt hiệu ứng hoạt ảnh."
        }
        // --- lane mapp0b ---
        Key::SettingsStoryTrackingHint => {
            "Theo dõi người đi qua các camera. Dữ liệu chỉ nằm trong RAM và tự xóa sau 10 phút."
        }
        Key::SmTitle => "Bản đồ khu vực",
        Key::SmTabsA11y => "Kiểu bản đồ",
        Key::SmEmptyTitle => "Chưa có bản đồ khu vực.",
        Key::SmEmptyBody => {
            "Peeper có thể vẽ bản đồ từ các camera của bạn. Không camera nào bị di chuyển và không có gì rời khỏi máy tính này."
        }
        Key::SmEmptyHint => "Hiệu quả nhất sau khi vài người đã đi qua lại giữa các camera.",
        Key::SmNoCameras => "Hãy thêm ít nhất một camera để dựng bản đồ.",
        Key::SmBuild => "Dựng bản đồ",
        Key::SmRebuild => "Dựng lại",
        Key::SmBuildingTitle => "Đang dựng bản đồ khu vực",
        Key::SmCapturing => "Đang lấy ảnh từ các camera...",
        Key::SmFinding => "Đang tìm mặt đất... xong {done}/{n}",
        Key::SmPlacing => "Đang đặt các camera và vẽ bản đồ...",
        Key::SmFailed => "Không thể dựng bản đồ. Hãy thử lại sau ít phút.",
        Key::SmConfidence => "Độ tin cậy: {word}",
        Key::SmRough => "Sơ bộ",
        Key::SmFair => "Tạm được",
        Key::SmGood => "Tốt",
        Key::SmRange => "{word}, khoảng {value}{unit}, ±{spread}{unit}",
        Key::SmSetByYou => "Do bạn đặt, {value}{unit}",
        Key::SmHeightLine => "Độ cao: {range}",
        Key::SmHeadingLine => "Hướng: {range}",
        Key::SmScaleLine => "Tỷ lệ: {word}",
        Key::SmCanvasA11y => "Bản đồ khu vực. Số camera: {cams}. Số điểm mù: {spots}.",
        Key::SmCameraLabel => "Camera {camera}",
        Key::SmBlindSpot => "Điểm mù \"{name}\"",
        Key::SmBlindSpotN => "Điểm mù {n}",
        Key::SmBlindDesc => "Không camera nào quan sát được, khoảng {area} m²",
        Key::SmBlindSpots => "Điểm mù",
        Key::SmNoBlindSpots => "Không tìm thấy điểm mù nào.",
        Key::SmBlindNameHint => "Đặt tên cho điểm này",
        Key::SmBlindNameA11y => "Tên của điểm mù {n}",
        Key::SmQuestionHeight => {
            "Một câu hỏi: {camera} có cao khoảng {guess} m so với mặt đất không?"
        }
        Key::SmQuestionDistance => "Một câu hỏi: {a} và {b} có cách nhau khoảng {guess} m không?",
        Key::SmQuestionHeading => {
            "Một câu hỏi: {camera} nhìn về hướng nào? Xoay mũi tên trên bản đồ cho khớp với hình của camera."
        }
        Key::SmYes => "Đúng",
        Key::SmItsValue => "Là ___ m",
        Key::SmValueA11y => "Giá trị tính bằng mét",
        Key::SmSetValue => "Đặt",
        Key::SmEdit => "Sửa {camera}",
        Key::SmEditHint => "Kéo camera để di chuyển, hoặc chọn camera rồi dùng phím mũi tên.",
        Key::SmHeightField => "Độ cao (m)",
        Key::SmHeadingField => "Hướng (độ)",
        Key::SmLooksRight => "Đúng hướng",
        Key::SmHeadingStillAlt => "Hình mới nhất từ {camera}",
        Key::SmHeadingNoStill => "Camera này chưa có hình.",
        Key::SmHeadingArrowA11y => "Hướng của {camera}: {deg} độ, {compass}",
        Key::SmHeadingArrowHint => {
            "Kéo để xoay, hoặc dùng phím mũi tên Trái và Phải. Giữ Shift để xoay nhanh hơn."
        }
        Key::SmCompassN => "bắc",
        Key::SmCompassNE => "đông bắc",
        Key::SmCompassE => "đông",
        Key::SmCompassSE => "đông nam",
        Key::SmCompassS => "nam",
        Key::SmCompassSW => "tây nam",
        Key::SmCompassW => "tây",
        Key::SmCompassNW => "tây bắc",
        Key::SmDistanceTo => "Khoảng cách đã biết tới",
        Key::SmDistanceField => "Khoảng cách (m)",
        Key::SmReadOnly => {
            "Bản đồ này do bản Peeper mới hơn tạo. Bạn có thể xem, nhưng các thay đổi không được lưu."
        }
        Key::SmUnlinked => {
            "{n} chưa liên kết được với các camera khác nên tạm xếp thành hàng. Hãy đi bộ từ camera này sang camera kế tiếp, hoặc đặt khoảng cách để xếp đúng chỗ."
        }
        Key::SmUnreadable => {
            "Không đọc được bản đồ đã lưu nên giữ nguyên tệp đó và không dựng bản đồ mới."
        }
        Key::SmStoriesTitle => "Theo dõi đang diễn ra",
        Key::SmResultPlaced => "Đã đặt {n}/{total} camera.",
        Key::SmResultPlacedOne => "Đã đặt {n}/1 camera.",
        Key::SmResultNight => "{n} camera có ảnh ban đêm",
        Key::SmResultOfflineOne | Key::SmResultOffline => "{n} camera ngoại tuyến nên bị bỏ qua",
        Key::SmResultNoPicture => "{n} camera không gửi được ảnh",
        Key::SmResultNoGround => "{n} camera không thấy đủ mặt đất",
        Key::SmOpenOnce => {
            "Camera không gửi được ảnh có thể cần được mở một lần trong Peeper trước. Hãy mở camera đó rồi dựng lại."
        }
        Key::SmRetryDaylight => "Thử lại khi trời sáng",
        Key::SmRetryWaiting => "Bản đồ sẽ dựng lại lúc {hour}:00.",
    }
}
