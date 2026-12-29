# Bàn giao tích hợp của A / O

Ghi một bản cho toàn checkpoint hoặc PR cần review trực tiếp trên mô tả hoặc bình luận GitHub PR (chỉ lưu tạm trong `docs/roadmap/evidence/` khi chưa mở PR hoặc cần đính kèm hướng dẫn test tay cục bộ); nếu nhiều A cùng tham gia một checkpoint, vẫn gộp vào một handoff tích hợp duy nhất. Công việc thông thường miễn B chỉ cần bản tổng kết gọn trên mô tả PR gồm phạm vi, thay đổi, kiểm thử, kết quả và giới hạn.

- **Thông tin chung:** ID checkpoint/PR hoặc milestone, revision, các task được thực hiện, chế độ điều phối (`A/B` hoặc `O/A/B`), danh sách các model A đã tham gia triển khai, vai trò bàn giao và mức Spec Kit áp dụng.
- **Yêu cầu và căn cứ:** Mục tiêu, dependency đã nhận, AC/TC tương ứng, spec, ADR, quyền được cấp và quyết định còn mở.
- **Candidate và phạm vi thay đổi:** Branch, commit nền, parent dự kiến, `git write-tree`, staged diff theo base, file mới và chỉ hash SHA-256 cho những đầu vào ngoài Git có ảnh hưởng thực tế (hoặc manifest đọc lại cho CP private). Không sao chép toàn bộ repo/tài liệu sang thư mục snapshot.
- **Thay đổi kỹ thuật:** Tóm tắt thay đổi, lý do, caller/consumer bị ảnh hưởng, hợp đồng dữ liệu, đường lỗi, khôi phục và regression test; nêu căn cứ nếu chỉnh sửa oracle.
- **Kiểm thử và tự kiểm:** Đối chiếu từng AC/TC với lệnh thực chạy, môi trường/OS, số ca thực tế, kết quả, phần thủ công, phần chưa chạy/bị loại và phản hồi finding theo ID (nếu kiểm lại). Với O/A/B, ghi kết quả rà soát nội bộ của O (lưu ý không thay thế review B).
- **Artifact giữ lại và tài nguyên cleanup:** Đường dẫn artifact/binary/evidence cần giữ, danh sách tài nguyên tạm và thư mục build thuộc checkpoint (`scratch/checkpoints/<CP-ID>/<execution-id>/...` và kết quả `python3 -m scripts.quality storage` nếu đã kiểm kê), các vấn đề còn mở và thông tin bàn giao cho B.
