> **Bản nháp, không phải tư vấn pháp lý.** Thư này là bản soạn sẵn để chủ dự án chỉnh sửa trước khi gửi. Các căn cứ pháp lý nêu trong thư lấy từ nghiên cứu sơ bộ ngày 07/12/2026; những điểm chưa được kiểm chứng bằng văn bản chính thức đều ghi "[cần xác minh]" và nhờ Luật sư rà soát lại.

---

**[Địa điểm], ngày [dd] tháng [mm] năm [yyyy]**

**Kính gửi:** Luật sư [Họ tên Luật sư] – [Tên văn phòng/công ty luật]

**Về việc:** Đề nghị rà soát pháp lý có thu phí đối với dự án phần mềm mã nguồn mở Peeper

Kính gửi Luật sư [Họ tên Luật sư],

Tôi là [Họ tên], cá nhân đang phát triển và công bố dự án phần mềm mã nguồn mở Peeper. Tôi xin gửi thư này để đề nghị Luật sư (hoặc Quý văn phòng) rà soát một số vấn đề pháp lý dưới hình thức dịch vụ có thu phí.

**1. Giới thiệu dự án**

Peeper là ứng dụng xem và điều khiển camera gia đình trên Windows, kèm bản xem trước cho Android và iOS. Ứng dụng hiển thị camera EZVIZ, Imou/Dahua và camera chuẩn ONVIF/RTSP trong một lưới hình duy nhất. Mã nguồn công khai tại github.com/lethucthanhtu/peeper theo giấy phép kép MIT hoặc Apache-2.0, và ứng dụng được phát hành miễn phí. Peeper không có máy chủ riêng thu thập video từ camera, không có tài khoản, không có telemetry; video, ảnh chụp, bản ghi và cấu hình lưu trên thiết bị của người dùng. Với camera EZVIZ và Imou, ứng dụng chỉ kết nối tới dịch vụ đám mây của hãng bằng chính tài khoản của người dùng. Tôi hiện công bố dự án với tư cách cá nhân, ở Việt Nam, và dự kiến sẽ có thêm tính năng đồng bộ tài khoản Peeper (xem câu hỏi nhóm C).

**2. Các câu hỏi đề nghị Luật sư tư vấn**

Các câu hỏi dưới đây được xếp theo nhóm chủ đề. Số thứ tự tương ứng với tệp `docs/legal/review-needed.md` kèm theo. Luật Việt Nam được áp dụng trước; các quy định của EU và Hoa Kỳ được nêu khi mã nguồn công khai và ứng dụng có thể được dùng ở nước ngoài.

**A. Điều khoản của hãng, kỹ thuật đảo ngược, giấy phép và nhãn hiệu**

1. **Điều khoản của hãng và API riêng của EZVIZ.** *Bối cảnh: Peeper dùng API không công khai của EZVIZ; với Imou thì dùng nền tảng mở chính thức nên rủi ro thấp hơn.* Điều khoản ứng dụng/đám mây EZVIZ, giấy phép EZVIZ Studio và điều khoản nhà phát triển của Imou có cấm kỹ thuật đảo ngược, ứng dụng khách bên thứ ba hoặc truy cập tự động không? Hãng có thể yêu cầu gỡ kho mã (takedown) hoặc khởi kiện hợp đồng đối với người chỉ chia sẻ mã nguồn mà không phát hành tệp nhị phân của hãng không, và mục đích tương thích có giúp ích gì không?
2. **Kỹ thuật đảo ngược và biện pháp bảo vệ kỹ thuật.** *Bối cảnh: tôi đã phân tích các tệp DLL của hãng, công bố ghi chép nghiên cứu trong `docs/recon/` và cài đặt lại giao thức; ứng dụng giải mã luồng video bằng mã xác minh của chính camera.* Việc này có hợp pháp theo Luật Sở hữu trí tuệ (điều 28 và số khoản sau các lần sửa đổi 2022, 2025 [cần xác minh], Luật số 131/2025/QH15) không? Có ngoại lệ về khả năng tương tác ở Việt Nam không, và việc giải mã bằng mã xác minh của camera có bị coi là vượt qua biện pháp bảo vệ kỹ thuật hiệu quả không? Có nên rút gọn `docs/recon/` và ghi chú cho phép trong ADR-0044 (viết khi kho mã còn riêng tư) trước khi giữ công khai không?
3. **Truy cập máy chủ của hãng với tư cách ứng dụng không chính thức.** *Bối cảnh: cầu nối EZVIZ khai báo giống ứng dụng chính thức (mã ứng dụng, user agent, mã tính năng).* Với tài khoản của chính người dùng, việc này có bị coi là truy cập trái phép hoặc gây nhầm lẫn theo Bộ luật Hình sự (điều 289 [cần xác minh]) không? Captcha, xác thực hai yếu tố hoặc khóa vùng có thay đổi đánh giá không, và có nên để cầu nối tự nhận là Peeper không?
4. **Giấy phép bên thứ ba.** *Bối cảnh: `THIRD_PARTY_NOTICES.md` liệt kê các thành phần dùng trong bản MSI và ứng dụng di động.* Danh mục này đã đầy đủ và đúng chưa? Cụ thể: nếu `helpers/ezviz-cas` thực chất là bản chuyển mã từ `pyezvizapi` (Apache-2.0, điều 4) hoặc có mã lấy từ `imouapi` (MIT) thì cần bổ sung những nghĩa vụ gì (văn bản giấy phép, NOTICE, ghi chú thay đổi), và các thành phần khác (nhánh `retina`, mô hình YOLOX-nano, FFmpeg LGPL, UniFFI MPL-2.0, phim Blender CC BY 3.0, Contributor Covenant CC BY 4.0) có tương thích để giữ giấy phép `MIT OR Apache-2.0` không?
5. **Nhãn hiệu và tên hãng.** *Bối cảnh: README, giao diện, ghi chú phát hành và chủ đề kho mã có nêu EZVIZ, Hikvision, Imou, Dahua, ONVIF bằng chữ thường, không dùng logo hay giao diện của hãng.* Việc nêu tên như vậy để chỉ khả năng tương thích có được phép ở Việt Nam không? Cách diễn đạt "thay thế EZVIZ Studio" và việc dùng chữ "ONVIF" khi chưa qua kiểm tra tuân thủ có vấn đề gì không?

**B. Quyền riêng tư của người dùng và ghi âm**

6. **Trách nhiệm khi người dùng lạm dụng.** *Bối cảnh: công cụ có thể ghi hình và ghi âm; dự án có `DISCLAIMER.md`.* Dự án có thể bị quy trách nhiệm khi người dùng lạm dụng không? Luật Bảo vệ dữ liệu cá nhân (Luật số 91/2025/QH15) và Nghị định 356/2025/NĐ-CP có loại trừ việc sử dụng thuần túy cá nhân không, quy định về ghi hình nơi công cộng (điều 32 theo bản tiếng Anh) và quyền về hình ảnh, đời sống riêng tư trong Bộ luật Dân sự có đặt thêm nghĩa vụ nào cho nhà xuất bản phần mềm ngoài tuyên bố miễn trừ không?
7. **Ghi âm và đàm thoại hai chiều.** *Bối cảnh: ứng dụng có ghi âm và nút "nhấn để nói"; một số nơi (ví dụ một số bang của Hoa Kỳ) đòi mọi bên đồng ý, và Việt Nam bảo vệ bí mật thư tín.* Một câu trong tuyên bố miễn trừ có đủ không, hay cần thông báo một lần trong ứng dụng; và có nên đặt mặc định tắt ghi âm không?

**C. Lưu trữ dữ liệu người dùng cho tính năng đồng bộ (dự kiến, ADR-0051 giai đoạn P2)**

*Bối cảnh chung: ở giai đoạn P0 và P1 (đồng bộ qua thư mục của người dùng), dự án không nhận dữ liệu nào. Từ P2, máy chủ sẽ giữ địa chỉ e-mail, mã bản ghi, mã thiết bị và thời điểm đồng bộ, dù nội dung được mã hóa đầu cuối.*

8. **Vai trò theo Luật Bảo vệ dữ liệu cá nhân.** Nếu dự án lưu trữ tài khoản và dữ liệu đồng bộ, tôi trở thành bên kiểm soát hay bên xử lý dữ liệu, cần những hồ sơ và chính sách nào (đánh giá tác động, thông báo vi phạm trong 72 giờ, người phụ trách bảo vệ dữ liệu, thời gian ân hạn cho doanh nghiệp nhỏ, mức phạt theo Nghị định 330/2026/NĐ-CP, [cần xác minh]), một cá nhân có cần lập pháp nhân trước khi lưu trữ dữ liệu cho người khác không, và dữ liệu đã mã hóa có còn là dữ liệu cá nhân đối với bên lưu trữ không?
9. **Chuyển dữ liệu xuyên biên giới và lưu trữ dữ liệu trong nước.** Máy chủ đặt ở nước ngoài (ví dụ Singapore hoặc Hoa Kỳ) có phải lập hồ sơ đánh giá tác động chuyển dữ liệu theo điều 18 Nghị định 356/2025/NĐ-CP không (các nguồn không thống nhất là phải thẩm định trước hay nộp trong 60 ngày, và về sửa đổi bởi Nghị định 392/2026/NĐ-CP [cần xác minh]), nghĩa vụ lưu trữ dữ liệu trong nước theo Luật An ninh mạng (Luật số 116/2025/QH15) và Nghị định 333/2026/NĐ-CP có áp dụng không [cần xác minh], và đặt máy chủ trong nước có đơn giản hơn không?
10. **GDPR nếu cung cấp đồng bộ ở nước ngoài.** Dự án có cần đại diện tại EU (điều 27 GDPR), thông báo quyền riêng tư, hợp đồng xử lý dữ liệu với nhà cung cấp lưu trữ và cơ chế chuyển dữ liệu không? Chỉ cần ghi "không cung cấp tại EU" là đủ, hay nên giới hạn P2 ở mô hình người dùng tự vận hành máy chủ?

**D. Phân phối ứng dụng, mật mã và trí tuệ nhân tạo**

11. **Cửa hàng ứng dụng và cài đặt ngoài kênh chính thức.** *Bối cảnh: hiện chỉ cài thủ công (sideload); Android bắt đầu xác minh nhà phát triển từ 30/9/2026 tại bốn quốc gia, dự kiến toàn cầu năm 2027.* Có thể phát hành ứng dụng Android/iOS ngoài việc cài cá nhân không, và đường kết nối EZVIZ không chính thức có vượt qua kiểm duyệt của cửa hàng không? Đề nghị rà soát điều khoản Google Play và Apple Developer trước khi nộp (ADR-0044 yêu cầu chủ dự án chỉ phê duyệt sau khi có rà soát pháp lý).
12. **Quy định về mật mã.** *Bối cảnh: ứng dụng dùng `argon2`, `chacha20poly1305` và TLS.* Việc kèm các thư viện này có phát sinh nghĩa vụ giấy phép hoặc thông báo không? Chế độ sản phẩm mật mã dân sự theo Luật số 116/2025/QH15 và Nghị định 341/2026/NĐ-CP (ngày hiệu lực [cần xác minh]) có áp dụng với một cá nhân công bố mã nguồn không, và có nên thêm ghi chú về kiểm soát xuất khẩu (quy định của Hoa Kỳ, Quy định (EU) 2021/821) vào kho mã không?
13. **Tác nhân AI, Luật Trí tuệ nhân tạo và trách nhiệm sản phẩm.** *Bối cảnh: tác nhân AI có thể điều khiển Peeper qua giao diện MCP (mặc định tắt, có cảnh báo); Peeper có nhận diện người/phương tiện chạy cục bộ nhưng không nhận diện khuôn mặt hay sinh trắc học.* Ai chịu trách nhiệm nếu tác nhân AI gây hại hoặc làm lộ dữ liệu; Luật AI số 134/2025/QH15 (kèm Nghị định 142/2026/NĐ-CP và Quyết định 33/2026/QĐ-TTg) có xếp phần nhận diện cục bộ hoặc giao diện MCP vào mức rủi ro nào; Chỉ thị (EU) 2024/2853 về trách nhiệm sản phẩm và Đạo luật Khả năng chống chịu mạng (Quy định (EU) 2024/2847) có áp dụng nếu dự án nhận quyên góp hoặc bán hỗ trợ; giới hạn trách nhiệm trong `DISCLAIMER.md` có hiệu lực với thương tích cá nhân hoặc sơ suất nghiêm trọng không; và dự án có nên giữ tính phi thương mại rõ ràng không?

**E. Tư cách của chủ dự án và công bố thông tin**

14. **Hợp đồng lao động, pháp nhân và quyên góp.** *Bối cảnh: tôi làm việc theo hợp đồng lao động và phát triển Peeper ngoài giờ.* Hợp đồng lao động của tôi có cho người sử dụng lao động quyền đối với dự án phụ này không? Có nên để một công ty hoặc quỹ nắm giữ kho mã, tên gọi và dịch vụ lưu trữ sau này không, và việc nhận quyên góp dẫn đến hệ quả pháp lý và thuế nào?
15. **Thông tin nghiên cứu có thể tiết lộ điểm yếu của sản phẩm hãng.** *Bối cảnh: `docs/recon/` và mã nguồn mô tả chi tiết cách các sản phẩm của hãng hoạt động.* Việc công bố có phát sinh nghĩa vụ hoặc rủi ro nào không, nên có chính sách công bố có phối hợp (coordinated disclosure) với hãng ra sao, và nên gỡ những chi tiết nào?

**3. Tài liệu đính kèm**

Tôi gửi kèm các tệp sau từ kho mã (đường dẫn tính từ thư mục gốc của kho):

- `docs/legal/review-needed.md` (danh sách câu hỏi và kết quả nghiên cứu sơ bộ)
- `README.md`, `PRIVACY.md`, `DISCLAIMER.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `CONTRIBUTING.md`
- `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD_PARTY_NOTICES.md`
- `docs/adr/0044-licence-and-public-source.md`, `docs/adr/0051-account-and-e2e-sync.md`, `docs/adr/0055-governance-gates.md`
- `docs/recon/` (các ghi chú nghiên cứu giao thức, ví dụ `ezviz-studio-inspection.md`, `ezviz-protocols.md`, `ezviz-netstream-re.md`, `imou-api.md`, `imou-protocols.md`)
- `docs/mobile.md`, `docs/release.md`
- Hợp đồng lao động của tôi, để rà soát câu hỏi 14 (tôi sẽ gửi riêng, bảo mật) – [bản sao hợp đồng lao động]

Các tệp trên đều lấy từ kho mã công khai hoặc sắp công khai, riêng hợp đồng lao động là tài liệu mật và chỉ dùng cho mục đích tư vấn.

**4. Đề nghị**

Kính nhờ Luật sư cho biết:

1. phạm vi công việc Luật sư có thể nhận; nếu cần, đề xuất ưu tiên các câu hỏi rủi ro cao trước (nhóm A, câu 1 và 2; nhóm C khi tính năng lưu trữ được triển khai) và phần còn lại ở giai đoạn sau;
2. mức phí (trọn gói hoặc theo giờ) và cách thanh toán;
3. thời gian dự kiến hoàn thành và hình thức kết quả (văn bản tư vấn, buổi trao đổi trực tiếp hoặc trực tuyến);
4. những thông tin hoặc tài liệu bổ sung mà Luật sư cần từ tôi.

Tôi sẵn sàng cung cấp thêm thông tin và có thể trao đổi vào thời điểm thuận tiện cho Luật sư.

Xin chân thành cảm ơn sự quan tâm của Luật sư. Rất mong nhận được phản hồi.

Trân trọng,

**[Họ tên]**
Chủ dự án Peeper
Email: [Email]
Số điện thoại: [Số điện thoại]
Địa chỉ liên hệ: [Địa chỉ]

---

*Không phải tư vấn pháp lý; hãy xác nhận với luật sư có chứng chỉ hành nghề trước khi quyết định.*
