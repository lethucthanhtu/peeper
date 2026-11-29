# Peeper

The app was called CamDeck; the crates, `CAMDECK_HOME` and this repo keep that name.

Lightweight Windows client for home security cameras (EZVIZ first, Imou later).
Replacement for EZVIZ Studio with lower RAM use, faster start and smoother live view.

> Under construction — not ready for use.

See `AGENTS.md` for contributor/agent rules and `docs/` for design.

## Build and package

Run `scripts\check.ps1` for the local checks. To build Peeper with the EZVIZ bridge laid out
next to it:

```powershell
scripts\package.ps1                      # release build
scripts\package.ps1 -Profile debug       # debug build
scripts\package.ps1 -NoBuild             # only lay out files from an existing build
```

The result is in the cargo target folder (`<target>\<profile>`):

```text
peeper.exe
bridges\ezviz\bridge.toml
bridges\ezviz\camdeck-bridge-ezviz.exe
```

The app and the bridge are built in two separate cargo runs on purpose, so `peeper.exe`
stays free of TLS code (ADR-0012). Do not build them with one `cargo build -p ... -p ...`.

## Installer

`scripts\installer.ps1` builds `<target>\dist\Peeper-Setup-<version>.exe` with Inno Setup 6.5+
(found in `E:\Applications\Inno Setup`, `$env:CAMDECK_ISCC`, `-Iscc` or PATH). The installer is
per-user (no admin), installs to `%LOCALAPPDATA%\Programs\Peeper` by default, and ships
`peeper.exe`, the FFmpeg DLLs and `bridges\`. The app keeps its data in `<install dir>\data`;
upgrades never touch it and uninstall asks before deleting it (a silent uninstall keeps it).
Silent install: `Peeper-Setup-<version>.exe /VERYSILENT /DIR=<folder>`.

## Cài bridge EZVIZ

Bridge EZVIZ cho phép xem danh sách camera của tài khoản EZVIZ và điều khiển PTZ qua đám mây.
Video vẫn lấy từ mạng LAN.

1. Chạy `scripts\package.ps1`, hoặc chép thư mục `bridges\ezviz\` (gồm `bridge.toml` và
   `camdeck-bridge-ezviz.exe`) vào cùng thư mục với `peeper.exe`.
2. Mở Peeper, vào màn hình **Bridges** và bật bridge `ezviz`.
3. Chọn đăng nhập, nhập email hoặc số điện thoại và mật khẩu EZVIZ. Có thể bỏ trống ô khu vực.
4. Nếu EZVIZ yêu cầu mã xác minh, nhập mã SMS vào ô `smsCode`.
5. Trong danh sách camera của tài khoản, bấm **Thêm vào lưới** để thêm một camera. Camera đã có
   trên mạng LAN (cùng số serial) dùng video LAN, và dùng PTZ qua đám mây khi PTZ ONVIF không có.

Mật khẩu không được lưu. Peeper chỉ lưu phiên đăng nhập trong Windows Credential Manager.
