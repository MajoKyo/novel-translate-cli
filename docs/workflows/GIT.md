# Git, công bố và hậu kiểm

A đang giữ lượt thực hiện tuần tự tại root. Dùng [quy trình thực hiện](DEVELOPMENT.md) cho phạm vi, regression, B review và quyền Owner. Quyền tự merge checkpoint đủ điều kiện vào `rewrite/rust` có hiệu lực từ 14/11/2026.

<a id="git-checkpoint"></a>

## Branch, commit và PR

1. Lấy base mới nhất. Kiểm HEAD/index, thay đổi tracked, untracked, ignored, đường dẫn trùng khi switch và branch còn được checkout ở nơi khác. Bảo toàn phần ngoài phạm vi. Khi không thể chuyển an toàn, giữ nguyên và xử lý quyền sở hữu. Dùng branch `feature/` có tên theo phạm vi, ví dụ `feature/epub-import`, từ `rewrite/rust`. Dùng lại branch trong thời gian PR mở. Sau merge, bắt đầu PR mới từ base đã xác minh.
2. Kiểm diff staged đúng [candidate](DEVELOPMENT.md#review) và toàn bộ phạm vi PR. Chỉ đưa file đã được phép công bố. Loại dữ liệu cá nhân, PLAN, lịch sử nội bộ, evidence, input local và scaffold ngoài phạm vi. Kiểm link, anchor, ignore và nội dung đối với tài liệu. Chạy đủ [bốn lệnh Rust](../../AGENTS.md#required-checks) trên nội dung PR Rust và kiểm thêm AC/TC, nền tảng, manual theo task.
3. Ngay khi đủ gate và B Đạt bản tích hợp, so base, parent, tree và input private rồi commit. Kiểm tree của commit, push thường, xác nhận remote SHA và tạo/cập nhật draft PR. Mỗi PR chỉ chứa CP đã duyệt. Kiểm toàn bộ diff nếu có nhiều CP. CP chỉ có tài liệu private bị ignore bàn giao local bằng manifest, verdict và đọc lại, sau đó đi thẳng tới cleanup.
4. Giữ `main`, default branch và phát hành chính thức theo quyền Owner. Với README ở root và banner, trình chính xác nội dung/asset định sửa, dùng lại phê duyệt đã có cho bản giống hệt. Khi đồng bộ, giữ byte đã được duyệt.

### Nội dung Git

Viết commit, tiêu đề/mô tả PR và merge bằng tiếng Anh đơn giản. Dùng `type(scope): summary` với động từ mở đầu, ví dụ `docs(roadmap): explain checkpoint review`. Chọn `feat`, `fix`, `build`, `ci`, `test`, `docs` theo nội dung. Mỗi commit có dòng trống sau tiêu đề và ít nhất một bullet mô tả thay đổi thực tế. Giữ đúng tên lệnh và tùy chọn.

Mô tả PR/merge mở bằng thay đổi và lý do. Dùng **Changes** cho từng kết quả, **Validation** cho lệnh, hệ điều hành, kết quả và phần chờ, **Compatibility** khi lệnh, đường dẫn, dữ liệu hoặc nền tảng đổi. Giữ các thay đổi và tương thích trong merge message. Nếu Owner chọn squash, dùng tiêu đề PR cho commit.

<a id="test-conflicts"></a>

## Tích hợp và merge

- Đối chiếu target, base hiện tại, exact head, các PR phụ thuộc và tree ghép. Khi base tiến, tích hợp tại chính root trong lượt A. Kiểm conflict ngữ nghĩa kể cả khi Git ghép sạch. Xử lý từng phần theo [hợp đồng và regression](DEVELOPMENT.md#regression), kể cả runtime, schema, tests và Cargo.lock. Giữ ưu tiên của cả hai hành vi đã duyệt. Bảo toàn thay đổi người dùng và lịch sử nhánh chung.
- Với thay đổi ảnh hưởng candidate, A chạy lại checks và giao B kiểm bản ghép trước khi chốt, push head mới và kiểm CI. Chỉ dùng lại kết quả còn hiệu lực cho đúng đầu vào, tree và phạm vi. Mọi finding bắt buộc phải được giải quyết. Đối chiếu cả check tự động/reviewer bổ sung như CodeRabbit khi áp dụng. Ngoại lệ riêng của CP trước chỉ có hiệu lực cho chính CP đó.
- Khi đủ cổng, cố định head, chuyển đúng draft PR sang ready. Kiểm required checks thực tế, Windows/Linux CI trên đúng candidate, target, head và base ngay trước merge. Dùng expected head cùng bảo vệ phía máy chủ chống race trên base như strict up-to-date hoặc merge queue. Xác minh lại nếu queue thay đổi tree. Thiếu bảo đảm thì dừng merge và xử lý blocker. Cấm bypass protection, force-push hoặc cấp quyền merge cho head tương lai chưa kiểm.
- Khi Owner giữ quyền merge của một PR, A bàn giao draft PR, head và kết quả CI để Owner review và merge. Bắt đầu hậu kiểm sau khi GitHub xác nhận merge thực tế. Với PR được giao quyền merge, A tự merge khi đủ các cổng trên và giữ merge commit cùng ancestry theo mặc định. Chỉ báo đã công bố sau khi hoàn thành hậu kiểm.

## Hậu kiểm và nhận dependency

Xác minh trạng thái merged, đúng base/head/parents, SHA và tree của commit kết quả. Nếu base đã tiến, kiểm merge SHA còn là ancestor. Theo dõi CI trên chính merge SHA và thực hiện smoke, platform, manual bắt buộc. Lỗi hậu kiểm chặn consumer liên quan. Giữ receipt lỗi và tự xử lý qua bản sửa được B review, PR, CI và hậu kiểm mới trong phạm vi cho phép.

Ghi một lần trong receipt hoặc handoff hiện có, gồm CP/task, branch, head, base, PR, merge SHA/tree, verdict B, checks, kết quả hậu kiểm, consumer mở và bước tiếp. Cập nhật dòng PLAN. Consumer khác phase ghim các SHA, receipt và hợp đồng đã nhận. Đối với CP private, ghi manifest/hash, B Đạt và xác minh người nhận đọc được đúng file. Giữ riêng mốc kỹ thuật, nghiệm thu người dùng và quyền release.

<a id="checkpoint-cleanup"></a>

## Cleanup tự động và giữ bằng chứng

**Mỗi CP vừa công bố và hậu kiểm đạt**, A tự kiểm kê, dọn và xác minh trước khi nhận việc tiếp theo. Với CP private, dùng mốc bàn giao đã xác minh ở trên. Kiểm dung lượng trống trước và sau. Teardown thông thường của test vẫn theo vòng đời của test.

| Loại | Xử lý |
|---|---|
| AUTO-CLEAN | Xóa mọi scratch, file tạm, DB thử đã đóng cùng sidecar, fixture tổng hợp, output probe, log dư, build/target phụ dùng một lần thuộc CP đã xác minh hết consumer. |
| CONDITIONAL-CLEAN | Tự dọn cache nguội, incremental, output cũ, snapshot hoặc evidence trùng sau khi xác minh dependency, khả năng tái tạo, bản chuẩn bền vững, hash, đường dẫn còn dùng và nhu cầu của lượt tiếp theo. |
| RETAIN | Giữ cache còn tăng tốc cho task tới, source chưa tích hợp, candidate đang review, file riêng, binary ghim, oracle, log/probe độc nhất, gói chờ nghiệm thu, căn cứ quyết định, manifest, report B, finding, lệnh/kết quả và receipt còn giá trị truy vết. |
| OWNER-APPROVAL | Đưa dữ liệu người dùng, thao tác mở rộng quyền hoặc hủy bản duy nhất có rủi ro mất thông tin ra khỏi danh sách tự dọn. Chỉ chuyển Owner khi thật sự cần quyết định đó. |

1. Xác nhận người tạo, đường dẫn thật của target/build theo cấu hình Cargo, quyền sở hữu của CP, lượt B đã trả, tiến trình và file lock. Đối chiếu manifest, input private, receipt, downstream, recovery, bài thử Owner và khả năng chạy offline kế tiếp. Ưu tiên dùng lại cache tương thích. Chỉ cấp target riêng cho ca cần cách ly. Không đặt ngưỡng cứng hoặc mặc định chạy `cargo clean`.
2. Chỉ xóa đúng đích đã kiểm trong vùng được cấp. Resolve tuyệt đối, kiểm cả thư mục cha, symlink, junction, reparse, mount và checkout lồng nhau trước khi xóa cây. Trên Windows dùng thao tác PowerShell native với `-LiteralPath`. Loại root, Git metadata, temp/cache toàn máy, branch, worktree và kho evidence nguyên khối. Lịch sử trước chuyển đổi có nhiệm vụ bảo trì riêng.
3. Giữ mục chưa chắc chắn hoặc đang bận, ghi lý do/mốc xét lại rồi dọn các mục an toàn khác. Lần chạy lại kiểm trạng thái thật. Đối chiếu HEAD, index, source, input giữ lại và link/hash trước/sau. Nếu hậu kiểm lỗi hoặc còn review thì giữ tài nguyên liên quan.
4. Ghi **một dòng** trong receipt hoặc PLAN về kết quả, đường dẫn/nhóm đã dọn, dung lượng đo được và phần giữ/lý do. Phân biệt byte logic và chênh lệch trống ổ đĩa. Ghi rõ khi không có mục đủ điều kiện.

Giữ báo cáo theo revision và đầu vào cần tái lập. Ghim artifact bàn giao ở đường dẫn bền vững trước khi dùng lại target. Chọn lọc các đầu vào ngoài Git khi cần snapshot. Kiểm khả năng đọc lại trước khi loại bản trùng. Giữ bằng chứng gốc nếu đường dẫn canonical còn được ghim.
