# Git, công bố, dung lượng và cleanup

Người giữ lượt điều phối (A trong mô hình A/B, hoặc O trong mô hình O/A/B) chịu trách nhiệm toàn bộ thao tác Git thay đổi trạng thái và cleanup tại root. Dùng [quy trình thực hiện](DEVELOPMENT.md) cho phân quyền, phân loại nhiệm vụ, review B và quyết định thuộc Owner.

<a id="git-checkpoint"></a>

## Branch, commit và PR

1. Giữ `rewrite/rust` làm nhánh tích hợp Rust. Kiểm tra HEAD/index, thay đổi tracked, untracked, ignored, đường dẫn trùng và worktree đang mở trước khi chuyển nhánh; bảo toàn thay đổi ngoài phạm vi của người dùng.
2. Đặt tên nhánh theo mục đích (một mục tiêu thống nhất mỗi nhánh, mô tả tính năng theo ngôn ngữ người đọc): `feat/<phạm-vi>`, `fix/<lỗi>`, `refactor/<phạm-vi>`, `docs/<phạm-vi>`, `test/<phạm-vi>`, `ci/<phạm-vi>`. Giữ nguyên các nhánh `feature/` đang tồn tại đến khi hoàn thành nhiệm vụ tương ứng; các PR mới sau merge xuất phát từ `rewrite/rust` đã xác minh. **Không đưa mã kế hoạch/checkpoint/task nội bộ** (`phase02`, `P02`, `CP13`, `T22`, `r01`, `-plan`...) vào tên nhánh mới.
3. Chỉ commit theo nhóm thay đổi hoàn chỉnh (không commit từng sửa nhỏ, không gộp việc ngoài phạm vi), viết thông điệp bằng tiếng Anh theo Conventional Commits (`type(scope): summary` mở đầu bằng động từ, dùng `scope` theo miền thực tế như `project`, `tui`, `cli`, `epub`, `workspace`, `linux`, `docs`, `ci`, `build`, **không đưa mã roadmap nội bộ** vào tiêu đề commit/PR/merge, dòng trống rồi bullet mô tả thay đổi thực tế). Kiểm staged diff loại trừ `PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/`, bí mật, EPUB, workspace cá nhân và file build. Với checkpoint bắt buộc B, chỉ commit khi candidate đủ điều kiện theo quy trình review; khi mở PR công khai, bắt buộc ghi mã CP/task được phủ và dòng tối giản `B review: Đạt` trong phần mô tả PR (hoặc bình luận hậu kiểm) để tra tiến độ giữa phase mà vẫn giữ sạch tiêu đề branch/commit/PR/merge.
4. Công việc Rust chạy đủ [bốn lệnh Rust](../../AGENTS.md#required-checks); thay đổi quy trình/tài liệu/skill/roadmap/ignore chạy `python3 -m scripts.quality` (`py -3` trên Windows).
5. Quyền tự mở draft PR và merge tuân theo bảng sau; giữ `main`, default branch và phát hành chính thức theo quyền Owner, và trình chính xác nội dung/asset `README.md` + banner cho Owner duyệt trước khi sửa.

| Loại PR | Được tự mở draft | Được tự merge |
|---|:---:|:---:|
| Công việc thông thường miễn B | Có | Không |
| Checkpoint đã có B Đạt | Có | Có, khi đủ quyền và điều kiện |
| Thay đổi rủi ro cao đã có B Đạt | Có | Theo quyền được cấp |
| PR Owner giữ quyền merge | Có | Không |

<a id="test-conflicts"></a>

## Tích hợp, merge và hậu kiểm

- Đối chiếu target, base `rewrite/rust`, exact head, PR phụ thuộc và tree ghép. Khi base tiến, tích hợp và kiểm conflict ngữ nghĩa tại root, giữ hành vi và regression test của cả hai phía; không force-push hoặc bypass branch protection.
- Nếu sửa code/test/config/căn cứ ảnh hưởng candidate, cập nhật kiểm tra và giao B kiểm phần bị ảnh hưởng trên candidate mới; chỉ tái sử dụng kết quả và verdict còn hiệu lực cho đúng candidate và đầu vào. Với check tự động bổ sung như **CodeRabbit**: khi check CodeRabbit đã pass (xanh/đạt), không tự sửa thêm hay giữ/hold merge vì các bình luận gợi ý của CodeRabbit; chỉ xử lý khi check CodeRabbit fail/chặn cổng hoặc khi Owner yêu cầu riêng.
- Trước merge (với PR được cấp quyền merge), chuyển draft sang ready sau khi CI Windows/Linux (`rust-ci.yml` và `agent-workflow.yml` khi áp dụng) đạt trên exact head, dùng expected head và strict up-to-date/merge queue của server. Sau merge, xác minh merge SHA, parents, tree, ancestry và CI trên merge SHA rồi mới mở dependency cho consumer; bắt buộc ghi tổng kết hậu kiểm ngắn trên bình luận PR (có thể ghi thêm bản sao vào `PLAN.md` cục bộ nếu đang sử dụng), còn [ROADMAP](../roadmap/ROADMAP.md#current-progress) được cập nhật theo milestone hoặc đợt gom lớn thay vì mở thêm PR docs riêng sau mỗi checkpoint lẻ. Không tự xóa branch và worktree trong cleanup checkpoint.

<a id="merge-commit-title"></a>

### Tiêu đề commit merge

1. Dòng đầu của commit merge phải theo [quy tắc đặt tên](#git-checkpoint) `type(scope): summary`, ví dụ `build(project): share the Spec Kit tools`. Trước khi gộp, dùng nguyên tiêu đề PR nếu đã đúng mẫu. Nếu chưa, viết lại tiêu đề merge bằng tiếng Anh, chọn scope theo miền và mở đầu phần tóm tắt bằng động từ. Không dùng mẫu `Merge pull request #...` dù phần mô tả đã chứa tiêu đề đúng.
2. Khi merge trực tiếp, truyền rõ tiêu đề và SHA của head đã kiểm tra. Với GitHub CLI, dùng `gh pr merge <PR> --merge --match-head-commit <head-sha> --subject "<tiêu đề>"`. Với REST API, đặt `commit_title` và `sha` tương ứng. Nếu nhánh yêu cầu merge queue, tuân thủ hàng đợi và giữ nguyên các quy tắc bảo vệ nhánh.
3. Sau khi merge và lấy commit về, chạy `git show -s --format=%s <merge-sha>` trên đúng SHA mà PR trả về. Đối chiếu kết quả với tiêu đề đã chọn, kể cả khi qua hàng đợi. Nếu có sai lệch, ghi lại tiêu đề dự kiến và thực tế trong báo cáo hậu kiểm. Không viết lại lịch sử đã công bố.

<a id="checkpoint-cleanup"></a>

## Quản lý dung lượng Rust và cleanup bắt buộc

**Mọi checkpoint hoàn thành (hoặc công việc miễn B sau khi bàn giao draft PR, hoặc checkpoint private sau xác minh bàn giao) phải được kiểm kê, cleanup và xác minh trước khi chuyển sang checkpoint tiếp theo.**

### Vùng tài nguyên và tái sử dụng cache

```text
scratch/
└── checkpoints/
    └── <checkpoint-id>/
        └── <execution-id>/
            ├── target/
            ├── target-msrv/
            ├── fixtures/
            ├── test-db/
            └── probes/
```

- Cấu hình thư mục build theo phạm vi tiến trình bằng `CARGO_TARGET_DIR` thay vì sửa cấu hình Cargo toàn máy. A1, A2, các vòng sửa finding và B khi chạy lại kiểm tra sử dụng chung vùng target tương thích trong cùng checkpoint; không tạo target mới chỉ vì đổi agent, model hay revision. Chỉ cấp target riêng khi cần build sạch có đăng ký hoặc kiểm toolchain khác (MSRV, cross-compilation).
- Cho phép dọn sớm output tạm đã hết nhu cầu trong checkpoint đang mở nếu không còn phục vụ review, nghiệm thu hoặc tái hiện lỗi.

### Phân loại tài nguyên khi cleanup

| Nhóm tài nguyên | Xử lý |
|---|---|
| Debug/release build tái tạo được, test executable, incremental cache, dependency đã biên dịch và build script output thuộc vùng checkpoint | Dọn |
| Target riêng của reviewer, target MSRV và cross-compilation thuộc vùng checkpoint | Dọn |
| DB thử nghiệm và sidecar đã đóng, fixture tổng hợp, probe và log dư thuộc vùng checkpoint | Dọn |
| Binary chờ Owner nghiệm thu, artifact khôi phục chưa hết nhu cầu, báo cáo review và bằng chứng duy nhất | Giữ |
| Source code, `Cargo.lock`, migration, EPUB, workspace, cấu hình cá nhân, Cargo registry/toolchain toàn máy | Giữ |
| Thư mục `target` có sẵn không xác định được chủ sở hữu thuộc checkpoint | Giữ |
| Git metadata, branch và worktree | Ngoài phạm vi |

### Quy trình kiểm kê và cleanup an toàn

1. Dừng mọi build, test và watcher liên quan; không mặc định chạy `cargo clean` toàn repository và không xóa toàn bộ `scratch/` hay `docs/roadmap/evidence/`.
2. Chạy công cụ kiểm kê chỉ đọc `python3 -m scripts.quality storage --checkpoint <ID>` (hoặc `--json`, trên Windows dùng `py -3`). Công cụ này chỉ đo lường, phân loại và phát hiện bất thường (tránh tính trùng hard link, đo byte logic và byte cấp phát khi hệ thống hỗ trợ), tuyệt đối không xóa file.
3. Người giữ quyền thao tác root xác minh báo cáo: bảo quản bằng chứng/artifact cần giữ, đối chiếu đường dẫn tuyệt đối và quyền sở hữu, kiểm tra symlink, junction, reparse point, mount, checkout lồng nhau (có `.git`) và file lock. Giữ lại mục chưa xác định được hoặc đang khóa kèm lý do và mốc kiểm tra lại.
4. Chỉ xóa đúng các output được phép trong vùng checkpoint (trên Windows dùng thao tác PowerShell native với `-LiteralPath`), chạy lại kiểm kê sau cleanup để đối chiếu, xác minh source/HEAD/index/evidence/dữ liệu người dùng còn nguyên vẹn, rồi **bắt buộc** ghi **một dòng** tổng kết trên bình luận PR (có thể ghi thêm bản sao vào `PLAN.md` cục bộ nếu đang sử dụng) gồm dung lượng logic đã dọn, chênh lệch dung lượng trống ổ đĩa nếu ghi nhận, phần giữ lại và lý do.
