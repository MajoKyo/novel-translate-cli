# Spec Kit theo ba mức và đa nền tảng

<a id="phase03-09"></a>
<a id="phase02"></a>

Dự án sử dụng Spec Kit theo ba mức độ phù hợp với loại công việc trong [bảng phân loại quy trình](DEVELOPMENT.md#workflow-tiers). Mọi thư mục phiếu luôn đặt trong vùng tạm private bị ignore (ví dụ `docs/roadmap/evidence/phase-XX/speckit/<task-hoac-nhom>/rXX`), không ghi vào thư mục `specs/` được theo dõi trừ khi có chỉ định riêng. Thư mục `docs/roadmap/evidence/` là vùng cục bộ tùy chọn cho hồ sơ Spec Kit đang làm, bản handoff và review B chi tiết trước khi commit, và hướng dẫn kiểm thử thủ công; mã CP/task, dòng tối giản `B review: Đạt` và tổng kết hậu kiểm/cleanup lưu trên GitHub PR, còn tiến độ milestone và đợt gom lớn lưu trong [ROADMAP](../roadmap/ROADMAP.md#current-progress).

## Ba mức sử dụng Spec Kit

| Mức | Đối tượng áp dụng | Hồ sơ tối thiểu |
|---|---|---|
| Không sử dụng | Nghiên cứu, phân tích, kiểm tra chỉ đọc; sửa chính tả, liên kết và cập nhật tài liệu thông thường | Không tạo phiếu bổ sung |
| Rút gọn | Bug fix nhỏ ngoài roadmap; refactor nội bộ rủi ro thấp; điều chỉnh UI nhỏ ngoài roadmap; sửa nhỏ trong checkpoint roadmap | Một phiếu rút gọn (mẫu bên dưới) |
| Đầy đủ | Tính năng roadmap mới; thay đổi kiến trúc, hợp đồng, migration; hạng mục bảo mật/dữ liệu/CI có ảnh hưởng thiết kế (milestone kế thừa hồ sơ) | `spec.md`, `plan.md`, `tasks.md`; chỉ tạo `research.md`, `data-model.md`, `contracts/`, `quickstart.md` khi thực sự cần |

Các task gắn chặt trong cùng checkpoint có thể dùng chung một thư mục Spec Kit đầy đủ và cập nhật theo revision mới (`r02`, `r03`, ...) khi candidate đã freeze cần sửa đổi.

### Mẫu phiếu rút gọn

```markdown
# Task

## Objective

## Scope

## Requirements and contracts

## Implementation

## Validation

## Result and limitations
```

<a id="setup"></a>

## Hỗ trợ Windows và Linux

Bộ công cụ Spec Kit (phiên bản 1.4.3, tích hợp Codex với cú pháp `$speckit-*`) hỗ trợ đồng nhất hai nền tảng bằng cùng constitution, template/override (`.specify/templates/overrides/`), thư mục evidence private, cấu trúc JSON đầu ra, quy tắc xác định feature và kiểm tra prerequisite:

- **Linux / macOS / POSIX:** dùng `.specify/scripts/bash/` (`common.sh`, `check-prerequisites.sh`, `create-new-feature.sh`, `resolve-template.sh`, `setup-plan.sh`, `setup-tasks.sh`).
- **Windows:** dùng `.specify/scripts/powershell/` (`common.ps1`, `check-prerequisites.ps1`, `create-new-feature.ps1`, `resolve-template.ps1`, `setup-plan.ps1`, `setup-tasks.ps1`).

<a id="use"></a>

## Quy tắc vận hành và tránh xung đột

1. Đặt `SPECIFY_FEATURE_DIRECTORY` về thư mục private trước khi chạy lệnh ghi; kiểm tra đường dẫn thực tế vì biến môi trường này ưu tiên hơn `.specify/feature.json`.
2. Trong mọi lượt chỉ đọc (`$speckit-analyze`, kiểm tra prerequisite chỉ đọc, hoặc lượt B review), đặt `SPECIFY_FEATURE_NO_PERSIST=1` (hoặc dùng `--paths-only` / `-PathsOnly`) để không ghi hay ghi đè `.specify/feature.json`.
3. Không dùng Spec Kit để tự tạo nhánh đánh số mới, ghi phiếu vào `specs/` công khai, tự commit sau từng task, tự sinh nhiều writer song song từ ký hiệu `[P]`, tự sửa `.gitignore`/cấu hình ngoài phạm vi, hay dừng triển khai chỉ vì checklist tùy chọn còn mục chưa đánh dấu.
4. Kế hoạch chi tiết trong `tasks.md` luôn bao gồm kiểm thử bắt buộc theo AC/TC và các lệnh kiểm tra dự án; giữ nguyên hồ sơ khi candidate đã freeze và chỉ chạy `$speckit-converge` trước khi freeze hoặc trong revision mới.
5. Phản hồi Phase 02 ghi rõ phiên bản đã thử, cách tái hiện, kết quả, kỳ vọng, AC liên quan và người kiểm lại, giữ nguyên gói nghiệm thu lịch sử.
