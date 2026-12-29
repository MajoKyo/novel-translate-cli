# Bàn giao tích hợp của A / O

Ghi một bản cho toàn checkpoint hoặc PR cần review cục bộ (trong phiên hoặc lưu tạm trong `docs/roadmap/evidence/`) trước khi commit; nếu nhiều A cùng tham gia một checkpoint, vẫn gộp vào một handoff tích hợp duy nhất. Khi mở GitHub PR công khai, bắt buộc ghi mã CP/task được phủ và dòng tối giản `B review: Đạt` trên mô tả PR (không đẩy nguyên văn log review nội bộ, tên model hay chi tiết finding lên PR). Công việc thông thường miễn B dùng ngay bản tổng kết gọn trên mô tả PR.

- **Thông tin chung:** ID checkpoint/PR hoặc milestone, revision, các task được thực hiện, chế độ điều phối (`A/B` hoặc `O/A/B`), danh sách các model A đã tham gia triển khai, vai trò bàn giao và mức Spec Kit áp dụng.
- **Yêu cầu và căn cứ:** Mục tiêu, dependency đã nhận, AC/TC tương ứng, spec, ADR, quyền được cấp và quyết định còn mở.
- **Candidate và phạm vi thay đổi:** Branch, commit nền, parent dự kiến, `git write-tree`, staged diff theo base, file mới và chỉ hash SHA-256 cho những đầu vào ngoài Git có ảnh hưởng thực tế (hoặc manifest đọc lại cho CP private). Không sao chép toàn bộ repo/tài liệu sang thư mục snapshot.
- **Thay đổi kỹ thuật:** Tóm tắt thay đổi, lý do, caller/consumer bị ảnh hưởng, hợp đồng dữ liệu, đường lỗi, khôi phục và regression test; nêu căn cứ nếu chỉnh sửa oracle.
- **Kiểm thử và tự kiểm:** Đối chiếu từng AC/TC với lệnh thực chạy, môi trường/OS, số ca thực tế, kết quả, phần thủ công, phần chưa chạy/bị loại và phản hồi finding theo ID (nếu kiểm lại). Với O/A/B, ghi kết quả rà soát nội bộ của O (lưu ý không thay thế review B).
- **Artifact giữ lại và tài nguyên cleanup:** Đường dẫn artifact/binary/evidence cần giữ, danh sách tài nguyên tạm và thư mục build thuộc checkpoint (`scratch/checkpoints/<CP-ID>/<execution-id>/...` và kết quả `python3 -m scripts.quality storage` nếu đã kiểm kê), các vấn đề còn mở và thông tin bàn giao cho B.
