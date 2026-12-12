# Spec Kit cho nhiệm vụ roadmap

<a id="phase03-09"></a>
<a id="phase02"></a>

Dùng Spec Kit cho **mọi nhiệm vụ Phase 03–09**, phần còn mở của Phase 02 và sửa đổi người dùng yêu cầu trong hoặc sau nghiệm thu. Mỗi task hoặc nhóm 2–3 task đã đăng ký có một thư mục private theo revision. Với candidate đã giao B, bắt đầu tại lần bàn giao có thể sửa kế tiếp.

<a id="setup"></a>

## Chuẩn bị một lần tại root

Dùng bộ công cụ dự án đã duyệt (tích hợp Codex, PowerShell, bản 1.4.3 tại thời điểm chuyển). Kiểm `.specify/init-options.json`, `.specify/memory/constitution.md`, script và chín skill `.agents/skills/speckit-*`. Nếu thiếu, nhận đúng bản nội bộ trước khi thực hiện phiếu. Quyền phân phối scaffold được quản lý riêng. Giữ cấu hình hiện có và chọn đúng root. Công cụ lập trình này khác bộ skill dịch của ứng dụng.

<a id="use"></a>

## Thực hiện một phiếu

1. A kiểm [graph](../roadmap/PARALLEL_TASKS.json), PLAN và AC/TC. Ví dụ cho P03-T05, chọn `docs/roadmap/evidence/phase-03/speckit/P03-T05/r01`. Đặt `SPECIFY_FEATURE_DIRECTORY` cho đúng lượt khi dùng `$speckit-specify`. Kiểm đường dẫn đã resolve ở từng phiên vì biến này ưu tiên hơn `.specify/feature.json`. Kiểm Git ignore cho cả pointer và thư mục phiếu. Khi đổi task, A đổi lựa chọn trước khi dùng script ghi. Chỉ dùng branch của PR hiện hành cho thao tác triển khai.
2. Ghi yêu cầu và nguồn vào `spec.md`. Dùng clarify khi có điểm mơ hồ, plan cho `plan.md`, checklist khi cần và tasks cho `tasks.md`. Dẫn từng việc về ID/AC/TC và CP gốc. Xử lý mâu thuẫn theo [quyền quyết định](DEVELOPMENT.md#escalation). Kế hoạch con và dấu hoàn thành trong tasks chỉ có hiệu lực trong phiếu.
3. Dùng analyze để đối chiếu ba file. A thực hiện phạm vi đã giao và kiểm. Converge có thể nối thêm mục vào tasks nên chỉ chạy trước freeze hoặc trong revision mới. Thay đổi constitution được đồng bộ với quyền đã duyệt của dự án.
4. Ghim ba file cùng đầu vào liên quan khi bàn giao. B đọc đúng revision, tự kiểm theo [quy trình review](DEVELOPMENT.md#review) và tránh lệnh tự ghi pointer. A ghi kết quả, xử lý finding và mở revision khi có thay đổi.
5. Với phản hồi Phase 02, ghi phiên bản đã thử, cách tái hiện, kết quả, kỳ vọng, AC và người kiểm lại. Dùng lượt sửa cùng task nếu còn mở hoặc đăng ký CP phù hợp. Giữ gói nghiệm thu cũ và đưa bản sửa qua các gate tương ứng.
