# V3 Dialog Copy & Layout Simplification

Design pass applying `impeccable` (`clarify`, `distill`, `critique`) and `frontend-ui-engineering` to reduce text density and cognitive load across every CamDeck dialog.

Principles applied:
- One short title; at most one short helper line.
- Field labels of 1–3 words; details moved to tooltips or a collapsed **Nâng cao / Advanced** (or **Chi tiết / Details**) section.
- Errors written as one short actionable sentence.
- Keyboard and accessibility preserved: Esc closes (unless popup open), Enter submits, first field auto-focused, AccessKit labels kept, primary action on the right.

---

## 1. Settings (`ui/settings.rs`)

Layout: Grouped into **Giao diện / Appearance** (Language + Theme, immediate apply), **Lưu trữ / Storage** (Snapshots + Recordings folders), and a collapsed **Nâng cao / Advanced** section (Decode mode, Log level, Data folder).

| Element | Before (VI) | After (VI) | After (EN) |
|---|---|---|---|
| Title | Cài đặt | Cài đặt | Settings |
| Section 1 | *(missing)* | Giao diện | Appearance |
| Language label | *(missing)* | Ngôn ngữ | Language |
| Language options | *(missing)* | Theo hệ thống / Tiếng Việt / English | System / Tiếng Việt / English |
| Theme label | *(missing)* | Chế độ màu | Theme |
| Theme options | *(missing)* | Theo hệ thống / Sáng / Tối | System / Light / Dark |
| Section 2 | Thư mục lưu ảnh + Thư mục ghi hình (repeated "Hiện tại: … (mặc định)") | Lưu trữ: Ảnh chụp / Ghi hình *(default path shown in input; tooltip explains rule)* | Storage: Snapshots / Recordings |
| Folder actions | Mặc định / Áp dụng | Mặc định / Áp dụng | Reset / Apply |
| Warning (C:) | Không thể lưu vào ổ C:. Hãy chọn thư mục trên ổ khác. | Thư mục này nằm trên ổ C:. Bản ghi có thể làm đầy ổ hệ thống và làm Windows chậm đi. | This folder is on drive C:. Recordings can fill the system drive and slow Windows down. |
| Error (relative) | Đường dẫn phải là đường dẫn tuyệt đối. | Nhập đường dẫn đầy đủ (vd. E:\CamDeck). | Enter a full path (e.g. E:\CamDeck). |
| Advanced section | *(flat top-level sections)* | Nâng cao *(collapsed)*: Giải mã (`Tự động` / `CPU`), Nhật ký (`Mặc định`, tooltip: `Áp dụng sau khi mở lại.`), Thư mục dữ liệu | Advanced *(collapsed)*: Decoding (`Auto` / `CPU`), Log level (`Default`, tooltip: `Applies after restart.`), Data folder |

---

## 2. Add / Edit Camera (`ui/add_camera.rs`)

Layout: Saved LAN cameras list (when non-empty), compact network scan (when adding), 4 essential fields (**Tên / Name**, **Địa chỉ IP / IP address**, **Loại / Brand**, **Mật khẩu / Password**), and rarely used fields (**Tài khoản / Username**, **Cổng RTSP / RTSP port**, **Cổng ONVIF / ONVIF port**, **Luồng chính/phụ / Main/Sub path**) under collapsed **Nâng cao / Advanced** (auto-opened only for `generic`). Brand hints moved from a long italic paragraph into field tooltips.

| Element | Before (VI) | After (VI) | After (EN) |
|---|---|---|---|
| Title | Thêm camera | Thêm camera | Add camera |
| Saved list heading | Camera đã thêm | Camera LAN | LAN cameras |
| Delete confirm | Xoá → Xác nhận xoá | Xoá → Xác nhận | Delete → Confirm |
| Scan heading | Camera tìm thấy trên mạng | Trên mạng | On network |
| Scan empty | Không tìm thấy camera nào. Bạn có thể nhập tay bên dưới. | Không thấy camera. Nhập bên dưới. | No cameras found. Enter details below. |
| Form heading | Thêm thủ công / Sửa camera | Thông tin camera / Sửa camera | Camera details / Edit camera |
| Name / IP / Brand | Tên / Địa chỉ IP / Loại camera | Tên / Địa chỉ IP / Loại | Name / IP address / Brand |
| Password label | Mật khẩu / mã xác minh (không bắt buộc) | Mật khẩu *(hint: `Không bắt buộc`; tooltip has brand hint)* | Password *(hint: `Optional`; tooltip has brand hint)* |
| Advanced fields | *(all visible inline)* | Nâng cao *(collapsed)*: Tài khoản, Cổng RTSP, Cổng ONVIF, Luồng chính, Luồng phụ | Advanced *(collapsed)*: Username, RTSP port, ONVIF port, Main path, Sub path |
| Edit password | Đổi mật khẩu + "Mật khẩu / mã xác minh mới" + "Xoá mật khẩu đã lưu" | Mật khẩu *(collapsed)*: `Mật khẩu mới`, `Lưu`, `Xoá` | Password *(collapsed)*: `New password`, `Save`, `Clear` |
| Actions (add) | Thử / Huỷ / Thêm | Thử / Huỷ / Thêm | Test / Cancel / Add |
| Actions (edit) | Thử / Huỷ sửa / Lưu | Thử / Huỷ / Lưu | Test / Cancel / Save |
| Validation errors | Hãy nhập tên camera. / Hãy nhập địa chỉ IP hoặc tên máy. / Địa chỉ không hợp lệ. / Cổng không hợp lệ (1-65535). | Nhập tên camera. / Nhập địa chỉ IP. / Chỉ nhập IP hoặc tên máy. / Cổng phải từ 1 đến 65535. | Enter a camera name. / Enter an IP address. / Enter only an IP or hostname. / Port must be 1–65535. |

---

## 3. Accounts & Bridges (`ui/bridges.rs`)

Layout: One short helper line, compact bridge header (enable checkbox + status), compact account rows, clean cloud camera rows with short status + tooltip for LAN-twin details, aligned 2-column login form, and disabled log path tucked in a tooltip.

| Element | Before (VI) | After (VI) | After (EN) |
|---|---|---|---|
| Title | Tài khoản & cầu nối | Tài khoản & cầu nối | Accounts & bridges |
| Helper line | *(none)* | Bật cầu nối và đăng nhập để dùng camera đám mây. | Enable a bridge and sign in for cloud cameras. |
| Empty bridges | Không tìm thấy cầu nối nào. | Chưa cài cầu nối nào. | No bridges installed. |
| Disabled bridge | `Nhật ký: <long path>` + `Thử lại` | `Đã tắt do lỗi.` *(tooltip: log path)* + `Thử lại` | `Disabled after errors.` *(tooltip: log path)* + `Retry` |
| Account buttons | Kết nối / Ngắt kết nối / Đăng xuất | Kết nối / Ngắt / Đăng xuất | Connect / Disconnect / Sign out |
| Cloud twin row | Trùng camera LAN «{name}»: dùng video LAN, PTZ qua đám mây khi cần | Ghép: «{name}» *(tooltip: Dùng video LAN; PTZ qua đám mây khi cần.)* | Linked: "{name}" *(tooltip: Uses LAN video; cloud PTZ when needed.)* |
| Cloud add / grid | Thêm vào lưới / Đã có trên lưới | Thêm / Trên lưới | Add / In grid |
| CAPTCHA refresh | Tải mã khác | Đổi mã | New code |
| Login buttons | Huỷ / Gửi | Huỷ / Gửi | Cancel / Submit |

---

## 4. Import from EZVIZ Studio (`ui/import.rs`)

Layout: One short helper line, clean 3-column camera table, inline rescan row, collapsed **Chi tiết / Details** section holding source path, prior import time, Studio layout count, and snapshot-folder status; primary button shows count (`Nhập (N)` / `Import (N)`).

| Element | Before (VI) | After (VI) | After (EN) |
|---|---|---|---|
| Title | Nhập từ tệp | Nhập từ EZVIZ Studio | Import from EZVIZ Studio |
| Helper line | Sẽ nhập N camera. Camera chưa có địa chỉ IP sẽ bị bỏ qua; mật khẩu nhập sau. | Kiểm tra IP rồi bấm Nhập. Mật khẩu hỏi sau. | Check IPs, then click Import. Passwords come later. |
| Table headers | Tên / Số sê-ri / Địa chỉ IP | Tên / Sê-ri / IP | Name / Serial / IP |
| Found IP | `{ip} (đã tìm thấy)` | `{ip}` *(tooltip: Tự tìm thấy trên mạng)* | `{ip}` *(tooltip: Found on network)* |
| Invalid IP | không hợp lệ | IP sai | Invalid IP |
| Metadata lines | 4–5 separate lines above/below table (Nguồn, Đã nhập lần trước, Bố cục Studio, Thư mục ảnh, Tìm thấy N thiết bị) | Collapsed under **Chi tiết** | Collapsed under **Details** |
| Actions | Bỏ qua / Nhập *(disabled tip: Cần địa chỉ IP cho ít nhất một camera.)* | Bỏ qua / `Nhập ({n})` *(disabled tip: Cần ít nhất 1 địa chỉ IP.)* | Skip / `Import ({n})` *(disabled tip: Enter at least one IP address.)* |

---

## 5. Verification Code (`ui/mod.rs`)

| Element | Before (VI) | After (VI) | After (EN) |
|---|---|---|---|
| Title | Nhập mã xác minh camera | Mã xác minh | Verification code |
| Helper line | Nhập mã xác minh 6 ký tự trên nhãn camera (hoặc mã bạn đã đổi trong ứng dụng EZVIZ). | Nhập mã 6 ký tự trên nhãn camera. *(tooltip: Hoặc mã bạn đã đổi trong ứng dụng EZVIZ.)* | Enter the 6-character code on the camera label. *(tooltip: Or the code you changed in the EZVIZ app.)* |
| Placeholder | Mã xác minh | Mã xác minh | Verification code |
| Actions | Huỷ / Lưu và thử lại | Huỷ / Lưu | Cancel / Save |

---

## 6. Snapshot, Record, Playback, PTZ (banners and tooltips)

These are not dialogs. Their copy is already one sentence each, so it moves to the catalogue unchanged; only the keys are listed here so both languages stay in step.

| Element | VI | EN |
|---|---|---|
| Snapshot saved | Đã lưu ảnh: `{path}` | Snapshot saved: `{path}` |
| Snapshot failed | Chụp ảnh thất bại: `{error}`. | Snapshot failed: `{error}`. |
| Snapshot/Record disabled tip | Chỉ chụp/ghi hình được khi đang xem trực tiếp | Available only while live |
| Recording saved | Đã lưu video: `{path}` | Video saved: `{path}` |
| Disk full | Ghi hình đã dừng: ổ đĩa đầy. Giải phóng dung lượng hoặc đổi thư mục ghi hình. | Recording stopped: disk full. Free space or pick another folder in Settings. |
| Playback empty | Không có bản ghi trong ngày này | No recordings for this day |
| Playback unsupported | Chưa hỗ trợ xem lại | Playback unavailable |
| PTZ pad tooltip | Xoay camera: giữ để di chuyển, hoặc dùng phím mũi tên | Pan/tilt: hold to move, or use arrow keys |
| PTZ speed | Tốc độ PTZ: `{label}` (bấm để đổi) | PTZ speed: `{label}` (click to change) |
| PTZ probe failed | Không dò được PTZ | PTZ unavailable |

Overlays drawn on top of video (PTZ pad, playback surface, tile badges) keep the dark tokens in both themes, because they sit on the dark video surround.
