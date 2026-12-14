# Tra cứu tài liệu novel-translate-cli

Bắt đầu từ câu hỏi của công việc hiện tại. Người thực hiện đọc thêm dòng đang mở trong `PLAN.md` tại root; file này và kho bằng chứng dùng nội bộ.

| Câu hỏi | Nguồn cần đọc |
|---|---|
| Người dùng đã duyệt hành vi nào? | [36 quyết định](spec/DESIGN_DECISIONS_36.md) và [đặc tả theo miền](spec/) |
| Hệ thống và crate được tổ chức thế nào? | [Tổng quan thiết kế](design/ARCHITECTURE_OVERVIEW.md), [thiết kế chi tiết](design/), [ranh giới kiến trúc](../AGENTS.md#architecture-and-engineering-rules) và [ADR theo phạm vi, phiên bản](decisions/). SQL draft và ví dụ là đề xuất khi chưa có quyết định áp dụng. |
| Task nào đủ đầu vào, cần kiểm gì? | [Roadmap](roadmap/ROADMAP.md), [cạnh phụ thuộc và checkpoint](roadmap/PARALLEL_TASKS.json), [thẻ task, AC, TC và cổng cuối phase](roadmap/phases/) |
| Vai trò A/B, O/A/B, phân cấp việc và quyền Owner? | [Quy tắc dự án](../AGENTS.md), [thực hiện và review](workflows/DEVELOPMENT.md), dòng hiện hành trong `PLAN.md` |
| Chuẩn bị Spec Kit, skill và kiểm thử thế nào? | [Spec Kit](workflows/SPEC_KIT.md), [chiến lược kiểm thử](workflows/TEST_STRATEGY.md), [mẫu mở phiên](workflows/CHAT_STARTERS.md), [skill dự án](../.agents/skills/) |
| Bàn giao, tích hợp, kiểm kê dung lượng và dọn gì? | [Handoff A/O](workflows/templates/HANDOFF.md), [review B](workflows/templates/REVIEW.md), [Git và cleanup](workflows/GIT.md), `python3 -m scripts.quality` |

Đối chiếu **phạm vi, trạng thái phê duyệt và phiên bản**. Spec mô tả hành vi, ADR ghi quyết định kỹ thuật, phase xác định đầu ra và phép kiểm. Khi có mâu thuẫn, tìm quyết định có hiệu lực cho đúng vấn đề. Áp dụng [quy tắc chuyển quyết định](workflows/DEVELOPMENT.md#escalation) nếu còn lựa chọn thuộc Owner.

Tiến độ hiện hành nằm ở `PLAN.md` (chỉ giữ trạng thái đang mở) và receipt của đúng candidate; lịch sử chi tiết tách vào `PLAN.history.md` hoặc `docs/roadmap/evidence/`. Các số liệu trạng thái trong kế hoạch và `parallelExamples` trong graph là ảnh chụp khi lập tài liệu. Bản phát hành tài liệu chỉ chứa những file đã được phép công bố.
