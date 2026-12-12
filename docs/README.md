# Tra cứu tài liệu novel-translate-cli

Bắt đầu từ câu hỏi của công việc hiện tại. Người thực hiện đọc thêm dòng đang mở trong `PLAN.md` tại root. File này và kho bằng chứng dùng nội bộ.

| Câu hỏi | Nguồn cần đọc |
|---|---|
| Người dùng đã duyệt hành vi nào? | [36 quyết định](spec/DESIGN_DECISIONS_36.md) và [đặc tả theo miền](spec/) |
| Hệ thống được tổ chức thế nào? | [Tổng quan thiết kế](design/ARCHITECTURE_OVERVIEW.md), [thiết kế chi tiết](design/) và [ADR theo phạm vi, phiên bản](decisions/). SQL draft và ví dụ vẫn là đề xuất khi chưa có quyết định áp dụng. |
| Task nào đủ đầu vào, cần kiểm gì? | [Roadmap](roadmap/ROADMAP.md), [cạnh phụ thuộc và checkpoint](roadmap/PARALLEL_TASKS.json), [thẻ task, AC, TC và cổng cuối phase](roadmap/phases/) |
| Ai đang giữ root và khi nào cần hỏi Owner? | [Quy tắc dự án](../AGENTS.md), [thực hiện và review](workflows/DEVELOPMENT.md), dòng hiện hành trong PLAN |
| Chuẩn bị phiếu và kiểm thử thế nào? | [Spec Kit](workflows/SPEC_KIT.md), [chiến lược kiểm thử](workflows/TEST_STRATEGY.md), [mẫu mở phiên](workflows/CHAT_STARTERS.md) |
| Bàn giao, tích hợp và dọn gì? | [Handoff A](workflows/templates/HANDOFF.md), [review B](workflows/templates/REVIEW.md), [Git và cleanup](workflows/GIT.md) |

Đối chiếu **phạm vi, trạng thái phê duyệt và phiên bản**. Spec mô tả hành vi, ADR ghi quyết định kỹ thuật, phase xác định đầu ra và phép kiểm. Khi có mâu thuẫn, tìm quyết định có hiệu lực cho đúng vấn đề. Áp dụng [quy tắc chuyển quyết định](workflows/DEVELOPMENT.md#escalation) nếu còn lựa chọn thuộc Owner.

Tiến độ nằm ở PLAN và receipt của đúng candidate. Các số liệu trạng thái trong kế hoạch, ví dụ chạy song song trong graph và báo cáo cũ là ảnh chụp khi lập tài liệu. Chỉ mở `PLAN.history.md` hoặc `docs/roadmap/evidence/` để truy vết. Bản phát hành tài liệu chỉ chứa những file đã được phép công bố.
