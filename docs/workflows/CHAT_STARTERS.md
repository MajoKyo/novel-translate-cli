# Mở phiên ở repository root

Đọc [AGENTS](../../AGENTS.md) và dòng PLAN đang mở. Dùng một trong các yêu cầu dưới đây theo vai. Trước khi thao tác, xác nhận người giữ lượt đã bàn giao root.

## A triển khai hoặc tiếp tục

> Đối chiếu mục tiêu đã duyệt với PLAN, dependency, AC và workspace. Chọn việc đủ điều kiện, dùng Spec Kit trong phạm vi bắt buộc. Triển khai các task trong checkpoint, kiểm bản tích hợp, ghim candidate rồi bàn giao một lần cho B theo lựa chọn của Owner. Sau khi nhận lại lượt, tự xử lý finding, công bố, hậu kiểm, dọn và cập nhật PLAN. Tiếp tục trong phạm vi theo [quy trình thực hiện](DEVELOPMENT.md) và [Git](GIT.md).

## B review độc lập

> Đọc yêu cầu, AC, ADR và dependency của các task trong checkpoint đúng revision trước kết luận của A. Xác minh candidate ở đầu và cuối lượt, tự kiểm diff, đường lỗi, test và bằng chứng tích hợp. Đối chiếu finding cũ nếu kiểm lại. Ghi [report riêng](templates/REVIEW.md), verdict và trả lượt cho A.

## A tiếp nhận finding hoặc quyết định mới

> Đối chiếu ID, căn cứ và phạm vi được giao. Sửa hoặc phản hồi bằng bằng chứng, bổ sung test, cập nhật [handoff](templates/HANDOFF.md) theo revision và giao B xác minh lại. Ghi quyết định sản phẩm vào đúng nguồn khi có phê duyệt.
