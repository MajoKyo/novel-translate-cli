# Review độc lập của B

Mỗi lượt review ghi một report và verdict riêng cục bộ (trong phiên hoặc lưu tạm trong `docs/roadmap/evidence/`) cho đúng candidate trước khi commit; giữ ổn định ID finding khi kiểm lại. Khi mở PR công khai, vai trò điều phối chỉ ghi dòng tối giản `B review: Đạt` kèm mã CP/task được phủ trên mô tả PR thay vì đẩy nguyên văn report nội bộ.

- **Định danh và độc lập:** ID checkpoint/milestone/PR, các task trong phạm vi, revision, model yêu cầu (của Owner hoặc do A/O chọn) và model/cấu hình thực tế nếu xác định được. Xác nhận phiên mới độc lập và khác toàn bộ model A đã tham gia triển khai candidate (trường hợp O/A/B được phép dùng cùng model với O nếu ở phiên mới và không tham gia triển khai).
- **Căn cứ và candidate:** Tài liệu/AC/ADR đọc trước nhận định của A/O; baseline, Git tree/diff tích hợp (hoặc manifest) và đầu vào ngoài Git được kiểm chứng ở đầu và trước khi chốt verdict, ghi nhận mọi thay đổi ngoài dự kiến nếu có.
- **Kiểm tra độc lập:** Kết quả tự chạy hoặc đối chiếu từng AC/TC, caller, failure path, regression, assertion, oracle và thủ công; ghi rõ lệnh, nền tảng, số ca thực chạy, phạm vi tái sử dụng và phần chưa kiểm.
- **Findings:** Phân loại **P0–P2** (vi phạm yêu cầu, hợp đồng hoặc điều kiện nghiệm thu — chặn phần liên quan) và **P3** (khuyến nghị tùy chọn tách riêng). Mỗi finding có ID ổn định, ảnh hưởng, căn cứ và cách tái hiện; khi kiểm lại, đối chiếu phản hồi và chỉ B được đóng hoặc mở lại finding.
- **Tài nguyên kiểm tra của B:** Liệt kê target sạch/MSRV riêng (nếu B đăng ký sử dụng), phần output có thể dọn ngay và artifact cần giữ lại sau review.
- **Verdict và trả lượt:** Chọn đúng một kết luận **Đạt**, **Cần sửa** hoặc **Chưa đủ bằng chứng** cho đúng phạm vi bàn giao; nêu lý do, điều kiện mở tiếp (nếu có) và xác nhận trả quyền thao tác root cho A hoặc O.
