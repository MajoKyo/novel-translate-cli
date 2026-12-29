# Tra cứu tài liệu novel-translate-cli

Bắt đầu từ câu hỏi của công việc hiện tại. Tiến độ các milestone và đợt gom lớn nằm trong [ROADMAP](roadmap/ROADMAP.md#current-progress) và tiến độ từng checkpoint lẻ tra từ lịch sử PR/commit trên `rewrite/rust` để dùng chung qua Git giữa Windows và Linux; `PLAN.md` và `docs/roadmap/evidence/` chỉ là vùng nội bộ tùy chọn tại máy cho lượt đang làm dở và hồ sơ review cục bộ.

| Câu hỏi | Nguồn cần đọc |
|---|---|
| Người dùng đã duyệt hành vi nào? | [36 quyết định](spec/DESIGN_DECISIONS_36.md) và [đặc tả theo miền](spec/) |
| Hệ thống và crate được tổ chức thế nào? | [Tổng quan thiết kế](design/ARCHITECTURE_OVERVIEW.md), [thiết kế chi tiết](design/), [ranh giới kiến trúc](../AGENTS.md#architecture-and-engineering-rules) và [ADR theo phạm vi, phiên bản](decisions/). SQL draft và ví dụ là đề xuất khi chưa có quyết định áp dụng. |
| Task nào đủ đầu vào, cần kiểm gì? | [Roadmap](roadmap/ROADMAP.md), [cạnh phụ thuộc và checkpoint](roadmap/PARALLEL_TASKS.json), [thẻ task, AC, TC và cổng cuối phase](roadmap/phases/) |
| Vai trò A/B, O/A/B, phân cấp việc và quyền Owner? | [Quy tắc dự án](../AGENTS.md), [thực hiện và review](workflows/DEVELOPMENT.md), [tiến độ hiện hành](roadmap/ROADMAP.md#current-progress) và PR/commit đã gộp (cùng `PLAN.md` cục bộ nếu có) |
| Chuẩn bị Spec Kit, skill và kiểm thử thế nào? | [Spec Kit](workflows/SPEC_KIT.md), [chiến lược kiểm thử](workflows/TEST_STRATEGY.md), [mẫu mở phiên](workflows/CHAT_STARTERS.md), [skill dự án](../.agents/skills/) |
| Bàn giao, tích hợp, kiểm kê dung lượng và dọn gì? | [Handoff A/O](workflows/templates/HANDOFF.md), [review B](workflows/templates/REVIEW.md), [Git và cleanup](workflows/GIT.md), `python3 -m scripts.quality` |

Đối chiếu **phạm vi, trạng thái phê duyệt và phiên bản**. Spec mô tả hành vi, ADR ghi quyết định kỹ thuật, phase xác định đầu ra và phép kiểm. Khi có mâu thuẫn, tìm quyết định có hiệu lực cho đúng vấn đề. Áp dụng [quy tắc chuyển quyết định](workflows/DEVELOPMENT.md#escalation) nếu còn lựa chọn thuộc Owner.

Tiến độ các milestone và đợt gom lớn nằm trong [ROADMAP](roadmap/ROADMAP.md#current-progress), còn từng checkpoint lẻ giữa phase tra trực tiếp từ lịch sử PR và commit trên `rewrite/rust`; mô tả PR công khai bắt buộc ghi mã CP/task được phủ và dòng tối giản `B review: Đạt` (giữ sạch tiêu đề branch/commit/PR/merge), kèm một dòng tổng kết hậu kiểm và cleanup trên bình luận PR. File `PLAN.md`, `PLAN.history.md` và `docs/roadmap/evidence/` là vùng nội bộ tùy chọn tại máy cho nháp đang mở, phiếu Spec Kit, handoff/review B cục bộ trước khi commit và hướng dẫn test tay, không bắt buộc hiện diện trên mọi bản clone và không được công bố. Các số liệu trạng thái trong kế hoạch và `parallelExamples` trong graph là ảnh chụp khi lập tài liệu.
