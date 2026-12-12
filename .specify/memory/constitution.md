# Quy tắc Spec Kit của novel-translate-cli

**Phiên bản 2.0.0 · 04/12/2026.** Áp dụng từ lần bàn giao có thể chỉnh sửa. Các bản đã giao review giữ nguyên đầu vào.

- Theo [AGENTS](../../AGENTS.md) và [phạm vi Spec Kit](../../docs/workflows/SPEC_KIT.md), dùng một thư mục private tại root cho mỗi task hoặc nhóm đã đăng ký và revision. Ghi liên hệ giữa từng việc, yêu cầu, AC/TC và checkpoint gốc. Đối chiếu phạm vi, trạng thái và phiên bản của spec, ADR, phase khi có khác biệt.
- A tự chọn việc đủ dependency trong phạm vi đã duyệt, giữ PLAN và quyền thao tác root theo lượt. B ở model và phiên độc lập, kiểm đúng candidate, điều kiện nghiệm thu và kết quả thực chạy. Ghim spec/plan/tasks trước bàn giao. Đổi nội dung thì lập revision mới.
- Áp dụng [regression và thẩm quyền](../../docs/workflows/DEVELOPMENT.md), [công bố, hậu kiểm và cleanup](../../docs/workflows/GIT.md). Giữ quyền README, bằng chứng và dữ liệu người dùng. Chỉ phân phối phần được phép.
