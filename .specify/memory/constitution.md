# Quy tắc Spec Kit của novel-translate-cli

**Phiên bản 3.0.0 · 14/12/2026.** Áp dụng cho hồ sơ Spec Kit mới hoặc từ lần bàn giao có thể chỉnh sửa; các bản đang freeze cho B review giữ nguyên đầu vào.

- Tuân thủ [AGENTS](../../AGENTS.md), phân cấp ba mức (`Không`, `Rút gọn`, `Đầy đủ`) và vận hành Windows/Linux tại [tài liệu Spec Kit](../../docs/workflows/SPEC_KIT.md). Đặt hồ sơ trong thư mục private bị ignore tại root qua `SPECIFY_FEATURE_DIRECTORY`, không ghi vào `specs/` công khai trừ khi có chỉ định riêng.
- Phù hợp cả mô hình **A/B** và **O/A/B** trong [quy trình thực hiện](../../docs/workflows/DEVELOPMENT.md): chỉ vai trò điều phối (A thông thường hoặc O) giữ quyền thao tác Git, cập nhật tiến độ (`ROADMAP.md` theo milestone/đợt gom, bình luận PR và `PLAN.md` cục bộ nếu có) và cố định candidate; ký hiệu `[P]` không sinh nhiều writer sửa file đồng thời tại root và không tự commit sau từng task.
- Bắt buộc đưa kiểm thử theo AC/TC và kiểm tra hợp đồng vào `tasks.md`; phân biệt mục checklist bắt buộc với mục khuyến nghị và không chặn triển khai vì checklist tùy chọn chưa đánh dấu.
- Thao tác chỉ đọc (`$speckit-analyze`, kiểm tra trạng thái, review B) phải giữ nguyên `.specify/feature.json` bằng `SPECIFY_FEATURE_NO_PERSIST=1`; chỉ chạy `$speckit-converge` trước freeze hoặc trong revision mới; tuân thủ [Git và cleanup](../../docs/workflows/GIT.md) cùng quyền `README.md`/banner của Owner.
