# Mở phiên ở repository root

Đọc [AGENTS](../../AGENTS.md) và dòng `PLAN.md` đang mở. Trước khi thao tác ghi, xác nhận người giữ lượt trước đã dừng tiến trình ghi và bàn giao root theo [quy trình thực hiện](DEVELOPMENT.md#ownership). Nếu yêu cầu chỉ là nghiên cứu, phân tích hoặc kiểm tra, không tạo branch, phiếu Spec Kit, commit hay PR.

## A triển khai và điều phối (mô hình A/B)

> Đối chiếu mục tiêu đã duyệt với `PLAN.md`, [graph](../../docs/roadmap/PARALLEL_TASKS.json), AC/TC và trạng thái workspace. Phân loại mức [Spec Kit](SPEC_KIT.md) và rủi ro công việc; triển khai, tự kiểm và chạy kiểm tra bắt buộc trên bản tích hợp. Với việc thông thường miễn B, tự kiểm và bàn giao draft PR; với checkpoint roadmap hoặc thay đổi rủi ro cao, chốt một [handoff tích hợp](templates/HANDOFF.md), chọn B hợp lệ khi Owner chưa chỉ định và bàn giao `Chờ review`. Sau khi nhận verdict `Đạt`, thực hiện công bố, hậu kiểm, kiểm kê và cleanup theo [Git](GIT.md), rồi cập nhật `PLAN.md`.

## O điều phối (mô hình O/A/B)

> Phân tích mục tiêu, chia phạm vi nhiệm vụ, kiểm tra dependency và chọn model A phù hợp cho từng phần việc; giữ quyền duy nhất ghi `PLAN.md`, thao tác Git, cố định candidate, chọn B hợp lệ và xác nhận cleanup. Phân lượt viết tuần tự cho từng A tại root, kiểm tra đầu ra của A (không tính là review B), tích hợp toàn checkpoint và chạy kiểm tra bắt buộc trước khi lập một [handoff tích hợp](templates/HANDOFF.md) giao B. Sau verdict `Đạt`, công bố, hậu kiểm, kiểm kê/cleanup vùng checkpoint và cập nhật `PLAN.md`.

## A được phân công (mô hình O/A/B)

> Thực hiện đúng phần việc, phạm vi file và lượt viết được Orchestrator giao; đọc đặc tả, hợp đồng và consumer liên quan trước khi sửa. Tái sử dụng vùng `target` tương thích của checkpoint qua `CARGO_TARGET_DIR` (không tạo target mới vô cớ và không tự chạy `git commit` hay sửa `PLAN.md`). Khi xong, chạy kiểm tra mục tiêu và tự kiểm, dừng mọi tiến trình build/watcher, báo cáo output tạm đã tạo và trả lượt viết cho O.

## B review độc lập

> Xác nhận phiên mới độc lập và khác tất cả model A đã tham gia triển khai candidate (hoặc khác model triển khai khi dùng mô hình O/A/B). Đặt `SPECIFY_FEATURE_NO_PERSIST=1` nếu kiểm tra Spec Kit. Đọc yêu cầu, AC, ADR và dependency trước nhận định của A/O; đối chiếu candidate ở đầu và cuối lượt, tự kiểm diff, consumer, đường lỗi, test và bằng chứng tích hợp. Dùng cache kiểm tra tương thích hoặc đăng ký target sạch riêng nếu cần, không sửa source/test/`PLAN.md`. Ghi [report riêng](templates/REVIEW.md) kèm phần tài nguyên đề nghị giữ hoặc dọn, chọn đúng một verdict và trả lượt cho vai trò điều phối.
