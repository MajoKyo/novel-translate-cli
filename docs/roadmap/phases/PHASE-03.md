# PHASE 03 — REVISION, TRẠNG THÁI VÀ NGỮ CẢNH ĐÃ DUYỆT

> Kế hoạch cập nhật ngày 12/12/2026 · [Bối cảnh kế hoạch ban đầu](#p03-plan-review) · [Mẫu chương](#p03-draft-template) · [Skill chung và riêng](#p03-skill-format) · [Phạm vi công bố](#p03-skill-privacy).

> [Task và checkpoint](#p03-schedule) dùng [quy trình triển khai và review](../../workflows/DEVELOPMENT.md). Ghim đầu vào theo revision.

> Áp dụng [quy trình Git](../../workflows/GIT.md). Consumer ngoài phase nhận CP code sau merge và hậu kiểm, hoặc manifest và B review của CP private. Đối chiếu [bảng mốc chính](../ROADMAP.md#phase-status), [phạm vi đã thực hiện](../ROADMAP.md#current-progress) và lịch sử PR/commit trên `rewrite/rust` (cùng `PLAN.md` cục bộ nếu có) khi nhận việc.

> **Đã gộp 8/8 checkpoint (`P03-CP01..CP08`) — chờ Owner nghiệm thu thủ công M3.** Xem [bảng bàn giao M3](../ROADMAP.md#m3-handoff). Đặc tả và ADR đã duyệt là căn cứ cho hành vi Rust.
>
> Giữ yêu cầu Q08 đã bổ sung ở P00-T01-r02 sau finding F03. T12/AC12/TC12 phải kiểm gắn lại đơn vị nguồn khi marker thiếu hoặc trùng, gồm nhiều đích ứng viên, giữ byte sửa tay và tạo revision chờ Review khi xác nhận.

## 1. Thông tin phase

| Thuộc tính | Nội dung |
|---|---|
| ID / milestone | P03 / M3 |
| Tên | Revision, trạng thái và ngữ cảnh đã duyệt |
| Trạng thái | Đã gộp đủ 8/8 checkpoint (`P03-T01..T15`) tới `3ef96a37`; chờ Owner xác nhận thủ công `P03-UT01`–`P03-UT04` để chốt đóng M3. |
| Đầu vào | Workspace Rust, snapshot/mapping, BlockID/SourceRange, kho file, migration và writer/CAS từ M2 |
| Giao diện | UI-04 Editor Nhật–Việt và CLI `terms list/confirm`. UI duyệt nhóm hoàn thiện ở Phase 06. |
| Phân rã | 5 gói, 15 task, 8 checkpoint |
| Nhánh | Nhánh mục đích từ `rewrite/rust` (`feat/...`, `fix/...`, `refactor/...`, `test/...`, `docs/...`) theo [quy trình Git](../../workflows/GIT.md#git-checkpoint). |
| Vai trò | Mô hình A/B (A triển khai và điều phối) hoặc O/A/B (O điều phối, A được phân công triển khai); Model B độc lập review theo [quy trình](../../workflows/DEVELOPMENT.md). |

Xem [roadmap chung](../ROADMAP.md), [phạm vi Bước 9](../../design/IMPLEMENTATION_ROADMAP_STEP9.md#phase-03) và [quy tắc repo](../../../AGENTS.md). Hồ sơ chi tiết ở máy người dùng theo quy tắc tài liệu nội bộ.

<a id="p03-plan-review"></a>

### 1.1. Bối cảnh kế hoạch ban đầu (sáu điểm đã rà trước khi triển khai)

**Căn cứ lịch sử trước triển khai:** Toàn bộ 8/8 checkpoint (`P03-CP01..CP08`) đã triển khai và gộp vào `rewrite/rust` tới `3ef96a37` (xem [bảng bàn giao M3](../ROADMAP.md#m3-handoff)); phần dưới đây giữ nguyên làm căn cứ đối chiếu.

**Đầu vào đã có.** Owner chốt [M2 ngày 12/12/2026](../ROADMAP.md#m2-handoff) tại [#43](https://github.com/MajoKyo/novel-translate-cli/pull/43). Mốc đối chiếu là [`19276d63`](https://github.com/MajoKyo/novel-translate-cli/commit/19276d631c191949e415f3216ec18b8be3960cca) trên `rewrite/rust`. Mã ứng dụng gồm cập nhật thư viện ở [#44](https://github.com/MajoKyo/novel-translate-cli/pull/44). [#24](https://github.com/MajoKyo/novel-translate-cli/pull/24) bổ sung Spec Kit. Dựng bản sao workspace schema v5 bằng dữ liệu mẫu. Kết quả kiểm M2 chỉ xác nhận đầu vào.

**Thứ tự đề xuất.** Làm [CP01](#p03-cp01) trước để lưu một lần sửa, đóng ứng dụng rồi mở lại đúng lịch sử. Tiếp theo ưu tiên [CP02](#p03-cp02) để người dùng thử Editor Nhật–Việt sớm. [CP03](#p03-cp03) cũng đủ điều kiện sau CP01. Các bước còn lại theo [bảng phụ thuộc](#p03-checkpoints).

| Điểm cần review | Câu hỏi cần trả lời bằng ca kiểm | Việc liên quan | Tiêu chí và ca đối chiếu |
|---|---|---|---|
| 1. Lưu bản dịch và lịch sử | Hai tập trùng tên chương, hai lần lưu cùng bản nền hoặc mất phản hồi sau khi ghi. Khi mở lại, làm sao biết đúng bản hiện hành và đủ lịch sử? | [T01](#p03-t01), [T02](#p03-t02) · D01–02 · [CP01](#p03-cp01) | AC01–02 · [TC01–02](#p03-case-save) |
| 2. Editor và Markdown cùng sửa | Nếu tệp đổi sau khi xem trước, bản nháp, nội dung trên đĩa và bản đã lưu được giữ ở đâu? Khi nào được ghép hoặc gắn lại đoạn? | [T03](#p03-t03), [T11](#p03-t11), [T12](#p03-t12) · D02 · [CP02](#p03-cp02) | AC03, AC11–12 · [TC03](#p03-case-sync), [TC11–12](#p03-case-editor) |
| 3. Nhập lại EPUB, chia hoặc gộp chương | Cùng chữ nhưng đổi ảnh, đổi ngữ cảnh hoặc câu Việt đã đảo thứ tự. Đoạn nào được dùng lại, đoạn nào phải đối chiếu và vì sao? | [T14](#p03-t14) · D08 · [CP07](#p03-cp07) | AC14 · [TC14](#p03-case-reuse) |
| 4. Skill chung, quy ước riêng và thời điểm | Hai bộ dùng chung thư viện nhưng xưng hô khác nhau. Cách nào áp dụng cho từng cặp, bí danh và cảnh hồi tưởng? Nếu thư viện đổi, cần rà những đoạn nào? | [T04](#p03-t04), [T05](#p03-t05), [T06](#p03-t06), [T07](#p03-t07) · D03–05 · [CP03](#p03-cp03), [CP04](#p03-cp04) | AC04–07 · [TC04–07](#p03-case-context) |
| 5. Duyệt thuật ngữ và phục hồi | Một trong mười mục đã đổi. Sau khi chọn lại chín mục, ứng dụng bị ngắt lúc thay tệp. CLI báo gì và lúc nào cả nhóm mới có hiệu lực? | [T08](#p03-t08), [T09](#p03-t09), [T10](#p03-t10), [T13](#p03-t13) · D06–07 · [CP05](#p03-cp05), [CP06](#p03-cp06) | AC08–10, AC13 · [TC08–10](#p03-case-approval), [TC13](#p03-case-cli) |
| 6. Bàn giao M2 và nâng workspace | [T28/CP15](PHASE-02.md#p02-m2) đã chốt. Nếu nâng cấp hoặc lưu bị gián đoạn, bản cũ có còn mở được và các tập độc lập có còn nguyên? | [T15](#p03-t15) · [CP08](#p03-cp08) | AC15 · [TC15](#p03-case-integration), [UT01–04](#p03-user-test) |

**Yêu cầu cho lượt review kế hoạch.** Đối chiếu từng dòng với [các quyết định còn mở](#p03-decisions), [tiêu chí nghiệm thu](#p03-acceptance) và mã M2. Với mỗi lỗi, ghi mức ảnh hưởng, vị trí, tình huống tái hiện, dữ liệu có thể sai hoặc mất, cách sửa và ca kiểm còn thiếu. Nêu rõ điểm nào chặn CP01, điểm nào có thể chốt trước checkpoint phụ thuộc. Tách yêu cầu đã duyệt khỏi phương án đề xuất. Lượt này chỉ review kế hoạch. Mỗi checkpoint triển khai vẫn cần review độc lập trên bản tích hợp.

**Phạm vi M3.** Editor Nhật–Việt, lịch sử, đồng bộ, xử lý ngữ cảnh và hai lệnh `terms list`, `terms confirm --file <json>`. Màn quản lý Skills và duyệt theo nhóm UI-10 thuộc [P06-T15](PHASE-06.md#p06-t15). Khi nối Editor, rà lại nhãn chờ của từng màn để tránh hứa sớm chức năng UI-10.

**Khi review phần Markdown**, đối chiếu [bản thảo chương](#p03-draft-template), [khung cho người mới](#p03-skill-empty), [mẫu đã điền](#p03-skill-example) và [cách chọn quy tắc](#p03-skill-resolve). Kiểm cả máy sạch với thư viện trống, hai bộ dùng chung một nguồn và [giới hạn dữ liệu được công bố](#p03-skill-privacy).

## 2. Mục tiêu và demo cuối phase

Sau M3, người dùng sửa bản dịch, xem lịch sử và đồng bộ bản thảo bên ngoài mà không mất sửa tay. Quyết định đã duyệt dùng đúng phạm vi và phiên bản. Nếu căn cứ đổi, người dùng thấy vùng cần kiểm lại. Phase 04 có thể ghim đúng revision, nguồn và ngữ cảnh khi nối Dịch–Review.

1. Mở bản sao workspace M2 đã nâng cấp và nạp bản nháp mẫu bằng công cụ thử M3. Vào Editor ở đúng đoạn, sửa câu và nhấn `Ctrl+S`. Mở lịch sử thấy cả bản cũ và bản mới chờ Review.
2. Đợi bản thảo Markdown được cập nhật. Sửa ngoài một đơn vị rồi đồng bộ. Dùng mẫu xung đột để xem bản nền, bản sửa tay và ứng viên. Thử gắn lại một marker thiếu/trùng từ danh sách đích ứng viên.
3. Dùng bộ thử T05 khởi tạo một bộ truyện khi chưa có Skill. Tiếp đó đăng ký thư viện tự sinh cho hai bộ. Xem trước bảng, cặp sai–đúng, mục Kanji và quy ước riêng. Xác nhận phần rõ rồi đối chiếu tệp gốc và bản do app tạo.
4. Qua CLI, chọn đúng nhóm thuật ngữ. Dùng bộ thử giả lập lỗi ghi Skill và mở lại. Đối chiếu trạng thái chờ đồng bộ và lần kích hoạt cả nhóm.
5. Đối chiếu cách gọi trong hai bộ dùng chung một thư viện, gồm cảnh hồi tưởng. Sửa quy tắc chung rồi kiểm tra phạm vi bị ảnh hưởng, phiên bản đã gửi và lý do chọn hoặc chờ làm rõ.
6. Đổi mapping hoặc nguồn trên bản sao. Kiểm đơn vị còn đủ căn cứ được dùng lại và trường hợp mơ hồ giữ lịch sử để đối chiếu.

Phần người dùng thao tác ở [mục 16.4](#p03-user-test). Case ngắt tiến trình, đối chiếu hash và migration dùng bộ kiểm ở mục 13.

## 3. Phạm vi

### 3.1. Phần triển khai và phần bàn giao

| Phase 03 thực hiện | Consumer tiếp theo |
|---|---|
| Revision bất biến, current/history, ba trục trạng thái, lưu sửa tay và đồng bộ Markdown | Phase 04 lưu nháp Dịch, ghim Review đúng revision và scope. |
| Căn cứ theo nguồn/version, dependency và occurrence, xác định vùng cần kiểm lại | Phase 04 đưa context vào request giả lập. Phase 06 nối luồng xử lý và truyền thay đổi đầy đủ. |
| Bộ thử Skill trống, thư viện Markdown chung, mẫu riêng sáu mục, nhân vật, xưng hô, đề xuất và lịch sử duyệt | Phase 04–05 ghim ngữ cảnh và kiểm ngân sách. Phase 06 nối Research, UI-10 và tiếp tục tác vụ theo quyền chạy. |
| Editor UI-04, CLI terms, phục hồi và nâng workspace Rust M2 | Phase 07 dùng revision và quy tắc hiệu lực cho kiểm sẵn sàng xuất. |

M3 dùng bản nháp, kết quả Review và nguồn đề xuất tự soạn để kiểm hành vi lưu/đọc. Gọi model, đo chất lượng Dịch, sửa tự động, Research và tiếp tục qua Coordinator thuộc các phase nhận. Định dạng workspace Rust nâng theo quy tắc M2. Xử lý workspace test Go cũ theo Q06.

<a id="p03-go-retirement"></a>

<a id="32-thay-dần-đường-go"></a>

### 3.2. Đối chiếu hành vi sau khi gỡ Go

**Bối cảnh đối chiếu.** [#29](https://github.com/MajoKyo/novel-translate-cli/pull/29) đã gỡ Go trên nhánh Rust. Bảng dưới ghi các khả năng phải đối chiếu với bản trước khi gỡ (`eea1d7fb`). Phase 03 ghi bằng chứng tương đương cho sửa tay, lịch sử, Markdown và ngữ cảnh. Quyền thay đổi `main` và phát hành thuộc Owner.

| Khả năng trước khi gỡ Go | Mốc đánh giá bản Rust | Căn cứ cần đối chiếu |
|---|---|---|
| Lệnh chạy, TUI, script và CI | M1 có shell. M8 có CLI/TUI nghiệp vụ, M9 kiểm bản phát hành. | Điểm vào, hành vi lệnh, mã thoát và nền tảng. |
| Workspace, nhập EPUB và cây nguồn | M2 | Tạo, nhập, mở lại và đọc đúng nguồn trước và sau khi nâng workspace. |
| Revision, Markdown, Skills và xưng hô | M3, rồi consumer Dịch–Review/Research ở M4–M6 | Sửa tay, đọc lại, duyệt, phục hồi và các đường gọi từ consumer. |
| Chạy model, hàng đợi, Research, repair | M4–M6, đối chiếu chất lượng và recovery ở M9 | Kiểm quyền chạy, ngân sách, điểm chờ, sử dụng thực và dữ liệu sau lỗi. |
| Ảnh, preview, xuất, đóng gói | M7–M9 | Kiểm reader và artifact Rust. Kiểm Docker, CI, hướng dẫn và bản phát hành trong môi trường chỉ có Rust. |

Giữ nguyên dữ liệu và lịch sử người dùng. Bằng chứng gồm chức năng, caller, ca nghiệm thu Rust và các phần chưa được xác minh.

Theo dõi [GO-FINAL](../ROADMAP.md#go-retirement-plan) riêng sau M9.

## 4. Điều kiện bắt đầu

[P03-T01](#p03-t01) đã có đầu vào từ [P02-T09](PHASE-02.md#p02-t09) thuộc CP05. [P03-T14](#p03-t14) đã có [P02-T10](PHASE-02.md#p02-t10) thuộc CP06, còn phụ thuộc T01–04 của Phase 03. Với [P03-T15](#p03-t15), điều kiện [M2](../ROADMAP.md#m2-handoff) đã đáp ứng. Phải hoàn thành T01–14 và kiểm tích hợp trước khi nghiệm thu M3.

Cổng mở task là danh sách **Đầu vào bắt buộc** ở §11 và [bảng phụ thuộc chung](../PARALLEL_TASKS.json). Các nhắc tới M2–M8 trong giải thích kỹ thuật chỉ nguồn gốc chức năng; không tự thêm điều kiện chờ toàn phase ngoài danh sách này. Điều kiện đóng phase tại §15 và task tích hợp cuối vẫn giữ đầy đủ.

Trước khi triển khai, A xác minh [tiến độ hiện hành](../ROADMAP.md#current-progress), lịch sử PR/commit đã gộp (cùng `PLAN.md` cục bộ nếu có), phiên bản spec/ADR, hợp đồng và kết quả B của từng đầu vào, kể cả phạm vi miễn do Owner xác nhận tại M2. Ngoại lệ của M2 không áp dụng cho M3. Ghi rõ quyết định §6 còn mở; chốt và review trước consumer. Hợp đồng, fixture và dữ liệu giả chỉ chứng minh phạm vi đã kiểm; ghép với producer thật và chạy lại ca liên quan trước nghiệm thu.

Windows x64 theo M1 là target bắt buộc hiện hành. Linux/WSL có lượt nền tảng riêng theo kế hoạch hiện hành; chưa có bằng chứng thì ghi chưa xác minh, không tự suy Windows Đạt thành Linux Đạt. Không gọi model trả phí trong CI.

## 5. Đặc tả và quy tắc phải giữ

| ID | Nguồn |
|---|---|
| S-Q | [36 quyết định đã chốt](../../spec/DESIGN_DECISIONS_36.md) |
| S-DATA | [Dữ liệu, revision và trạng thái](../../spec/DATA_MODEL_STATE_SPEC.md) |
| S-SKILL | [Skills và duyệt thuật ngữ](../../spec/SKILLS_GLOSSARY_SPEC.md) |
| S-ADDRESS | [Xưng hô và ngữ cảnh](../../spec/ADDRESSING_CONTINUITY_SPEC.md) |
| S-TRANS | [Giai đoạn Dịch](../../spec/TRANSLATION_STAGE_SPEC.md) |
| S-INPUT | [EPUB đầu vào](../../spec/EPUB_INPUT_SPEC.md) |
| S-TUI | [Hợp đồng TUI/CLI](../../spec/TUI_CLI_SPEC.md) |
| S-SEC | [Bảo mật](../../spec/SECURITY_SPEC.md) |
| D-DATA | [Bước 6 — Kiến trúc dữ liệu](../../design/DATA_ARCHITECTURE_STEP6.md) |
| D-MODULE | [Bước 4 — Module và ownership](../../design/MODULE_DESIGN_STEP4.md) |
| D-UI | [Bước 8 — UI/UX](../../design/UI_UX_DESIGN_STEP8.md) |
| D-ROADMAP | [Bước 9 — Roadmap](../../design/IMPLEMENTATION_ROADMAP_STEP9.md) |
| R-REVIEW | [Quy trình điều phối và review (A/B, O/A/B)](../../workflows/DEVELOPMENT.md) · [Spec Kit](../../workflows/SPEC_KIT.md) |
| R-REPO | [Quy tắc repo](../../../AGENTS.md) |

Qxx là quyết định xx trong S-Q. Chốt schema, kiểu và tên API theo use case. Giữ các bất biến sau khi chọn kỹ thuật.

- **Q07–08.** Revision bất biến, có base/author/lý do/range. Lưu sửa tạo revision mới chờ Review. DB công bố qua generation. Markdown có base hash và marker từng đơn vị. Sau lỗi dựng file, revision đã commit còn đọc được và công việc dựng file chờ tiếp.
- **Q09–10.** Chất lượng gắn revision, hiệu lực gắn căn cứ, thực thi gắn tác vụ. Đổi một trục giữ hai trục còn lại. Ghi toàn bộ context/quy tắc cung cấp. Nếu chưa chứng minh ảnh hưởng cục bộ, giữ phạm vi cả lượt. Quy tắc mới đối chiếu thêm occurrence index.
- **Q11–12.** Skill riêng có version và sáu mục. File hiện có được xem trước theo ba nhóm đọc được, cần làm rõ và ghi chú. Chỉ quy ước người dùng xác nhận và quyết định đủ căn cứ mới thành quy tắc chính thức. Lọc đúng scope và ưu tiên quy tắc riêng đã duyệt. Xung đột bắt buộc cùng hiệu lực có lý do và hai nguồn.
- **Q13–15.** Thay đổi ngoài rõ ràng có version mới và áp dụng cho phần chưa gửi. Lượt đã gửi giữ context đã dùng. Gom đề xuất theo nguyên ngữ tra cứu, nghĩa/thực thể và phạm vi. Duyệt đúng danh sách/version đã chọn. Chờ đồng bộ chưa kích hoạt. Cả nhóm chỉ active sau khi file và căn cứ được đối chiếu.
- **Q16.** Xưng hô có chiều, mốc truyện và vị trí độc giả biết là hai căn cứ riêng. Alias hoặc người nghe mơ hồ giữ chưa xác định. Chỉ chọn sự kiện được biết tại vị trí đang dịch.
- **Q03–04.** Đổi mapping không làm mất đơn vị còn phù hợp. Đổi snapshot chỉ tái dùng khi match duy nhất vị trí và kiểm đủ text/protected resources/dependencies. Giữ đơn vị nguyên hoặc đưa về xử lý lại khi bản Việt không tách an toàn.

<a id="p03-decisions"></a>

## 6. ADR và điểm còn mở

Nhận writer, CAS, object verification và fail-closed từ M2 theo [ADR-002](../../decisions/ADR-002.md) và [ADR-004](../../decisions/ADR-004.md). Dùng [ADR-003](../../decisions/ADR-003.md) cho source identity/range và [ADR-008](../../decisions/ADR-008.md) cho ranh giới use case, lỗi và CLI. M3 mở rộng phần có consumer.

| ID | Lựa chọn cần ghi và kiểm | Owner / hạn |
|---|---|---|
| P03-D01 | DB-04. So lưu nội dung trong SQLite, tham chiếu tệp bất biến và phương án kết hợp. Với mỗi phương án, kiểm tính nhất quán khi lỗi, đọc lại lịch sử, dung lượng và nâng schema v5. Chốt khóa, phạm vi, tham chiếu và chuyển trạng thái. | T01 trước lưu revision. |
| P03-D02 | ADR-004. Chốt [cú pháp bản thảo](#p03-draft-template), liên kết mã với vùng nguồn, phiên bản tương thích, định danh yêu cầu và tác vụ dựng file, hash nền/đích. Chống ghi lùi, giữ tệp đổi sát lúc thay và phục hồi khi mất phản hồi. | T02 trước dựng file, T03 trước đồng bộ hai chiều. |
| P03-D03 | DB-17. Chốt loại cạnh, ID hợp lệ và phạm vi, phiên bản căn cứ, occurrence lookup và điều kiện lan truyền. Kiểm edge sai, cycle và lượt chưa chứng minh cục bộ. | T04 trước schema/engine dependency. |
| P03-D04 | Chốt [mẫu riêng v1](#p03-skill-empty), cú pháp nhập, tương thích phiên bản, nơi lưu đăng ký cục bộ và lựa chọn từng bộ. Đánh giá khai báo YAML tùy chọn, phân loại theo đoạn và giới hạn đọc kho lớn. Mở TD-16 khi có consumer extension thật. | T05 trước template/import. |
| P03-D05 | Chốt cách liên kết nhân vật, bí danh, cảnh, mốc truyện và mức tiết lộ. Kiểm [ưu tiên riêng/chung](#p03-skill-resolve), nguồn gốc, điều kiện thiếu dữ liệu, ngoại lệ và xung đột bắt buộc. | T06/T07 trước resolver. |
| P03-D06 | Chốt kho đề xuất chung, khóa gom, xác minh evidence, version khi sửa lựa chọn và replay occurrence. | T08 trước nhận bốn loại nguồn. |
| P03-D07 | DB-16. Chốt intent theo nhóm, base/target hash, cách giữ đúng bytes file bị thay trên Windows, đối chiếu/replay và activation CAS. Đối chiếu từng trạng thái với JSON, mã thoát và việc cần làm tiếp theo trong ADR-008. Nêu phần chưa có hợp đồng trước khi chốt. | T09 trước preflight/intent, T10 trước ghi file, T13 trước CLI result. |
| P03-D08 | Chốt reuse qua mapping/snapshot, nguyên đơn vị, xử lý target không tách được, nguồn gốc từng đơn vị, điều kiện hiệu lực và lý do từ chối khi chỉ một căn cứ thay đổi. | T14 trước write path reuse. |

A ghi phương án, bằng chứng và giới hạn vào ADR tương ứng, theo [lịch DB/TD](../ROADMAP.md#decision-schedule) và [các mục ADR còn mở](../ROADMAP.md#adr-followups). Quy tắc giải quyết trạng thái/quyền sản phẩm theo đặc tả. Test fixture đối chiếu schema và IO trước khi thêm adapter mới. W7 event durable, điều phối và ngân sách giữ owner sau M3.

**Điểm cần đối chiếu trong mã M2.** [Định danh ở trình đọc](../../../crates/nt-tui/src/import_commands/reading.rs) dùng `BookEntryId` theo vị trí và có dòng thiếu block. [Đường ghi generation](../../../crates/nt-storage/src/generation.rs) tính dấu vân tay từ bộ truyện, mã thao tác, generation và danh sách object. [Đường ghi nhập tập](../../../crates/nt-storage/src/import_writer.rs) cũng cập nhật generation hiện hành. T01–02 cần chứng minh cách giữ đúng định danh nguồn và dữ liệu của cả hai luồng khi bổ sung nội dung revision. Đối chiếu [xử lý phím](../../../crates/nt-tui/src/input.rs) và [mốc trên màn hình chờ](../../../crates/nt-tui/src/navigation/screen.rs) khi làm T11–12.

## 7. Thiết kế triển khai

### 7.1. Owner và dữ liệu

| Thành phần | Sở hữu |
|---|---|
| `nt-domain` | Revision/state, rule scope, cách ghép và kiểm range, điều kiện duyệt, quy tắc xưng hô/context thuần. |
| `nt-application` | Save/SyncDraft, đọc lịch sử, tạo/giải context, nhận đề xuất, preflight/confirm/sync Skill và xét lại hiệu lực. Định nghĩa port khi có caller. |
| `nt-storage` | Migration, row/file IO, revision store, index persistence, generation, job/intent và kiểm hash. Watcher là tín hiệu cho use case. |
| App và `nt-tui` | App nối adapter và CLI. TUI giữ draft/focus/lựa chọn, hiển thị trạng thái và so sánh. Cùng gọi application. |

Schema thêm từng cụm có consumer. Cụm revision giữ lineage, unit ranges, body/ref, author, events và current view. Cụm context giữ versions, provenance, cạnh phụ thuộc/ngược, occurrences và trạng thái cần kiểm. Cụm approval giữ candidate versions, danh sách đã chọn, intent/file fingerprints và kết quả activation. Dữ liệu read model nhất quán theo generation. Giữ chiều phụ thuộc M2.

### 7.2. Revision và bản thảo ngoài

1. Save nhận base revision/generation và thay đổi theo unit. Kiểm đúng source/version, author và transition. Hoàn tất object bất biến trước DB nếu D01 dùng file.
2. Writer công bố revision, current, history, dependency liên quan và job dựng Markdown trong một generation. ACK nói rõ revision đã lưu và tình trạng dựng file.
3. Job dùng base/target hash và marker để so file thật trước khi ghi. Nếu đã dựng đúng, hoàn tất job idempotent. Nếu file đã đổi, giữ bytes và chuyển qua đồng bộ. Parse/ghi file nằm ngoài transaction.
4. Đồng bộ đọc file ổn định, kiểm hash và so nền/current/bản người dùng. Nhập sửa xác định được thành revision sửa tay. Ghép phần tách biệt khi nền đúng. Marker mơ hồ hoặc sửa chồng có ca đối chiếu và lựa chọn rõ.
5. Nếu Editor còn bản nháp, giữ riêng cả nội dung chưa lưu và revision nền của lần sửa. Nếu current đã tiến thêm sau khi mở Editor, hiển thị thay đổi này trước khi ghi. Kiểm lại căn cứ sau lựa chọn của người dùng. Hủy hoặc phát hiện nền đổi thì giữ nguyên các bản để đối chiếu lại.

<a id="p03-draft-template"></a>

#### Mẫu Markdown của chương dịch

Ứng dụng tạo bản thảo từ revision đã lưu. Người dùng chỉ cần sửa phần chữ. Ví dụ dưới đây minh họa cú pháp đề xuất cho D02. Các mã thuộc dữ liệu thử.

```markdown
<!-- translation-format: 1 -->
<!-- chapter-id: ch-01 -->
<!-- base-revision: rev-03 -->
# Chương 1 — Sân ga

<!-- unit-id: u-01 -->
Trời vừa tạnh mưa.

<!-- unit-id: u-02 -->
“Cậu đến từ bao giờ thế?”
```

- T02 lưu hash của bản đã dựng và liên kết từng mã với bộ, tập, snapshot, phiên bản mapping và vùng nguồn trong workspace. Dòng trống hoặc xuống dòng trong lời thoại không tự tạo đơn vị mới. D02 chốt cách nhận diện marker, xử lý ký hiệu trùng với văn bản và đọc phiên bản cũ.
- T03 đối chiếu các mã với bản nền đã lưu trước khi nhập. Tệp sao từ chương khác, phiên bản chưa hỗ trợ hoặc marker mơ hồ phải giữ nguyên nội dung và chỉ rõ lý do. Với marker thiếu hoặc trùng, T12 cho xem các đích để gắn lại. Mở và lưu lại cùng nội dung không tạo revision thừa.
- Bản thảo và Skill có chức năng riêng. Chỉ đọc theo vai trò người dùng đã đăng ký. Nếu thư mục tra cứu chứa bản thảo hoặc Skill riêng của workspace, loại chúng khỏi chỉ mục chung và báo rõ cho người dùng.

<a id="p03-skill-publish"></a>

### 7.3. Duyệt và công bố Skill

1. Preflight danh sách ID/version/choice/scope đúng như người dùng chọn. Kiểm rule hiện hành, file nền, xung đột trong nhóm và dữ liệu bắt buộc.
2. Ghi intent bền vững cùng operation ID, base/target hashes và nhóm đã chốt. Khi đang chờ, các mục chưa active.
3. Dựng temp, kiểm nền, thay file theo cơ chế đã kiểm trên môi trường đích và giữ bản thực tế bị thay. So cả bản được giữ và file đích. Ca ghi ngoài chồng lấn giữ đủ ba phía.
4. Sau kiểm, revalidate version/scope và kích hoạt cả nhóm trong transaction. Ghi history và dependency ảnh hưởng. Nếu mất ACK/restart, đối chiếu intent/hash/version trước khi tiếp tục. Watcher nhận cùng operation để tránh kích hoạt lặp.

Context resolver đọc đúng phiên bản có hiệu lực và trả selection cùng provenance, vùng chưa rõ và danh sách cung cấp để lưu dependency. Kết quả dùng cho fixture M3 và Phase 04. Luồng tiếp tục tác vụ theo quyền chạy thuộc consumer sau.

<a id="p03-skill-format"></a>

<a id="74-nạp-file-skill-và-định-dạng-do-app-quản-lý"></a>

### 7.4. Mẫu Markdown và cơ chế Skill chung, Skill riêng

**Người mới có thể bắt đầu chỉ với EPUB.** Người đã có thư viện Markdown đăng ký một lần rồi chọn dùng cho từng bộ truyện. Mỗi bộ có một file quy ước riêng. Theo [đặc tả Skill](../../spec/SKILLS_GLOSSARY_SPEC.md) và [Q11–13](../../spec/DESIGN_DECISIONS_36.md#decision-11), hệ thống có hai phạm vi áp dụng.

| Phạm vi | Nguồn | Cách dùng |
|---|---|---|
| Chung | Hướng dẫn cơ bản đi kèm ứng dụng, nếu có | Bản phát hành có thể để trống thư viện. Khi cần minh họa, chỉ dùng nội dung tự soạn. |
| Chung | Tệp hoặc thư mục Markdown cá nhân | Đọc tại chỗ. Đăng ký một lần, sau đó mỗi bộ chọn những nguồn cần bật. Không sao chép cả thư viện vào từng workspace. |
| Riêng | Một tệp do app quản lý trong workspace, ví dụ `Skills/SKILL.md` | Lưu quy ước đã xác nhận cho đúng bộ, tập, chương, cảnh và mốc hiệu lực. ID và lịch sử thuộc từng bộ, kể cả khi tên tệp trùng nhau. |

<a id="hai-đường-nhập"></a>
<a id="p03-skill-start"></a>

#### Bắt đầu một bộ truyện

| Người dùng chọn | Ứng dụng thực hiện |
|---|---|
| **Bắt đầu ngay** | Tạo [khung sáu mục](#p03-skill-empty) khi cần. Cho phép bỏ trống cả sáu mục và tiếp tục khi chưa có thư viện. |
| **Thiết lập từng bước** | Hỏi bằng tiếng Việt về văn phong, cách trình bày lời thoại, kính ngữ và những tên muốn giữ. Cho bỏ qua câu chưa biết. Hiện bản xem trước để người dùng xác nhận. |
| **Dùng file có sẵn** | Nhận Markdown tự do, kể cả bảng người dùng tự soạn. [Xem trước ba nhóm](#p03-skill-sync) rồi tạo bản riêng ở đường dẫn mới. Giữ nguyên tệp nhập. |
| **Dùng lại quy ước** | Cho chọn từng quy ước từ bộ khác để xem trước như một lần nhập. Cần xác nhận lại phạm vi và nhân vật trong bộ đích. Không mang theo trạng thái duyệt, ID nội bộ hoặc dữ kiện tiết lộ của bộ nguồn. |

Các lựa chọn trên mô tả luồng sử dụng. M3 cung cấp thao tác đọc, khởi tạo, xem trước, xác nhận và chọn ngữ cảnh qua bộ thử. [P06-T15](PHASE-06.md#p06-t15) nối các thao tác vào UI-10. Không chặn nhập EPUB khi người dùng bỏ qua thiết lập Skill.

<a id="p03-skill-privacy"></a>

#### Phạm vi nội bộ và bản đưa lên GitHub

- Thư viện cá nhân, Skill riêng, bản dịch, cấu hình đường dẫn, chỉ mục, dữ liệu trích xuất, lịch sử duyệt và bản sao phục hồi chỉ lưu nội bộ. Đăng ký thư viện không cấp quyền đưa nội dung vào Git, gói cài đặt hoặc dữ liệu kiểm thử. Các bước [Dịch/Review](../../spec/TRANSLATION_STAGE_SPEC.md) chỉ dùng phần phù hợp của nguồn đã bật theo [quy tắc dữ liệu](../../spec/SECURITY_SPEC.md).
- Bản GitHub phải chạy được trên máy sạch, không cần tệp cá nhân. Chọn mặc định thư viện trống cho bản phân phối. Nếu cần minh họa, chỉ đưa vào một ví dụ hư cấu nhỏ do dự án tự viết, để người dùng chủ động chọn. Không lấy đoạn thật rồi đổi tên, dịch lại hoặc ẩn danh để làm mẫu.
- Trước khi công bố, kiểm danh sách và nội dung tệp sẽ commit, dữ liệu mô phỏng nhúng trong mã, tài nguyên đóng gói, log và tệp đính kèm CI. Loại cả tên tệp riêng, đường dẫn cá nhân, trích đoạn và chỉ mục suy ra từ dữ liệu thật. Chạy ca kiểm với thư viện trống và với dữ liệu tự sinh. Không dựa riêng vào `.gitignore`.

<a id="p03-skill-library"></a>

#### Đăng ký và chọn thư viện chung

1. Người dùng chọn tệp hoặc thư mục. Ứng dụng hiển thị danh sách Markdown, vai trò gợi ý, ngôn ngữ, điều kiện áp dụng và mục chưa đọc được. Người dùng có thể sửa phân loại và chọn tệp cần bật. Không yêu cầu đổi tên, di chuyển hoặc thêm phần khai báo vào file cũ.
2. Lưu đăng ký trên máy và lựa chọn bật/tắt theo bộ. Khi mở lại, nhận cùng nguồn và phiên bản. Tắt ở bộ A không đổi lựa chọn tại bộ B. Ghi nhận nguồn, hash và phiên bản cấu hình đã dùng để truy vết khi người dùng đổi cách phân loại hoặc bật/tắt. Không đăng ký trùng khi chọn lại cùng nguồn. Tệp mới phát hiện chỉ là gợi ý đến khi được chọn.
3. Tên file và nhãn bên trong chỉ hỗ trợ phân loại. Nội dung không thể tự bật, tự nhận quyền duyệt, đổi thứ tự ưu tiên hoặc cấp quyền thực thi. Một file có thể chứa nhiều vai trò. Giữ vai trò từng đoạn ngay cả khi đã phân loại cả file. Ví dụ một tài liệu có thể gồm hướng dẫn bắt buộc, đoạn minh họa và phần tham khảo.
4. Có thể gợi ý **hướng dẫn**, **tra cứu**, **ví dụ**, **phê bình**, **văn phong** hoặc **định dạng**. Tách lựa chọn dùng khi Dịch, Review hoặc cả hai. Chỉ dẫn có điều kiện cần đủ dữ liệu để kích hoạt. Ví dụ, quy tắc chỉ dành cho hội thoại không được dùng trong lời kể. Nếu thiếu điều kiện thì ghi lý do, yêu cầu làm rõ khi ảnh hưởng trực tiếp đến quyết định dịch.

**Đề xuất tùy chọn cho D04.** Người muốn tự khai báo có thể đặt phần đầu YAML như sau. Thư viện cũ vẫn dùng được khi thiếu phần này. Cấu hình đã xác nhận trong ứng dụng quyết định phạm vi sử dụng.

```yaml
---
name: Lời thoại học đường
version: "1.0"
type: guideline
languages: [ja-vi]
stages: [translation, review]
activation: contextual
tags: [dialogue, honorific]
---
```

D04 quyết định cú pháp hỗ trợ và giới hạn đọc. Nếu hỗ trợ YAML, chỉ đọc các trường dữ liệu đã quy định. Trường lạ, khai báo lỗi hoặc phụ thuộc chưa có phải hiển thị khi xem trước, giữ nguyên file và không cấp thêm quyền. Phiên bản do tác giả ghi không thay cho hash nội dung.

#### Cách đọc thư viện Markdown

Đọc UTF-8, hỗ trợ BOM đầu file và hai kiểu xuống dòng LF/CRLF. Tính hash trên bytes gốc. Đọc Markdown theo cấu trúc, nhận heading, đoạn văn, danh sách, bảng có header và khối code/quote. Giữ đoạn dẫn cần thiết cùng bảng hoặc ví dụ. Mỗi đoạn xem trước có tên file, heading và vị trí để mở lại. Link, HTML và khối code được đọc như nội dung. App không tự tải link hay chạy nội dung trong file.

| Dạng tài liệu cần hỗ trợ | Xử lý trong app |
|---|---|
| File hướng dẫn định dạng, phiên âm nguyên âm dài, kính ngữ và văn phong có cả bảng lẫn ví dụ | Giữ nhóm điều kiện, quy tắc và ví dụ. Chỉ coi hướng dẫn có nhãn rõ là hướng dẫn chung trong scope đã chọn. Phần còn mơ hồ giữ tham khảo hoặc cần làm rõ. |
| Mẫu vàng có nguyên tác, bản Anh, bản Việt và giải thích | Lưu theo từng mẫu hoàn chỉnh, gắn vai trò/ngôn ngữ của từng phần. Chọn mẫu phù hợp ngôn ngữ yêu cầu khi dựng context. |
| Cặp bản dịch sai và bản sửa trong guardrails/critique | Giữ nhãn sai/đúng, hai vế và giải thích cùng một đơn vị. Nếu không tách chắc, đưa cả đoạn về xem lại. Không đưa vế sai ra như mẫu nên dùng. |
| Bảng Hán–Việt, primer xưng hô và kho Kanji theo heading từng chữ | Giữ bảng hoặc mục tra cứu. Phân biệt phương án tham khảo với lựa chọn chính thức của bộ. Lập chỉ mục cục bộ để truy mục cần dùng. |

Bộ thử T05 dùng dữ liệu tự sinh, gồm tài liệu ngắn, tài liệu có nhiều vai trò và kho tra cứu lớn. D04 chốt giới hạn bằng phép đo, kiểm cả hai phía của ngưỡng. T07 tra theo đoạn hoặc mục từ, giữ nguyên các nhóm ví dụ được chọn. Chỉ chuyển phần liên quan cho bước chuẩn bị ngữ cảnh. Dữ liệu thật của người dùng không được dùng làm bộ thử.

<a id="đề-xuất-mẫu-v1-cho-skill-riêng"></a>
<a id="p03-skill-empty"></a>

#### Mẫu trống cho người mới

Khung này minh họa tệp riêng v1 do app tạo. Người dùng có thể chỉ viết một câu trong mục **Văn phong** rồi để trống phần còn lại. Không cần tự gán mã, viết YAML hoặc biết tiếng Nhật. Các dòng gợi ý trong chú thích chỉ để hướng dẫn, không tạo quy tắc hay đề xuất.

```markdown
<!-- skill-format: 1 -->
# Quy ước của bộ truyện

## Văn phong
<!-- Bạn muốn lời kể và lời thoại đọc như thế nào? -->

## Nhân vật và bí danh
<!-- Tên nào cần giữ nguyên? Nhân vật còn được gọi bằng tên nào? -->

## Thuật ngữ và danh hiệu
<!-- Từ gốc, cách dịch mong muốn và nghĩa trong truyện. -->

## Địa danh
<!-- Tên nơi chốn và cách viết bạn muốn dùng. -->

## Xưng hô
<!-- Ai nói với ai, xưng gì, gọi gì và bắt đầu từ cảnh nào? -->

## Ngoại lệ
<!-- Cảnh nào cần dùng cách khác với quy ước chung? -->
```

<a id="p03-skill-example"></a>

#### Mẫu đã điền cho một bộ hư cấu

Ví dụ minh họa kết quả sau khi người dùng xác nhận. App cấp mã và đối chiếu với nguồn. Khi soạn từ đầu, người dùng có thể nhập tên thông thường. Nếu tên trùng, cần chọn đúng người trước khi ghi liên kết.

```markdown
<!-- skill-format: 1 -->
# Sân ga mùa hạ

## Văn phong

### Lời kể
- ID: style-01
- Quy ước: Câu ngắn, giọng kể gần gũi. Giữ kính ngữ Nhật trong lời thoại.
- Phạm vi: Toàn bộ bộ truyện

## Nhân vật và bí danh

### An
- ID: char-01
- Tên gốc: アン
- Tên dịch: An
- Bí danh: An Nhỏ

### Minh
- ID: char-02
- Tên gốc: ミン
- Tên dịch: Minh

## Thuật ngữ và danh hiệu

### Vé mùa hạ
- ID: term-01
- Nguyên ngữ: 夏の切符
- Cách dịch: Vé mùa hạ
- Nghĩa/định danh: Vé dành cho thành viên câu lạc bộ đường sắt
- Phạm vi: Tập 1

## Địa danh

### Ga Mây
- ID: place-01
- Tên gốc: 雲駅
- Tên dịch: Ga Mây

## Xưng hô

### An nói với Minh
- ID: addr-01
- Người nói: char-01
- Người nghe: char-02
- Tự xưng: em
- Cách gọi: Senpai
- Hiệu lực từ: Lần đầu gặp nhau tại Ga Mây
- Độc giả biết từ: Tập 1, chương 1, cảnh 2

## Ngoại lệ

### Khi phát thanh ở sân ga
- ID: exception-01
- Quy tắc liên quan: addr-01
- Phạm vi: Tập 1, chương 3, cảnh 1
- Cách gọi: Trưởng ban
```

- Mỗi quy ước có ID ổn định khi đổi tiêu đề hay thứ tự. T05 nhận trường đã khai báo. T06 đối chiếu nhân vật, chiều giao tiếp, mốc trong truyện và vị trí người đọc biết. D05 chốt cách liên kết với cảnh và vùng nguồn. Không tự suy chiều ngược lại hoặc dùng thông tin của cảnh sau trong hồi tưởng.
- Mục trống không tạo dữ liệu. Một quy tắc đủ trường nhưng bỏ trống phạm vi hiển thị **Toàn bộ bộ truyện** trước khi xác nhận. Phạm vi đã nhập mà chưa đối chiếu được phải vào **Cần làm rõ**. Thuật ngữ thiếu nghĩa hoặc quy tắc thiếu người nghe cần làm rõ trước khi áp dụng.
- Phân biệt phiên bản cú pháp `skill-format`, hash tệp và phiên bản từng quy tắc. SQLite lưu căn cứ, phạm vi đã đối chiếu, người duyệt, phiên bản và lịch sử. Nội dung tự nhận “đã duyệt” trong Markdown không thay được xác nhận. Cú pháp minh họa sẽ chốt ở D04 và D05.

<a id="p03-skill-resolve"></a>

#### Cách chọn quy tắc cho từng đoạn

1. Lấy các nguồn đang bật cho bộ hiện tại. Lọc theo ngôn ngữ, bước Dịch/Review, loại đoạn, thực thể, chiều giao tiếp, phạm vi và hai mốc thời gian. Loại phiên bản đang chờ đồng bộ, đề xuất chưa duyệt và dữ kiện chưa tiết lộ.
2. Áp quy ước riêng đã duyệt đúng phạm vi trước hướng dẫn chung. Xét ngoại lệ đã xác nhận tại cảnh tương ứng. Tôn trọng nghĩa của nguyên tác. Hai chỉ dẫn bắt buộc còn hiệu lực cùng mức ưu tiên và mâu thuẫn thì chỉ rõ hai nguồn, chờ người dùng giải quyết phần phụ thuộc.
3. Chọn mục tra cứu và ví dụ phù hợp với phần dung lượng còn lại. Ví dụ khác cách dịch chỉ là minh họa. Giữ nhãn bản sai, bản sửa, ngôn ngữ và lý do. Không lấy một câu dịch trong ví dụ làm quyết định chính thức.
4. Trả ID, phiên bản, vị trí, lý do chọn hoặc loại và quan hệ phụ thuộc. Tách nội dung bắt buộc khỏi phần tùy chọn để Phase 04–05 lập yêu cầu và kiểm ngân sách. Không nạp toàn thư viện vào mỗi lượt. Khi thiếu căn cứ bắt buộc, trả lý do cụ thể.

**Ví dụ đối chiếu hai bộ.** Thư viện chung hướng dẫn giữ cách gọi “Senpai” cho `先輩` trong hội thoại. Một mẫu tham khảo dùng “anh”. Bộ A chưa có ngoại lệ nên dùng “Senpai”. Bộ B đã duyệt cách gọi “anh” cho một cặp từ cảnh 3 nên chỉ dùng “anh” khi đúng cặp và đúng mốc. Nếu xuất hiện hai hướng dẫn bắt buộc trái nhau và không có quy ước riêng giải quyết, đưa cả hai ra đối chiếu. Đổi thứ tự file không làm đổi kết quả.

<a id="p03-skill-sync"></a>

#### Xem trước, xác nhận và cập nhật

| Tình huống | Kết quả cần có |
|---|---|
| Đăng ký Skill riêng từ file có sẵn | Chụp hash, đối chiếu từng mục với vị trí gốc. Chia thành **Đọc được**, **Cần làm rõ**, **Giữ làm ghi chú**. Hiện phạm vi và chỉ lấy các quy ước người dùng xác nhận. |
| Tạo bản riêng lần đầu | Kiểm lại hash trước khi ghi. Nếu tệp nguồn đổi, xem trước lại. Nếu đích đã có, giữ nguyên và đi qua đồng bộ. Giữ file nhập và phần chưa chốt. Sau chuyển đổi, chỉ bản đã đăng ký làm Skill riêng mới là nguồn đồng bộ của bộ. |
| Người dùng sửa file đã đăng ký và bật | Sau khi tệp ổn định, đọc trọn và kiểm hash, phạm vi cùng ID nếu có. Theo Q13, thay đổi hợp lệ, rõ nghĩa tự áp dụng từ lượt chưa gửi tiếp theo. Với quy ước riêng, cùng ID tạo phiên bản mới, mục mới rõ ràng nhận ID mới. Thư viện chung không cần ID cho từng dòng. |
| File bị mất, đang ghi, ID trùng hoặc mất liên kết | Giữ bản hợp lệ gần nhất và dữ liệu đang sửa. Hiển thị phần khác biệt hoặc đường dẫn cần nối lại. Chặn đúng phần phụ thuộc chưa đủ căn cứ. Không tự chọn một mục khi có nhiều đích. |
| Thư viện chung đổi | Kiểm lại hash khi mở bộ, trước khi chọn ngữ cảnh và trước khi ghi. Mỗi bộ đang sử dụng nguồn đó đối chiếu phiên bản khi mở hoặc dùng tiếp. Chỉ đánh dấu vùng phụ thuộc cần kiểm lại, giữ bản dịch tay và lịch sử. Lượt đã gửi giữ phiên bản cũ. Không ghi sang workspace khác. |
| AI đề xuất thuật ngữ, nhân vật hoặc cách gọi mới | Đề xuất chỉ ở danh sách chờ của đúng bộ. Người dùng chọn hoặc sửa, xác nhận đúng nhóm và phạm vi. T09–10 chỉ cập nhật tệp riêng của bộ đó theo [§7.3](#p03-skill-publish). Nếu ghi thất bại, nhóm chờ đồng bộ và chưa có hiệu lực. Mở lại phải khôi phục đúng một lần. |

Thông báo thay đổi chỉ giúp phát hiện sớm. Kiểm hash vẫn bắt buộc khi bỏ lỡ thông báo. M3 kiểm các tình huống trên bằng dữ liệu tự soạn và kết quả mô phỏng. CLI `terms list` và `terms confirm --file <json>` dùng cho danh sách đề xuất. Việc chọn thư mục, chỉnh vai trò và duyệt nhóm trên giao diện thuộc [P06-T15](PHASE-06.md#p06-t15).

## 8. Dữ liệu, lỗi và phục hồi

| Tình huống | Kết quả cần giữ |
|---|---|
| Base revision/generation cũ | Từ chối ghi với lý do conflict, giữ draft. Đọc mốc hiện hành để so sánh. |
| DB đã lưu revision, dựng Markdown lỗi | Hiện **Đã lưu bản dịch, chờ dựng Markdown**. Giữ job và bản ngoài. Mở lại hoàn tất đúng job. |
| Marker thiếu/trùng hoặc gắn chưa rõ | Giữ nguyên byte sửa ngoài. Chỉ vùng mất liên kết và các đích ứng viên. Chỉ tạo revision sau xác nhận hợp lệ. |
| Editor và Markdown sửa cùng đơn vị | So bản nền, bản đang sửa và tệp thật. Giữ cả revision hiện hành nếu đã có một lần ghi khác. Hủy, mất tiêu điểm hoặc xem trước không ghi dữ liệu. |
| Skill đổi trong lúc ghi | Giữ file thực tế bị thay, đối chiếu base/user/target. Ghép phần riêng khi đủ căn cứ. Phần chồng giữ chờ xử lý. |
| Sau thay file nhưng chưa activation hoặc chưa ACK | Reopen tra operation/intent, kiểm hash và version. Kích hoạt cả nhóm đúng một lần hoặc báo conflict. |
| Rule hoặc nguồn đổi | Đánh dấu hiệu lực ở phạm vi phụ thuộc, giữ lịch sử chất lượng/revision. Chưa đủ căn cứ reuse thì báo vùng cần xử lý. |
| DB/file hỏng hoặc migration lỗi | Fail closed theo M2. Giữ mốc trước, backup và chẩn đoán đã lọc. |

Watcher không quyết định dữ liệu hợp lệ. Kiểm hash khi mở, trước ghi và khi dựng ngữ cảnh mới theo hợp đồng. Scope của lỗi/chẩn đoán đủ để biết đoạn, revision hoặc mục Skill cần xem. Bảo vệ key, đường dẫn cá nhân và nội dung ngoài fixture khi ghi log.

## 9. Phần TUI/CLI

| Phần | Hành vi cần thử | Task |
|---|---|---|
| UI-04 đọc nguồn và bản dịch | Hiện đúng đoạn Nhật–Việt, revision nền và ba trục trạng thái. Xem lịch sử giữ current. Giữ vị trí theo workspace/tập/document. | T11 |
| UI-04 sửa và lưu | Trong ô soạn, `1`–`4` và `/` là nội dung. `Enter` xuống dòng, `Ctrl+S` lưu theo base. Khi lỗi giữ draft, hiển thị ba phía và thao tác gắn lại vùng marker chưa rõ. | T12 |
| `terms list` | Liệt kê mục và phiên bản cần dùng để chọn. Đọc theo workspace hiện hành, trả kết quả phù hợp chế độ JSON. | T13 |
| `terms confirm --file <json>` | Parse ID/version/lựa chọn/phạm vi trước side effect. Gọi cùng preflight và publication. Trả đúng conflict, chờ sync hoặc đã kích hoạt. | T13 |

Màn rộng dùng hai vùng Nhật–Việt theo S-TUI, màn hẹp chuyển vùng giữ selection và draft. `Esc` quay lại theo focus và bảo toàn nội dung đang soạn. Khi yêu cầu lưu đang xử lý, event loop vẫn nhận phím và kết quả gắn đúng draft/base. Giao diện dùng ngôn ngữ dễ đọc. JSON dùng envelope của ADR-008 và trường của consumer D07. Chế độ không tương tác kết thúc hữu hạn và không tự duyệt thêm mục.

<a id="p03-schedule"></a>

<a id="10-lịch-task-song-song-và-checkpoint"></a>

## 10. Phụ thuộc và checkpoint

<a id="101-quyền-phụ-trách-của-chat"></a>

### 10.1. Điều kiện nhận đầu vào

CP04 bàn giao bộ chọn ngữ cảnh cho P04-T01. CP05 cung cấp luồng duyệt, CP02 cung cấp Editor. [Đầu vào M2](../ROADMAP.md#m2-handoff) đã sẵn sàng cho CP08. Quy tắc đọc/ghi, giao đầu ra và reviewer nằm trong [DEVELOPMENT](../../workflows/DEVELOPMENT.md). Hàng task trong [PARALLEL_TASKS.json](../PARALLEL_TASKS.json) là danh sách dependency để đối chiếu với thẻ §11.

<a id="p03-checkpoints"></a>

### 10.2. Checkpoint công bố sớm

Danh sách sau giữ ID của task và AC. Chọn CP theo dependency và bằng chứng trong [ROADMAP](../ROADMAP.md#current-progress) cùng lịch sử PR/commit đã gộp (và `PLAN.md` cục bộ nếu có). Chạy các ca bên dưới trên bản ghép, sau đó giao B [review một lượt cho cả CP](../../workflows/DEVELOPMENT.md#review).

Công bố ngay từng CP đủ điều kiện theo [Git](../../workflows/GIT.md). Áp dụng [Spec Kit](../../workflows/SPEC_KIT.md) theo cấp độ nhiệm vụ và [cleanup bắt buộc](../../workflows/GIT.md#checkpoint-cleanup) sau mỗi checkpoint. Khi cần đổi ranh giới CP, ghi lại mapping, bảo toàn AC và dependency, cập nhật graph và review trước khi áp dụng.

| Checkpoint | Phạm vi 1–3 task | Đầu vào checkpoint | Kiểm trên bản ghép trước commit/push | Tích hợp |
|---|---|---|---|---|
| <a id="p03-cp01"></a>P03-CP01 — Revision và outbox | [P03-T01](#p03-t01), [P03-T02](#p03-t02) | [P02-CP05](PHASE-02.md#p02-cp05) | P03-T01: V-01, V-02 trong phạm vi AC/TC của task; P03-T02: V-02 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp02"></a>P03-CP02 — Đồng bộ file và Editor | [P03-T03](#p03-t03), [P03-T11](#p03-t11), [P03-T12](#p03-t12) | [P03-CP01](#p03-cp01) | P03-T03: V-03 trong phạm vi AC/TC của task; P03-T11: V-07, V-11 trong phạm vi AC/TC của task; P03-T12: V-07, V-11 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu. V-11 phần Editor/sync thuộc T11/T12; các thao tác CLI terms và reuse còn thuộc CP06/CP07, toàn M3 ở CP08. V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp03"></a>P03-CP03 — Dependency và nạp Skill | [P03-T04](#p03-t04), [P03-T05](#p03-t05) | [P03-CP01](#p03-cp01) | P03-T04: V-04 trong phạm vi AC/TC của task; P03-T05: V-05 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp04"></a>P03-CP04 — Xưng hô và resolver | [P03-T06](#p03-t06), [P03-T07](#p03-t07) | [P03-CP03](#p03-cp03) | P03-T06: V-05 trong phạm vi AC/TC của task; P03-T07: V-05 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp05"></a>P03-CP05 — Candidate, approval và công bố Skill | [P03-T08](#p03-t08), [P03-T09](#p03-t09), [P03-T10](#p03-t10) | [P03-CP03](#p03-cp03), [P03-CP04](#p03-cp04) | P03-T08: V-05 trong phạm vi AC/TC của task; P03-T09: V-06 trong phạm vi AC/TC của task; P03-T10: V-06, V-08 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp06"></a>P03-CP06 — CLI thuật ngữ | [P03-T13](#p03-t13) | [P03-CP05](#p03-cp05) | P03-T13: V-09 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp07"></a>P03-CP07 — Reuse theo nguồn và mapping | [P03-T14](#p03-t14) | [P02-CP06](PHASE-02.md#p02-cp06), [P03-CP01](#p03-cp01), [P03-CP02](#p03-cp02), [P03-CP03](#p03-cp03) | P03-T14: V-10 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |
| <a id="p03-cp08"></a>P03-CP08 — Nghiệm thu M3 | [P03-T15](#p03-t15) | [M2 đã chốt](../ROADMAP.md#m2-handoff), [P03-CP01](#p03-cp01), [P03-CP02](#p03-cp02), [P03-CP03](#p03-cp03), [P03-CP04](#p03-cp04), [P03-CP05](#p03-cp05), [P03-CP06](#p03-cp06), [P03-CP07](#p03-cp07) | P03-T15: V-08, V-11, V-00 trong phạm vi AC/TC của task. Kiểm giao tiếp producer/consumer, stale/reopen khi có lưu dữ liệu.  Toàn §12–16, bài tự test và M3; V-00 cho code, B review đúng candidate. | A hoặc O tích hợp, B review. |

Cột kiểm chứng liệt kê V theo từng task: chạy toàn bộ AC/TC bắt buộc của task đó và ca giao tiếp/hồi quy đã có trong candidate. Với V là một suite dùng chung, ghi tên/số ca thực chạy thuộc scope trong handoff; không yêu cầu ca của task tương lai để đóng CP sớm và không ghi các ca chưa có là Đạt. Các manual scope được tách rõ ở hàng liên quan; CP cuối chạy trọn phase. V-00 là bốn kiểm tra Rust trong AGENTS, áp dụng đúng nội dung checkpoint. Ca chưa có consumer phải ghi chưa áp dụng và kiểm lại tại checkpoint nhận consumer; không dùng điều này để bỏ AC bắt buộc của task đang đóng. Vai trò điều phối (A hoặc O) tích hợp tại root và ghi mã CP/task cùng dòng tối giản `B review: Đạt` trên mô tả PR (cùng `PLAN.md` cục bộ nếu có). Kết quả B của task không tự thay review bản ghép checkpoint hoặc cổng cuối phase.

## 11. Thẻ task cho AI

Nhận một thẻ cùng mục 5–8, AC ở mục 12 và ca kiểm ở mục 13. Chia thay đổi theo các bước trong thẻ. Chỉ dùng tên module/bảng theo trách nhiệm khi đã chốt consumer. Bàn giao với đúng phần đã kiểm và điều kiện còn thiếu.

<a id="p03-t01"></a>

### P03-T01 — Revision lineage và ba trục trạng thái

- **Đầu ra.** Revision bất biến, lịch sử và chuyển trạng thái có điều kiện.
- **Đầu vào.** Dependency thực thi: [P02-T09](PHASE-02.md#p02-t09). Căn cứ kỹ thuật: Q08/10, S-DATA, P03-D01/DB-04. Chốt cách lưu body và migration trước schema.
- **Vùng sửa.** Domain revision/state, application đọc/lưu và storage theo lựa chọn D01.

1. Xác định revision ID, parent/base, workspace/tập/snapshot, unit ranges, author và lý do. Chốt nội dung lưu trực tiếp hay tham chiếu object đã verify. Giữ metadata của nguồn M2. Phân giải ID bền vững từ nguồn và phiên bản mapping. Không dùng tên chương, số thứ tự hoặc `BookEntryId` làm khóa lưu. Nếu thiếu block/range cần thiết, chặn lưu và nêu vị trí cần đối chiếu.
2. Thêm migration cho dữ liệu cần ở lát revision. Kiểm quan hệ scope/version bằng ca sai và đọc lại bằng connection mới. Dùng bản sao schema v5 với hai tập trùng tiêu đề. Đối chiếu ID và byte nguồn của cả hai tập sau lần ghi đầu tiên.
3. Định nghĩa sự kiện và điều kiện chuyển chất lượng, hiệu lực, thực thi. Giữ độc lập theo đúng đối tượng. Review được dùng trong fixture có ID/revision và căn cứ.
4. Lưu sửa tay thành revision mới chờ Review, giữ lineage và revision cũ. Dùng current của generation để đọc view. T02 bổ sung publish set và outbox.
5. Kiểm transition không đủ điều kiện và tổ hợp đã đạt trên r2, cần kiểm lại, tác vụ tạm dừng.

**Kiểm chứng.** P03-AC01, P03-TC01, V-01/V-02. B đối chiếu lịch sử trước/sau lỗi và quan sát từng trục.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T01 |
|---|---|
| Đầu vào bắt buộc | [P02-T09](PHASE-02.md#p02-t09). Nhận workspace/source map, writer/CAS và migration đã kiểm trong P02-T01–T09/P02-CP05. Đối chiếu [bản chốt M2](PHASE-02.md#p02-m2) và workspace schema v5. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Revision lineage/current/history và ba trục trạng thái dùng cùng source identity, transition lỗi giữ bản đã lưu. Owner đầu ra là A-P03-T01. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T01 giữ Domain revision/state, application đọc/lưu và storage theo lựa chọn D01. Phần chung do T01 giữ DB-04/revision schema, storage M2 giữ đường commit. |
| Kiểm thử riêng | P03-AC01 / P03-TC01, gồm các ca chi tiết §13.3. V-01, V-02. Đối chiếu Lịch sử/current/state đúng oracle. Lỗi giữ nguyên bản đã lưu. |
| Điểm tích hợp | [P03-CP01](#p03-cp01) — Revision và outbox. |


<a id="p03-t02"></a>

### P03-T02 — Generation cho revision và Markdown outbox

- **Đầu ra.** Lưu revision và job dựng bản thảo trong một generation. Mở lại phân biệt đã lưu với chờ dựng file.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01). Căn cứ kỹ thuật: T01, Q07–08, S-DATA, M2 writer/CAS, P03-D02 và ADR-004.
- **Vùng sửa.** Application save/projection, storage write set và IO file ngoài.

1. Chốt operation ID, expected base/generation và dữ liệu ghi cùng revision. Nếu D01 dùng object, hoàn tất và verify trước DB. Dấu vân tay của yêu cầu phải phân biệt mọi thay đổi có ý nghĩa, gồm phạm vi, phiên bản nguồn và mapping, bản nền, thứ tự đơn vị, nội dung, tác giả và lý do. Cùng mã thao tác nhưng khác dữ liệu phải bị từ chối.
2. Ghi revision/history/current, dependencies đi kèm, state và job dựng Markdown trong transaction. ACK phân biệt revision đã commit và tiến độ file. Kiểm stale/replay theo M2. Đối chiếu với đường ghi nhập tập. Khi hai thao tác cùng dùng một generation nền, chỉ một thao tác được tiến mốc. Lần thử lại trên nền mới phải giữ nguyên dữ liệu độc lập của thao tác đã thành công.
3. Dựng [Markdown chương](#p03-draft-template) theo phiên bản cú pháp, chapter ID, revision nền và marker từng đơn vị. Lưu hash bản đã dựng, so tệp thực và giữ bản sửa ngoài theo D02 trước khi thay.
4. Nếu IO lỗi, giữ job và báo đã lưu/chờ dựng. Khi reopen, xác minh file đích hoặc tiếp tục từ job. Chặn job cũ làm lùi file mới. T03 nhận trường hợp file có chỉnh sửa chưa nhập.
5. Chạy rollback và ngắt sau DB commit/trước file, sau file/trước xác nhận job. So số revision/current/job và hash thực.

**Kiểm chứng.** P03-AC02, P03-TC02, V-02. B kiểm mốc trước/sau bằng DB và file đọc lại.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T02 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01). Nhận revision representation và writer/file-before-DB M2. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Save revision nhận base generation, ghi body/current/dependencies và job projection có thể replay. Owner đầu ra là A-P03-T02. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T02 giữ Application save/projection, storage write set và IO file ngoài. Phần chung do T01 giữ revision, T02 giữ outbox/write set theo ADR-004. |
| Kiểm thử riêng | P03-AC02 / P03-TC02, gồm các ca chi tiết §13.3. V-02. Đối chiếu Reopen đúng revision và chạy lại job không tạo revision trùng hoặc ghi lùi. |
| Điểm tích hợp | [P03-CP01](#p03-cp01) — Revision và outbox. Consumer ngoài phase gồm [P04-T05](PHASE-04.md#p04-t05), [P05-T01](PHASE-05.md#p05-t01), [P07-T04](PHASE-07.md#p07-t04). |


<a id="p03-t03"></a>

### P03-T03 — Đồng bộ Markdown và so sánh ba phía

- **Đầu ra.** Nhập bản sửa ngoài thành revision khi xác định được đơn vị, giữ đủ dữ liệu khi cần người dùng xử lý.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01), [P03-T02](#p03-t02). Căn cứ kỹ thuật: T01–T02, Q08, S-DATA, D02. Marker/range nhận từ M2 và cách dựng T02.
- **Vùng sửa.** Use case sync, domain so/ghép đơn vị và adapter đọc file/kiểm hash.

1. Khi mở hoặc nhận tín hiệu file đổi, đọc bản hoàn chỉnh và kiểm lại hash/identity. Lấy base đã dựng, current và file người dùng. Chặn IO ngoài scope.
2. Kiểm loại file, phiên bản, marker, phạm vi và bản nền. Chỉ thay đổi xác định được mới tạo revision sửa tay chờ Review. Giữ vùng nguồn và tác giả. Đưa lỗi liên kết cho T12.
3. Ghép phần sửa khác đơn vị khi căn cứ khớp. Khi cùng đơn vị hoặc base không còn đối chiếu được, giữ cả ba phía và báo phạm vi. Preview không ghi.
4. Marker thiếu/trùng đưa vào trạng thái cần gắn lại và giữ byte gốc. Trả các vị trí/đích có thể gắn cho T12. Lựa chọn hợp lệ mới được tạo revision.
5. Đối chiếu lại file/generation trước commit, xử lý replay của lần sync hoặc outbox và giữ đủ bằng chứng sửa chồng. Nếu tệp đổi sau xem trước hoặc khi thay tệp, bảo toàn đúng bytes đã sửa ngoài, hủy lựa chọn cũ và đọc lại. Đối chiếu cả bản nháp chưa lưu ở T12.

**Kiểm chứng.** P03-AC03, P03-TC03, V-03. B thử sửa trong lúc đọc, conflict cùng đơn vị và marker mơ hồ bằng byte/hashes trước/sau.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T03 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01), [P03-T02](#p03-t02). Nhận base revision, source markers và projection identity. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | So base/user/current theo đơn vị, trả merge hợp lệ hoặc conflict/marker cần người dùng gắn lại, bảo toàn bytes. Owner đầu ra là A-P03-T03. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T03 giữ Use case sync, domain so/ghép đơn vị và adapter đọc file/kiểm hash. Phần chung do T02 giữ publication, T03 giữ sync/merge contract. |
| Kiểm thử riêng | P03-AC03 / P03-TC03, gồm các ca chi tiết §13.3. V-03. Đối chiếu So bytes, history và source ranges. Trả đúng vùng cần người dùng xử lý. |
| Điểm tích hợp | [P03-CP02](#p03-cp02) — Đồng bộ file và Editor. |


<a id="p03-t04"></a>

### P03-T04 — Dependency graph và occurrence index

- **Đầu ra.** Ghi căn cứ và xác định chính xác tập cần kiểm lại, gồm khi thêm rule mới.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01), [P03-T02](#p03-t02). Căn cứ kỹ thuật: T01–T02, Q09, S-DATA, D03/DB-17.
- **Vùng sửa.** Domain dependency, application xét hiệu lực và storage edge/index.

1. Chốt loại edge, ID, scope và version. Cho phép quan hệ giữa các tập đúng phạm vi trong cùng bộ. Từ chối đầu mút không có, sai loại hoặc sai bộ.
2. Ghi mọi context đã cung cấp, source ranges và cặp/mốc xưng hô. Trường model nói đã dùng chỉ là bằng chứng thêm. Ghi kết luận chương gắn đúng tập revision.
3. Tạo lookup ngược và index lần xuất hiện. Khi đổi một căn cứ, duyệt theo dependency, có visited set. Ghi lý do cho từng phạm vi bị ảnh hưởng. Đối chiếu danh sách ID và lý do trước/sau khi thu hẹp một quy tắc từ toàn bộ truyện xuống một tập. Kiểm cả phần mất hiệu lực và phần mới được áp dụng.
4. Khi thêm rule mới, tra occurrences và lọc hiệu lực/scope. Nếu chưa chứng minh vùng hẹp, giữ phạm vi cả lượt được cung cấp context.
5. Cập nhật hiệu lực qua generation. Giữ revision/chất lượng và phần độc lập. Ghi đầu ra để Phase 06 nối truyền sự kiện và tiếp tục tác vụ. Kiểm tác động khi tắt hoặc cập nhật nguồn chung. Chỉ đánh dấu vùng phụ thuộc trong bộ hiện hành. Bộ khác tự đối chiếu khi dùng tiếp.

**Kiểm chứng.** P03-AC04, P03-TC04, V-04. B so danh sách affected IDs với oracle có chuỗi nhiều cấp, cycle, rule mới và trường hợp không đủ bằng chứng thu hẹp.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T04 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01), [P03-T02](#p03-t02). Nhận revision IDs, generation và scope của M2/M3. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Dependency edges và occurrence index trả affected IDs kèm căn cứ, chặn edge sai loại/bộ. Owner đầu ra là A-P03-T04. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T04 giữ Domain dependency, application xét hiệu lực và storage edge/index. Phần chung do T01 giữ identity, T04 giữ DB-17/edge schema. |
| Kiểm thử riêng | P03-AC04 / P03-TC04, gồm các ca chi tiết §13.3. V-04. Đối chiếu Tập affected IDs đúng oracle và phần độc lập giữ nguyên. |
| Điểm tích hợp | [P03-CP03](#p03-cp03) — Dependency và nạp Skill. Consumer ngoài phase gồm [P04-T05](PHASE-04.md#p04-t05), [P05-T10](PHASE-05.md#p05-t10). |


<a id="p03-t05--skill-template-import-và-loại-nội-dung"></a>
<a id="p03-t05"></a>

### P03-T05 — Đăng ký thư viện chung và tạo Skill riêng theo mẫu

- **Đầu ra.** Đăng ký thư viện chung trên máy, cấu hình theo từng bộ, chỉ mục theo đoạn, khung trống và ví dụ hư cấu. Xem trước và tạo Skill riêng v1 sáu mục theo xác nhận.
- **Đầu vào.** Dependency thực thi: [P03-T04](#p03-t04). Căn cứ kỹ thuật: T04, Q11–13, S-SKILL, D04. Chỉ mở TD-16 khi có consumer thật.
- **Vùng sửa.** Domain Skill/rule, application preview/import và storage file/version.

1. Chốt hai phạm vi và các lựa chọn ở [§7.4](#p03-skill-format). Dùng được khi thư viện trống. Đăng ký nguồn tại chỗ, lưu vai trò và lựa chọn bật/tắt theo bộ. Kiểm đường dẫn trùng và tách tệp riêng, bản thảo khỏi thư viện chung.
2. Đọc thư viện tự do theo heading/bảng/list/fence. Giữ cặp sai–đúng, nhóm ví dụ và nhãn ngôn ngữ. Tách hướng dẫn, ví dụ và tham khảo theo nhãn rõ. Dựng chỉ mục cho tra mục Kanji. Trả phiên bản và các đoạn cho T07.
3. Tạo [khung trống](#p03-skill-empty) và đọc lại [bản có dữ liệu](#p03-skill-example). Kiểm trường theo loại, bỏ qua chú thích hướng dẫn, cấp ID ổn định. Xem trước ba nhóm cho tệp có sẵn. Phân biệt phạm vi bỏ trống với phạm vi chưa xác định.
4. Xác nhận đúng nội dung đã preview và đối chiếu lại hash. Tạo bản theo mẫu ở đường dẫn riêng bằng luồng tạo mới có kiểm hash. Nếu đích đã có, giữ nguyên file và báo cần đường sync ở T10. Ghi người duyệt, scope và history khi công bố. Ví dụ/tham khảo giữ vai trò riêng. Cùng một ví dụ xuất hiện trong thư viện chung và Skill riêng phải giữ nguồn và vai trò của từng lần xuất hiện.
5. Thử nhập lại, phiên bản chưa hỗ trợ, ID mơ hồ và kho lớn. Bàn giao bộ thử ngoại tuyến, dữ liệu xem trước và trạng thái bật/tắt cho P06-T15. Kiểm [phạm vi công bố](#p03-skill-privacy) trước khi chuyển mẫu hoặc log cho consumer.

**Kiểm chứng.** P03-AC05, P03-TC05, V-05. B kiểm preview/hash, file gốc, nội dung pha hướng dẫn/ví dụ, cặp sai–đúng và bộ tra cứu lớn tự sinh.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T05 |
|---|---|
| Đầu vào bắt buộc | [P03-T04](#p03-t04). Nhận dependency/version contract và hai đường nạp Skill ở §7.4. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Markdown chung giữ vai trò nội dung, Skill riêng trả preview theo D04 cùng source hash, confirm chỉ dùng preview còn khớp. Owner đầu ra là A-P03-T05. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T05 giữ Domain Skill/rule, application preview/import và storage file/version. Phần chung do T04 giữ deps, T05 giữ Skill format/import, T10 nhận publication cập nhật file. |
| Kiểm thử riêng | P03-AC05 / P03-TC05, gồm các ca chi tiết §13.3. V-05. Đối chiếu Đúng phiên bản, vai trò, scope, đoạn được lấy và bytes gốc. |
| Điểm tích hợp | [P03-CP03](#p03-cp03) — Dependency và nạp Skill. Consumer ngoài phase gồm [P06-T15](PHASE-06.md#p06-t15). |


<a id="p03-t06"></a>

### P03-T06 — Nhân vật, bí danh và xưng hô theo thời điểm

- **Đầu ra.** Entity và quy tắc xưng hô có chiều, hoàn cảnh và hai mốc đối chiếu.
- **Đầu vào.** Dependency thực thi: [P03-T04](#p03-t04), [P03-T05](#p03-t05). Căn cứ kỹ thuật: T04–T05, Q16, S-ADDRESS và D05.
- **Vùng sửa.** Domain identity/addressing và read model/căn cứ tối thiểu.

1. Lưu nhân vật theo ID. Alias đã xác nhận trỏ đúng entity. Alias mơ hồ giữ danh sách căn cứ và trạng thái chưa xác định.
2. Lưu người nói, người nghe, tự xưng/cách gọi, hoàn cảnh, đoạn áp dụng và phiên bản. Tách cặp A→B khỏi B→A và A→C. Đối chiếu mã, tham chiếu cảnh và ngoại lệ từ [mẫu riêng](#p03-skill-example).
3. So thời điểm trong truyện với khoảng hiệu lực. So vị trí đọc với bằng chứng độc giả được biết. Trong hồi tưởng dùng cả hai phép lọc. Kiểm cùng một bí danh ở hai cảnh có mức tiết lộ khác nhau, kể cả khi thứ tự đọc ngược với thứ tự sự kiện.
4. Chọn ngoại lệ đúng cảnh khi đủ căn cứ. Hội thoại, lời kể và trích dẫn giữ thông tin để phân biệt. Thiếu người nghe hoặc mốc không suy từ bản dịch chưa duyệt.
5. Ghi kết quả và rule version cho T07/T04. Đổi một chiều hoặc mốc chỉ ảnh hưởng phạm vi có quan hệ.

**Kiểm chứng.** P03-AC06, P03-TC06, V-05. B kiểm cùng cặp ở hồi tưởng và hiện tại, đảo chiều và alias mơ hồ.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T06 |
|---|---|
| Đầu vào bắt buộc | [P03-T04](#p03-t04), [P03-T05](#p03-t05). Nhận Skill entries, identity và occurrence provenance. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Nhân vật/alias/xưng hô được chọn theo người nói/nghe và mốc truyện, mơ hồ trả lý do chờ. Owner đầu ra là A-P03-T06. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T06 giữ Domain identity/addressing và read model/căn cứ tối thiểu. Phần chung do T05 giữ entry format, T06 giữ addressing contract. |
| Kiểm thử riêng | P03-AC06 / P03-TC06, gồm các ca chi tiết §13.3. V-05. Đối chiếu Chọn đúng rule ID/version hoặc lý do chưa xác định. |
| Điểm tích hợp | [P03-CP04](#p03-cp04) — Xưng hô và resolver. |


<a id="p03-t07"></a>

### P03-T07 — Context resolver và ưu tiên quy tắc

- **Đầu ra.** Context selection theo phạm vi với provenance, version và lý do chờ.
- **Đầu vào.** Dependency thực thi: [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06). Căn cứ kỹ thuật: T04–T06, Q09/12/16, S-SKILL/S-ADDRESS và D05.
- **Vùng sửa.** Domain/app resolver và hợp đồng read cho consumer Dịch–Review.

1. Nhận bộ truyện, phạm vi nguồn, ngôn ngữ, bước Dịch/Review, loại nội dung, thực thể và hai mốc. Theo [§7.4](#p03-skill-resolve), chỉ chọn nguồn đang bật và đoạn thỏa điều kiện. Khi thiếu dữ kiện kích hoạt, ghi rõ lý do.
2. Áp ưu tiên quy tắc riêng đã duyệt đúng phạm vi trước hướng dẫn chung. Lấy đúng mục tra cứu hoặc mẫu phù hợp từ chỉ mục T05. Giữ nhãn vai trò, ngôn ngữ và cặp sai–đúng. Chỉ đưa dữ kiện độc giả được biết tại vị trí tương ứng.
3. Nếu hai chỉ dẫn bắt buộc cùng hiệu lực mâu thuẫn, trả lý do và cả hai nguồn. Mục mơ hồ ảnh hưởng cách dịch đưa về làm rõ. Phân biệt thiếu căn cứ với xung đột bắt buộc. Ghi ID quy tắc, phiên bản, phạm vi, mốc truyện và mốc tiết lộ dùng để chọn hoặc loại.
4. Trả context có version/provenance và toàn bộ item được cung cấp để lưu dependency. Tách phần bắt buộc và tùy chọn để planner sau kiểm dung lượng.
5. Kiểm kết quả ổn định khi thứ tự file thay đổi. Scope không phù hợp, disabled/candidate/tương lai không trở thành quyết định chính thức.

**Kiểm chứng.** P03-AC07, P03-TC07, V-05. B đổi thứ tự input và đối chiếu tập selected/blocked, lý do và hai nguồn xung đột.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T07 |
|---|---|
| Đầu vào bắt buộc | [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06). Nhận entry versions, dependency graph và addressing rules. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Resolver trả tập mục thực dùng/provenance, ưu tiên quy tắc đúng scope, giữ conflict và lọc fact vượt mốc. Owner đầu ra là A-P03-T07. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T07 giữ Domain/app resolver và hợp đồng read cho consumer Dịch–Review. Phần chung do T04–T06 giữ đầu vào, T07 giữ context read contract. |
| Kiểm thử riêng | P03-AC07 / P03-TC07, gồm các ca chi tiết §13.3. V-05. Đối chiếu Selection/provenance đúng oracle, conflict nêu hai nguồn. |
| Điểm tích hợp | [P03-CP04](#p03-cp04) — Xưng hô và resolver. Consumer ngoài phase gồm [P04-T01](PHASE-04.md#p04-t01). |


<a id="p03-t08"></a>

### P03-T08 — Gom candidates và lần xuất hiện

- **Đầu ra.** Một danh sách đề xuất theo bộ, giữ vị trí, căn cứ và các lựa chọn.
- **Đầu vào.** Dependency thực thi: [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07). Căn cứ kỹ thuật: T05–T07, Q14, S-SKILL và D06.
- **Vùng sửa.** Domain candidate/occurrence, application nhận đề xuất và persistence có consumer.

1. Nhận dữ liệu qua cùng contract từ chuẩn bị context, Dịch, Review và Research. Phase 03 dùng fixture mô phỏng bốn nguồn.
2. Kiểm đoạn trích/range/revision và scope. Đề xuất lưu nguyên ngữ, vị trí, nghĩa/thực thể nếu xác định được, lựa chọn, lý do và phạm vi.
3. Gom theo nguyên ngữ tra, nghĩa/entity và phạm vi. Một nghĩa với 20 vị trí giữ một đề xuất có 20 occurrences. Nghĩa khác giữ riêng. Chưa rõ nghĩa giữ ví dụ để phân biệt.
4. Dedup replay bằng định danh nguồn/vị trí/căn cứ. Khi lựa chọn đổi, ghi version mới để T09 chặn xác nhận stale.
5. Trả danh sách chờ và phần bị ảnh hưởng. Giữ lựa chọn thử trong đề xuất tới khi qua duyệt và công bố. Khi một đề xuất đổi nghĩa hoặc phạm vi sau khi được chọn, giữ dấu vết phiên bản cũ để T09 phát hiện danh sách đã lỗi thời.

**Kiểm chứng.** P03-AC08, P03-TC08, V-05. B kiểm cardinality, quote sai và replay độc lập. Context đang dùng không đổi khi chỉ thêm candidate.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T08 |
|---|---|
| Đầu vào bắt buộc | [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07). Nhận resolver và Skill/occurrence IDs. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Gom đề xuất có nghĩa/phạm vi/evidence, dedup theo định danh và replay, active set chỉ đổi sau approval. Owner đầu ra là A-P03-T08. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T08 giữ Domain candidate/occurrence, application nhận đề xuất và persistence có consumer. Phần chung do T05/T07 giữ entries/resolver, T08 giữ candidate schema. |
| Kiểm thử riêng | P03-AC08 / P03-TC08, gồm các ca chi tiết §13.3. V-05. Đối chiếu Đúng số đề xuất/vị trí, giữ provenance, replay không nhân bản. |
| Điểm tích hợp | [P03-CP05](#p03-cp05) — Candidate, approval và công bố Skill. Consumer ngoài phase gồm [P04-T04](PHASE-04.md#p04-t04). |


<a id="p03-t09"></a>

### P03-T09 — Approval batch theo danh sách/version

- **Đầu ra.** Kiểm cả nhóm và lưu intent đúng danh sách/version người dùng đã chọn.
- **Đầu vào.** Dependency thực thi: [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07), [P03-T08](#p03-t08). Căn cứ kỹ thuật: T04–T08, Q15, S-SKILL, P03-D07/DB-16.
- **Vùng sửa.** Domain approval, application preflight/confirm và storage intent.

1. Nhận ID, version, lựa chọn và scope cho từng mục. Từ chối trùng/không tồn tại/sai bộ/stale. Giữ danh sách nguyên vẹn để người dùng sửa.
2. Kiểm xung đột trong nhóm, với rule đang có hiệu lực và với file Skill nền đã kiểm hash. Trả lỗi đúng mục và nguồn, gồm hai nguồn mâu thuẫn.
3. Nếu bất kỳ mục nào lỗi, chưa thay active rules. Cho nhận lại nhóm đã sửa, ví dụ bỏ mục lỗi để chốt 9 trong 10 mục. Chỉ nhận chín mục sau xác nhận mới của người dùng. Không tự loại mục lỗi hoặc thêm mục vừa đến.
4. Khi preflight đủ và có xác nhận, ghi một intent bền vững cho đúng nhóm, base/target hash, versions và operation ID. Kết quả ở trạng thái chờ sync. T10 thực hiện file và activation. Ghim đúng bộ, phiên bản và tệp Skill riêng. Từ chối đích thuộc bộ khác hoặc thư viện chung.
5. Thử replay cùng yêu cầu và ID bị dùng cho payload khác. Giữ trạng thái và lựa chọn nếu có xung đột trước khi công bố.

**Kiểm chứng.** P03-AC09, P03-TC09, V-06. B kiểm danh sách thực trong DB trước/sau một mục stale, nhóm đã sửa và replay.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T09 |
|---|---|
| Đầu vào bắt buộc | [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07), [P03-T08](#p03-t08). Nhận candidates cùng version, scope và điều kiện xung đột. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Confirm nhận danh sách ID/version/phương án, ghi cả nhóm hoặc trả conflict, active set chờ publication. Owner đầu ra là A-P03-T09. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T09 giữ Domain approval, application preflight/confirm và storage intent. Phần chung do T04 giữ deps, T09 giữ DB-16 intent, T10 giữ activation. |
| Kiểm thử riêng | P03-AC09 / P03-TC09, gồm các ca chi tiết §13.3. V-06. Đối chiếu Intent đúng nhóm đã chốt. Active set giữ nguyên trước publication. |
| Điểm tích hợp | [P03-CP05](#p03-cp05) — Candidate, approval và công bố Skill. Consumer ngoài phase gồm [P04-T04](PHASE-04.md#p04-t04), [P06-T15](PHASE-06.md#p06-t15). |


<a id="p03-t10"></a>

### P03-T10 — Skill publish và đồng bộ file ngoài có recovery

- **Đầu ra.** File Skill và quyết định được công bố theo intent có thể đối chiếu, giữ bản sửa ngoài và kích hoạt đúng một lần.
- **Đầu vào.** Dependency thực thi: [P03-T09](#p03-t09). Căn cứ kỹ thuật: T09, Q13/15, S-SKILL, DB-16, D07 và CAS của M2.
- **Vùng sửa.** Application publish/reconcile, storage file adapter và watcher. Ghi căn cứ/hiệu lực qua T04.

1. Nhận intent và dựng temp theo đích đã chốt. Verify hash và nền thực tế. Thay file bằng cơ chế đã thử trên Windows, giữ đúng bản bị thay tại thời điểm thay.
2. Đọc lại file đích và bản được giữ. So base/target hash và versions. Nếu file ngoài đổi, giữ cả ba phía. Ghép thay đổi ở các mục riêng khi đủ căn cứ, đưa phần chồng về chờ xử lý.
3. Sau verify, trong một transaction revalidate intent/generation/rule scope và kích hoạt cả nhóm cùng lịch sử, vùng cần kiểm lại và trạng thái. Khi IO lỗi, giữ **Đã nhận xác nhận, chờ đồng bộ Skill**.
4. Watcher nhận diện operation đang chờ và báo cho cùng use case. Reopen đối chiếu trước khi hoàn tất. Replay trả kết quả đã lưu hoặc conflict, không kích hoạt thêm lần.
5. Theo [Q13 và §7.4](#p03-skill-sync), phát hiện sửa ngoài bằng thông báo và kiểm hash. Đọc tệp ổn định, đối chiếu ID và phạm vi. Tách nguồn chung chỉ đọc khỏi tệp riêng được phép cập nhật. Giữ phiên bản của lượt đã gửi. Chỉ cập nhật căn cứ và hiệu lực cho bộ đang mở.
6. Thử race writer ngoài, lỗi ghi và ngắt sau thay file/trước activation, sau activation/trước ACK. So bytes file, backup, intent và active set. Ngắt thêm sau khi lưu intent nhưng trước khi thay tệp. Khi mở lại, đối chiếu cả hash, phạm vi và phiên bản từng mục. Nếu không khớp thì giữ trạng thái chờ xử lý cùng mọi bản còn cần để phục hồi.

**Kiểm chứng.** P03-AC10, P03-TC10, V-06/V-08. B ưu tiên ca file thay sau lần check nền và ca mở lại khi file đích đúng nhưng DB chưa active.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T10 |
|---|---|
| Đầu vào bắt buộc | [P03-T09](#p03-t09). Nhận approval intent và expected file hashes, CAS M2. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Publish/reconcile gắn decision với bản file đã xác minh, chỉ active khi đồng bộ và replay giữ history. Owner đầu ra là A-P03-T10. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T10 giữ Application publish/reconcile, storage file adapter và watcher. Ghi căn cứ/hiệu lực qua T04. Phần chung do T09 giữ intent, T10 giữ file activation/watcher, T04 giữ hiệu lực. |
| Kiểm thử riêng | P03-AC10 / P03-TC10, gồm các ca chi tiết §13.3. V-06, V-08. Đối chiếu So bytes file thực tế, backup, DB/history và kết quả replay. |
| Điểm tích hợp | [P03-CP05](#p03-cp05) — Candidate, approval và công bố Skill. Consumer ngoài phase gồm [P04-T04](PHASE-04.md#p04-t04), [P05-T10](PHASE-05.md#p05-t10), [P06-T01](PHASE-06.md#p06-t01), [P06-T12](PHASE-06.md#p06-t12), [P06-T15](PHASE-06.md#p06-t15). |


<a id="p03-t11"></a>

### P03-T11 — UI-04 đọc nguồn, nháp và lịch sử

- **Đầu ra.** Editor mở đúng nguồn, bản nháp và revision lịch sử, với trạng thái rõ.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03). Căn cứ kỹ thuật: T01–T03, M2, S-TUI/D-UI và event loop M1.
- **Vùng sửa.** TUI Editor read state, app wiring và read model có consumer.

1. Đọc document/range theo workspace, tập và source snapshot. Ghép nguyên tác, ruby và bản Việt với đúng revision. Hiển thị ba trục theo read model. Liên kết từ chương đã chọn trong thư viện phải mở đúng đơn vị. Rà nhãn tính năng đang phát triển theo phạm vi [M3 và M6](#p03-plan-review).
2. Thêm xem lịch sử và base/author khi có. View lịch sử là chỉ đọc và giữ current. Khi phần nguồn không còn đối chiếu, hiển thị phạm vi chưa rõ.
3. Giữ selection, cuộn, focus theo workspace/tập/document. Chuyển giữa hai tập hoặc resize rồi trở lại đúng chỗ. Render dùng dữ liệu đã tải.
4. Thử bản mẫu có hai tập cùng tên chương và nhiều revision. Kiểm route, ID và text theo oracle trước/sau chuyển màn.

**Kiểm chứng.** P03-AC11, P03-TC11, V-07 và phần đọc của V-11. B kiểm gắn đúng nguồn/bản Việt và history view không tạo generation.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T11 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03). Nhận source/current/history read model và sync states. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Editor read theo workspace/tập/tài liệu, xem history giữ current, giữ focus khi resize. Owner đầu ra là A-P03-T11. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T11 giữ TUI Editor read state, app wiring và read model có consumer. Phần chung do T01–T03 giữ read/save, người tích hợp M3 giữ router/composition. |
| Kiểm thử riêng | P03-AC11 / P03-TC11, gồm các ca chi tiết §13.3. V-07, V-11. Đối chiếu Đúng IDs/text/focus. View chỉ đọc giữ generation. |
| Điểm tích hợp | [P03-CP02](#p03-cp02) — Đồng bộ file và Editor. |


<a id="p03-t12"></a>

### P03-T12 — UI-04 sửa, lưu và xử lý conflict

- **Đầu ra.** Editor lưu qua core, giữ draft và hỗ trợ gắn lại vùng mất liên kết theo lựa chọn người dùng.
- **Đầu vào.** Dependency thực thi: [P03-T03](#p03-t03), [P03-T11](#p03-t11). Căn cứ kỹ thuật: T03, T11, Q08, S-DATA/S-TUI. Giữ phần P00-T01-r02 đã bổ sung.
- **Vùng sửa.** TUI editor input/draft/conflict, application SaveRevision và gắn lại unit.

1. Gắn draft với workspace/tập/document/base revision. `Enter` xuống dòng, `Ctrl+S` gửi save. Giữ draft khi resize, quay màn hoặc IO lỗi. Khi ô soạn nhận phím, xử lý chữ Nhật–Việt qua bộ gõ, chữ số 1–4 và dấu / tại ô soạn. Phím tắt chuyển màn hoặc tìm kiếm không được lấy mất nội dung.
2. Hiện lưu thành công theo generation mới và trạng thái dựng Markdown riêng. Nếu stale hoặc sửa chồng, đọc bản nền/người dùng/ứng viên, giữ draft để chọn hoặc kết hợp.
3. Với marker thiếu hoặc trùng, hiển thị đúng vùng mất liên kết và **các đích ứng viên**, gồm trường hợp nhiều đích. Preview từng đích/source unit. Giữ byte của file sửa tay và draft cho đến khi người dùng xác nhận.
4. Kiểm đích còn hợp lệ trong đúng snapshot, range và base. Nếu chọn sai, hủy hoặc có cập nhật cạnh tranh thì giữ nguyên. Xác nhận hợp lệ tạo revision sửa tay mới **chờ Review**, gắn đúng source unit và giữ lịch sử.
5. Chạy ca Nhật–Việt nhiều dòng, hai bản sửa, projection pending và mở lại. So nội dung từng bên và current trước/sau save. Đổi chương trong lúc lưu rồi sửa tiếp. Khi phản hồi về, chỉ cập nhật đúng lần lưu, không xóa phần người dùng vừa gõ.

**Kiểm chứng.** P03-AC12, P03-TC12, V-07/V-11. B kiểm cả ca thiếu/trùng marker với nhiều lựa chọn, byte trước xác nhận, ID được gắn và revision chờ Review.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T12 |
|---|---|
| Đầu vào bắt buộc | [P03-T03](#p03-t03), [P03-T11](#p03-t11). Nhận Editor target/base và sync/conflict use case. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Lưu bản sửa tay theo expected revision, gắn lại marker cần xác nhận người dùng, giữ draft khi conflict. Owner đầu ra là A-P03-T12. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T12 giữ TUI editor input/draft/conflict, application SaveRevision và gắn lại unit. Phần chung do T03 giữ merge/save, T11 giữ route state, A-T12 giữ input/draft. |
| Kiểm thử riêng | P03-AC12 / P03-TC12, gồm các ca chi tiết §13.3. V-07, V-11. Đối chiếu Giữ draft và file ở ca chưa xác nhận. Đối chiếu source unit/revision sau xác nhận. |
| Điểm tích hợp | [P03-CP02](#p03-cp02) — Đồng bộ file và Editor. Consumer ngoài phase gồm [P04-T12](PHASE-04.md#p04-t12), [P08-T04](PHASE-08.md#p08-t04). |


<a id="p03-t13"></a>

### P03-T13 — CLI terms list/confirm

- **Đầu ra.** Script xem và xác nhận đúng nhóm, cùng điều kiện và trạng thái với core.
- **Đầu vào.** Dependency thực thi: [P03-T09](#p03-t09), [P03-T10](#p03-t10). Căn cứ kỹ thuật: T09–T10, Q15/34, S-TUI, ADR-008 và D07.
- **Vùng sửa.** App terms commands, kết quả CLI/JSON và kiểm tiến trình.

1. Nối `terms list` với danh sách/version. Nối `terms confirm --file <json>` qua preflight và publication. File chọn đúng ID/version/choice/scope.
2. Parse cờ và dữ liệu trước ghi. Từ chối file sai, ID lạ/trùng và version stale. Dùng đúng workspace, hạn chế chẩn đoán theo hợp đồng redaction.
3. Chốt trường result/issue/next_action và exit theo ADR-008 cho đã lưu, xung đột, chờ đồng bộ và lỗi vận hành. JSON một envelope. `task_id` chỉ có khi thật.
4. Chạy non-interactive với file hợp lệ và các file lỗi. Kiểm nhóm pending/active đúng với DB/file và mục mới đến sau lần list không bị xác nhận.
5. So lần đọc lại qua CLI sau reopen. Thử thiếu tham số và lỗi file publication, giữ lựa chọn và chỉ hành động tiếp theo. Đối chiếu bảng kết quả D07 giữa CLI và dữ liệu thực cho các trường hợp bị từ chối, chờ đồng bộ, xung đột và đã kích hoạt. Gửi lại cùng thao tác hợp lệ sau khi mất phản hồi.

**Kiểm chứng.** P03-AC13, P03-TC13, V-09. B kiểm exit/output thực, đối chiếu đúng tập ID đã chọn và số lần kích hoạt.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T13 |
|---|---|
| Đầu vào bắt buộc | [P03-T09](#p03-t09), [P03-T10](#p03-t10). Nhận atomic confirm/result và publication pending. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | terms list/confirm dùng đúng core batch với ID/version, JSON/exit khớp trạng thái DB/file. Owner đầu ra là A-P03-T13. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T13 giữ App terms commands, kết quả CLI/JSON và kiểm tiến trình. Phần chung do T09/T10 giữ nghiệp vụ, người tích hợp giữ CLI registration và output. |
| Kiểm thử riêng | P03-AC13 / P03-TC13, gồm các ca chi tiết §13.3. V-09. Đối chiếu Output process khớp DB/file. Không tự duyệt mục mới. |
| Điểm tích hợp | [P03-CP06](#p03-cp06) — CLI thuật ngữ. Consumer ngoài phase gồm [P08-T01](PHASE-08.md#p08-t01), [P08-T07](PHASE-08.md#p08-t07). |


<a id="p03-t14"></a>

### P03-T14 — Tái sử dụng đơn vị khi mapping hoặc nguồn đổi

- **Đầu ra.** Tập đơn vị còn đủ căn cứ để dùng lại và phần phải đối chiếu, có provenance.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03), [P03-T04](#p03-t04), [P02-T10](PHASE-02.md#p02-t10). Căn cứ kỹ thuật: T01–T04, M2 mapping/snapshot, Q03–04/09, S-INPUT/S-DATA, ADR-003 và D08.
- **Vùng sửa.** Domain kiểm source ranges, application reuse/rebase và persistence quan hệ.

1. Đổi mapping trong cùng nguồn thì đối chiếu BlockID/range, bảo toàn đơn vị nguyên còn hợp lệ. Xét lại ngữ cảnh ở điểm nối và kết luận chương phụ thuộc.
2. Đổi snapshot thì tìm đúng một ứng viên theo canonical path + locator. Kiểm nội dung, ruby/inline/ảnh được bảo vệ, parser/range và dependencies. Khác căn cứ hoặc nhiều ứng viên thì trả lý do chưa tái dùng. Giữ nguyên chữ rồi đổi riêng ảnh, phạm vi quy tắc hoặc mốc tiết lộ. Nếu không chứng minh được hiệu lực, hiển thị căn cứ đã thay và giữ được bản dịch tay để so sánh.
3. Với chia lại range, chỉ giữ phần đối chiếu được trên bản Việt. Nếu đảo trật tự từ làm không thể tách, giữ nguyên đơn vị cũ khi còn hợp lệ hoặc đưa đúng vùng về xử lý lại. Kiểm chiều ngược lại khi gộp chương. Không nhân đôi câu nằm sát ranh giới hoặc cắt theo số ký tự nguồn.
4. Lưu provenance source/revision cũ và mốc mới, cùng vùng ảnh hưởng và hiệu lực. Giữ nguyên lịch sử revision gốc.
5. Kiểm trên snapshot/mapping thật của M2 với bảng expected reuse, mismatch và ambiguity. Bàn giao vùng cần lập lượt lại cho Phase 04/06.

**Kiểm chứng.** P03-AC14, P03-TC14, V-10. B thay riêng từng căn cứ và kiểm trường hợp cùng chữ khác vị trí hoặc bản Việt không thể cắt an toàn.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T14 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03), [P03-T04](#p03-t04), [P02-T10](PHASE-02.md#p02-t10). Nhận snapshot/mapping M2, revisions và dependency IDs. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Rebase/reuse đối chiếu ranges, source hashes và căn cứ, trả tập dùng lại/kiểm lại cùng provenance. Owner đầu ra là A-P03-T14. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T14 giữ Domain kiểm source ranges, application reuse/rebase và persistence quan hệ. Phần chung do T04 giữ affected set, T01/T02 giữ revision writes, T14 giữ reuse policy. |
| Kiểm thử riêng | P03-AC14 / P03-TC14, gồm các ca chi tiết §13.3. V-10. Đối chiếu Tập reuse/non-reuse đúng oracle và giữ provenance. |
| Điểm tích hợp | [P03-CP07](#p03-cp07) — Reuse theo nguồn và mapping. |


<a id="p03-t15"></a>

### P03-T15 — Recovery và bàn giao M3

- **Đầu ra.** Bản tích hợp M3 có bằng chứng nâng cấp, lưu/sync, recovery và bài người dùng tự test.
- **Đầu vào.** Dependency thực thi: [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03), [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07), [P03-T08](#p03-t08), [P03-T09](#p03-t09), [P03-T10](#p03-t10), [P03-T11](#p03-t11), [P03-T12](#p03-t12), [P03-T13](#p03-t13), [P03-T14](#p03-t14), [M2 đã chốt](../ROADMAP.md#m2-handoff). Căn cứ kỹ thuật: T01–T14, M2, Q07–16/36, R-REPO.
- **Vùng sửa.** Recovery/integration tests, fixture, README, evidence và tài liệu bàn giao.

1. Mở bản sao workspace do M2 tạo, sao lưu theo ADR-004, chạy migration M3 và kiểm source/mapping cũ, version/current và refs. Tiêm lỗi migration/staging và kiểm bản trước.
2. Chạy chuỗi sửa tay → dựng/nhập Markdown → xác nhận Skill → xét lại hiệu lực → reopen. So base/history, current, số lần approval và hashes. Dùng child/marker ở ranh giới DB/file/activation/ACK. Nhập lại một tập đã chỉnh chương, giữ tập còn lại làm đối chứng. Đọc lại từ kết nối mới sau mỗi điểm ngắt. Mở thêm một bộ độc lập cùng dùng thư viện để kiểm đăng ký, ưu tiên và cô lập thay đổi sau khi khởi động lại.
3. Chạy V-11 trên terminal thật và CLI. A điền bản chạy/lệnh/fixture vào hướng dẫn mục 16.4. B tự thử lại các ca chính và kiểm mẫu lỗi.
4. Chạy V-00 trên bản tích hợp. Chạy thêm V-12 khi đổi dependency. Ghi kết quả đối chiếu hành vi theo mục 3.2.
5. Đối chiếu README với hành vi thực và trình Owner duyệt chính xác thay đổi trước khi sửa. Tạo candidate/handoff M3, B review bản tích hợp và tiêu chí mục 15.

**Kiểm chứng.** P03-AC15, P03-TC15, V-08/V-11/V-00. B so full state và byte file qua recovery. Ghi rõ ca chưa chạy và phần hành vi còn cần kiểm với consumer.

**Thông tin giao việc**

| Trường | Nội dung cho P03-T15 |
|---|---|
| Đầu vào bắt buộc | [P03-T01](#p03-t01), [P03-T02](#p03-t02), [P03-T03](#p03-t03), [P03-T04](#p03-t04), [P03-T05](#p03-t05), [P03-T06](#p03-t06), [P03-T07](#p03-t07), [P03-T08](#p03-t08), [P03-T09](#p03-t09), [P03-T10](#p03-t10), [P03-T11](#p03-t11), [P03-T12](#p03-t12), [P03-T13](#p03-t13), [P03-T14](#p03-t14), [M2 đã chốt](../ROADMAP.md#m2-handoff). Nhận candidate các nhánh Editor, context, approval và reuse cùng schema M2→M3. Điều kiện nhận đầu vào và đối chiếu candidate theo [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch). |
| Hợp đồng dùng chung | Hồ sơ M3 chứng minh DB/file/Skill versions nhất quán qua restart và thao tác người dùng. Owner đầu ra là A-P03-T15. Quyết định còn mở theo §6 phải được chốt trước consumer. |
| Phạm vi sở hữu | A-P03-T15 giữ Recovery/integration tests, fixture, README, evidence và tài liệu bàn giao. Phần chung do owners T01–T14 giữ lỗi theo module, A-T15 nhận bản tích hợp. |
| Kiểm thử riêng | P03-AC15 / P03-TC15, gồm các ca chi tiết §13.3. V-08, V-11, V-00. Đối chiếu Kiểm integrity/version/refs, file hashes và UI/CLI thực. |
| Điểm tích hợp | [P03-CP08](#p03-cp08) — Nghiệm thu M3. |


<a id="p03-acceptance"></a>

## 12. Tiêu chí nghiệm thu

| AC | Hành vi quan sát được | Owner | Bằng chứng |
|---|---|---|---|
| P03-AC01 | Đọc lại đúng tập, snapshot, mapping, đơn vị, bản nền và lịch sử sau khi mở lại. Thiếu căn cứ nguồn thì không ghi nhầm. Sửa tay tạo ID mới chờ Review. Chất lượng, hiệu lực và thực thi độc lập. | P03-T01 | P03-TC01 · V-01, V-02 |
| P03-AC02 | Một lần ghi công bố đồng thời revision, lịch sử, bản hiện hành và job. Gửi lại đúng yêu cầu không ghi thêm. Dùng lại ID với nội dung khác bị từ chối. Lỗi dựng Markdown hiển thị đã lưu và chờ dựng. Bản thảo có phiên bản, chương, bản nền và marker liên kết đúng đơn vị. | P03-T02 | P03-TC02 · V-02 |
| P03-AC03 | Chỉ nhập thay đổi xác định được thành revision sửa tay chờ Review. Xung đột hoặc tệp đổi sau preview phải giữ bản nền, nội dung đã lưu, bản nháp và bytes sửa ngoài. | P03-T03 | P03-TC03 · V-03 |
| P03-AC04 | Đánh dấu đúng đơn vị phụ thuộc, gồm rule mới. Chưa chứng minh ảnh hưởng hẹp thì giữ cả lượt. | P03-T04 | P03-TC04 · V-04 |
| P03-AC05 | Khởi tạo được khi thư viện trống. Đăng ký một lần, bật/tắt riêng theo bộ và tra đúng đoạn. Mẫu sáu mục đọc lại được, ID ổn định. Xem trước ba nhóm, xác nhận đúng hash, giữ nguyên nguồn. Mẫu công bố chỉ chứa dữ liệu tự soạn. | P03-T05 | P03-TC05 · V-05 |
| P03-AC06 | Xưng hô đúng chiều, mốc truyện và mức tiết lộ tại vị trí đọc. Khi thiếu căn cứ hoặc bí danh trùng, giữ trạng thái chưa xác định và nêu lý do. | P03-T06 | P03-TC06 · V-05 |
| P03-AC07 | Truy được nguồn, điều kiện, phạm vi, phiên bản và mốc của từng lựa chọn. Quy ước riêng đúng phạm vi ưu tiên hơn hướng dẫn chung. Ví dụ không tự thành quy tắc. Chặn xung đột bắt buộc, loại đề xuất chưa duyệt và dữ kiện tương lai. | P03-T07 | P03-TC07 · V-05 |
| P03-AC08 | Hai mươi vị trí cùng nghĩa gom một đề xuất. Nghĩa khác giữ riêng. Chưa duyệt vẫn là đề xuất. | P03-T08 | P03-TC08 · V-05 |
| P03-AC09 | Chỉ đúng danh sách, phiên bản, lựa chọn và phạm vi đã xác nhận được xử lý. Một mục lỗi chặn cả nhóm. Chỉ nhận nhóm đã sửa sau khi người dùng xác nhận lại. | P03-T09 | P03-TC09 · V-06 |
| P03-AC10 | Sửa ngoài hợp lệ áp dụng cho lượt chưa gửi ở đúng bộ. Lượt đã gửi giữ phiên bản cũ. Khi app ghi, chỉ cập nhật tệp riêng. Nhóm chờ chưa có hiệu lực. Giữ bản ngoài và chỉ kích hoạt cả nhóm một lần sau khi xác minh hash, phiên bản và phạm vi. | P03-T10 | P03-TC10 · V-06, V-08 |
| P03-AC11 | Editor mở đúng nguồn, bản Việt và revision của chương được chọn. Xem lịch sử, đổi tập hoặc resize giữ vị trí riêng và không đổi bản hiện hành. | P03-T11 | P03-TC11 · V-07, V-11 |
| P03-AC12 | Ô soạn giữ đúng dữ liệu gõ và bản nháp qua xung đột hoặc phản hồi muộn. Marker thiếu/trùng có danh sách đích, giữ bytes sửa tay. Lưu hoặc gắn lại hợp lệ tạo một revision chờ Review. | P03-T12 | P03-TC12 · V-07, V-11 |
| P03-AC13 | CLI dùng chung quy trình duyệt và đồng bộ Skill. JSON, mã thoát và hướng xử lý khớp trạng thái thực của nhóm. Lặp lại thao tác đã ghi không duyệt trùng. | P03-T13 | P03-TC13 · V-09 |
| P03-AC14 | Chỉ dùng lại đơn vị còn đủ căn cứ sau nhập lại, chia hoặc gộp chương. Giữ bản sửa tay và lịch sử gốc. Nêu lý do và vùng cần xem khi mơ hồ, hết hiệu lực hoặc không thể tách an toàn. | P03-T14 | P03-TC14 · V-10 |
| P03-AC15 | Nâng từ schema v5, mở lại và chạy lại giữ đúng nguồn, lịch sử, sửa tay và tập độc lập. Nhóm duyệt kích hoạt đúng một lần. Ca hỏng giữ mốc hợp lệ hoặc chặn ghi. | P03-T15 | P03-TC15 · V-08, V-11, V-00 |

A nối từng AC với test hoặc ca thủ công thực chạy. B kiểm oracle và ca âm có khả năng phát hiện lỗi tương ứng.

## 13. Ma trận kiểm thử

| Ca / AC | Fixture / tình huống | Kỳ vọng cần kiểm chứng | Cách chạy |
|---|---|---|---|
| P03-TC01 / P03-AC01 | Chuỗi r1/r2, cùng revision ở ba trục, transition sai | Lịch sử/current/state đúng oracle. Lỗi giữ nguyên bản đã lưu. | V-01, V-02 |
| P03-TC02 / P03-AC02 | Race, failpoint DB/file, lỗi IO | Reopen đúng revision và chạy lại job không tạo revision trùng hoặc ghi lùi. | V-02 |
| P03-TC03 / P03-AC03 | Base/user/candidate, marker và sửa cùng/khác đơn vị | So bytes, history và source ranges. Trả đúng vùng cần người dùng xử lý. | V-03 |
| P03-TC04 / P03-AC04 | Nhiều cấp, cycle, rule mới, dữ liệu khác scope | Tập affected IDs đúng oracle và phần độc lập giữ nguyên. | V-04 |
| P03-TC05 / P03-AC05 | Máy sạch, hai bộ, mẫu trống và mẫu đã điền, file tự do, bảng, ví dụ đối chiếu, kho tự sinh | Mở lại đúng đăng ký và lựa chọn từng bộ, ID, phạm vi và vai trò. Tệp gốc nguyên vẹn. | V-05 |
| P03-TC06 / P03-AC06 | Cặp nhân vật, hồi tưởng, ngoại lệ và alias mơ hồ | Chọn đúng rule ID/version hoặc lý do chưa xác định. | V-05 |
| P03-TC07 / P03-AC07 | Hai bộ dùng chung nguồn, quy ước riêng, ví dụ khác cách gọi, mốc, xung đột và điều kiện thiếu | Chọn đúng quy tắc, nguồn và phiên bản. Trả cả hai nguồn khi xung đột. | V-05 |
| P03-TC08 / P03-AC08 | Bốn nguồn, 20 occurrences, hai nghĩa và evidence sai | Đúng số đề xuất/vị trí, giữ provenance, replay không nhân bản. | V-05 |
| P03-TC09 / P03-AC09 | Nhóm 10 có một stale, sửa lại 9, conflict và replay | Intent đúng nhóm đã chốt. Active set giữ nguyên trước publication. | V-06 |
| P03-TC10 / P03-AC10 | Sửa ngoài khi đang dùng, bỏ lỡ thông báo, hash sai và ngắt trước/sau kích hoạt | So bytes tệp, bản sao phục hồi, lịch sử, tác động từng bộ và kết quả chạy lại. | V-06, V-08 |
| P03-TC11 / P03-AC11 | Hai tập cùng tên chương, nhiều revision, ruby và resize | Đúng IDs/text/focus. View chỉ đọc giữ generation. | V-07, V-11 |
| P03-TC12 / P03-AC12 | Text nhiều dòng, competing update, nhiều đích cho marker thiếu/trùng | Giữ draft và file ở ca chưa xác nhận. Đối chiếu source unit/revision sau xác nhận. | V-07, V-11 |
| P03-TC13 / P03-AC13 | File xác nhận hợp lệ, lỗi cú pháp, stale và publication pending | Output process khớp DB/file. Không tự duyệt mục mới. | V-09 |
| P03-TC14 / P03-AC14 | Hai snapshots, nội dung/ảnh/rule đổi, range chia lại, đảo từ Việt | Tập reuse/non-reuse đúng oracle và giữ provenance. | V-10 |
| P03-TC15 / P03-AC15 | Workspace M2, chuỗi revision/Skill, failpoints và demo | Kiểm integrity/version/refs, file hashes và UI/CLI thực. | V-08, V-11, V-00 |

### 13.1. Lệnh và môi trường

Tên test/package là mục tiêu cần tạo ở task tương ứng. T01 tạo phần lưu/đọc của V-02 và T02 thêm ca commit/outbox. Ghi test được phát hiện và ca thực chạy. Exit 0 với 0 ca liên quan chưa chứng minh AC.

| ID | Lệnh hoặc cách kiểm tra |
|---|---|
| V-01 | `cargo test -p nt-domain --test revision_state --locked` |
| V-02 | `cargo test -p nt-storage --test revision_commit --locked` |
| V-03 | `cargo test -p nt-storage --test markdown_sync --locked` |
| V-04 | `cargo test -p nt-application --test dependency_invalidation --locked` |
| V-05 | `cargo test -p nt-application --test context_rules --locked` |
| V-06 | `cargo test -p nt-storage --test skill_publication --locked` |
| V-07 | `cargo test -p nt-tui --test editor_revision --locked` |
| V-08 | `cargo test -p novel-translate --test phase03_recovery --locked` |
| V-09 | `cargo test -p novel-translate --test terms_contract --locked` |
| V-10 | `cargo test -p nt-application --test source_reuse_contract --locked` |
| V-11 | Kiểm Editor bằng bàn phím trên terminal thật ở T11/T12. M3 chạy trọn [bài tự test](#p03-user-test) với bộ mẫu, gồm CLI terms. |
| V-12 | Khi thêm/đổi dependency, kiểm MSRV theo ADR-001. Dùng `cargo +1.88.0 test --workspace --all-features --locked` khi mốc MSRV vẫn là 1.88.0. |

**V-00 — Bộ kiểm tra Rust trước PR và trước đóng M3.**

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked
```

Chuẩn bị dependency trước khi chạy offline. Dùng fixture tự soạn, thư mục tạm, clock/ID/barrier kiểm soát được. Không gọi provider hoặc dùng key, EPUB và workspace cá nhân. Chặn mạng ứng dụng trong harness. V-08 dùng storage/IO thật với dữ liệu mẫu. V-11 ghi OS, terminal và thao tác thật.

### 13.2. Cách dùng bằng chứng

- Bộ mẫu M2 có hai tập và oracle source spans. Thêm r1/r2, base/user/candidate, file Skill sáu mục, hai cặp/mốc xưng hô và nhóm 10 mục có một lỗi. Ghi bytes, IDs, hashes và trạng thái mong đợi trước khi chạy.
- Dùng hai bộ truyện hư cấu độc lập, mỗi bộ có quy ước riêng và cùng trỏ tới một thư viện tự sinh. Chạy thêm ca không có thư viện. Mọi ví dụ, log, bản chụp và dữ liệu đính kèm phải tuân theo [phạm vi công bố](#p03-skill-privacy).
- Ca lỗi đối chiếu cả kết quả trả về, DB/current/history và file thật. Hash từ fixture độc lập. Watcher test dùng barrier/operation ID để kiểm thứ tự, tránh ngủ ngẫu nhiên.
- Ca process crash xác nhận marker đúng điểm ngắt rồi mở lại trên filesystem ghi trong báo cáo. Ghi test môi trường chưa chạy riêng với lỗi sản phẩm. Mất điện và release updater theo Phase 09.

### 13.3. Chi tiết ca thử theo task

Các dòng dưới đây là ca thử dự kiến. Khi bàn giao, nối từng dòng với tên test hoặc ca thủ công thực chạy. Các ca có thể dùng chung dữ liệu mẫu. Mỗi lần thử phải bắt đầu từ trạng thái đã biết và không phụ thuộc vào thứ tự chạy.

| Ca | Thao tác trên fixture | Kết quả phải đối chiếu |
|---|---|---|
| P03-TC01a | <a id="p03-case-save"></a>Tạo r1 rồi lưu sửa tay thành r2 trên bản mẫu M2, đóng và đọc lại. | Current là r2 chờ Review, r1 còn nguyên, base/author/range đúng. |
| P03-TC01b | Thử revision có parent hoặc range của snapshot/tập sai. | Bị từ chối. Current/history và object refs giữ nguyên. |
| P03-TC01c | Gắn chất lượng Đạt của r2 bằng fixture có evidence, đổi căn cứ và pause tác vụ. | Đọc đồng thời chất lượng đã đạt trên r2, cần kiểm lại và tạm dừng. |
| P03-TC01d | Gửi transition thiếu coverage hoặc dùng base cũ. | Trả lý do. Ba trục và lịch sử trước đó giữ đúng. |
| P03-TC01e | Trên bản sao schema v5, mở hai tập trùng tên chương. Sắp lại danh sách, thử lưu dòng thiếu block/range rồi lưu đoạn có nguồn xác định. | Dòng thiếu căn cứ không được ghi. Sau mở lại chỉ đúng đơn vị đã chọn có revision mới. Cả hai tập giữ ID, bytes nguồn và mapping. |
| P03-TC02a | Save qua writer với body/ref hợp lệ, đọc trong khi transaction diễn ra. | Reader thấy trọn mốc cũ hoặc mới, current/history/job đi cùng. |
| P03-TC02b | Hai save dùng cùng parent và replay operation đã commit. | Một lần thắng. Stale giữ mốc mới, replay không tạo revision khác. |
| P03-TC02c | Tiêm lỗi ghi Markdown sau DB commit, reopen với file ngoài còn tồn tại. | Revision đã lưu, job pending đúng ID. Bytes bên ngoài giữ nguyên. |
| P03-TC02d | Ngắt sau dựng file/trước hoàn tất job, thêm một ca job cũ gặp bản file mới. | So hash đích, hoàn tất đúng job. Job cũ không ghi lùi file mới. |
| P03-TC02e | Sau commit làm mất phản hồi. Gửi lại đúng mã thao tác và dữ liệu. Sau đó đổi riêng nội dung, đơn vị, phạm vi hoặc bản nền với cùng mã. | Lần gửi trùng trả kết quả cũ. Mỗi thay đổi bị từ chối, chỉ có một revision và một job cho lần lưu đó. |
| P03-TC02f | Cho lưu bản dịch và nhập một tập khác từ cùng generation. Đảo thứ tự thắng rồi đọc lại và thử lại thao tác thua trên nền mới. | Một lần tiến mốc cho mỗi lần ghi hợp lệ. Lần bị từ chối không tạo lịch sử hay job. Cả bản dịch và tập nhập còn nguyên sau lần thử lại. |
| P03-TC02g | Dựng [bản thảo mẫu](#p03-draft-template) có nhiều đơn vị, lời thoại và dòng trống. Dựng lại cùng revision. | Đọc lại đúng phiên bản, chương, nền, thứ tự ID và nội dung. Hash ổn định, không tăng số revision. |
| P03-TC03a | <a id="p03-case-sync"></a>Sửa ngoài một đơn vị có marker và base hợp lệ, rồi đồng bộ. | Tạo đúng revision sửa tay chờ Review, đơn vị khác và source spans giữ nguyên. |
| P03-TC03b | Current và file ngoài sửa hai đơn vị khác nhau từ cùng base đã xác định. | Ghép đúng hai thay đổi, giữ lịch sử và căn cứ từng phần. |
| P03-TC03c | Sửa chồng cùng unit hoặc base mơ hồ. | Hiện ba phía. Giữ file/bản soạn. Không tạo revision cho vùng chưa giải quyết. |
| P03-TC03d | Thiếu/trùng marker và một ca file đổi giữa hai lần đọc. | Giữ bytes gốc, chỉ đúng vùng mất liên kết hoặc cần đọc lại. Không gắn sai unit. |
| P03-TC03e | Đổi tệp sau khi xem trước rồi xác nhận lựa chọn cũ. Lặp lại với thao tác sửa ngoài sát thời điểm thay tệp. | Không áp lựa chọn lỗi thời. Đọc lại được nguyên bytes sửa ngoài, bản nền và revision đã lưu. Thử hủy hoặc xem lại không làm phát sinh revision. |
| P03-TC03f | Nhập bản thảo của chương khác, phiên bản chưa hỗ trợ rồi thử nội dung chứa mã trong khối ví dụ. | Không ghi nhầm hoặc nhận mã trong ví dụ làm liên kết thật. Giữ nguyên tệp và chỉ ra căn cứ thiếu hoặc sai. |
| P03-TC04a | <a id="p03-case-context"></a>Đổi một context đã cung cấp dù kết quả fixture khai không dùng. Có chuỗi phụ thuộc qua hai cảnh. | Đánh dấu đủ affected IDs và đúng lý do. Chất lượng cũ còn truy được. |
| P03-TC04b | Thêm rule có occurrence trong hai revision cũ, một revision ngoài scope. | Chỉ tập occurrence đúng scope cần kiểm lại. Revision ngoài scope giữ hiệu lực. |
| P03-TC04c | Graph có cycle và edge sai loại/ID/sai bộ. | Duyệt cycle hữu hạn. Edge sai bị chặn. Quan hệ cùng bộ hợp lệ vẫn đọc được. |
| P03-TC04d | Cho lượt chưa có bằng chứng khoanh nhỏ ảnh hưởng. | Giữ cả lượt và kết luận chương phụ thuộc trong tập cần kiểm. |
| P03-TC04e | Thu hẹp quy tắc từ toàn bộ truyện xuống tập 1. So hai đoạn từng dùng quy tắc, một đoạn độc lập và một bộ truyện khác. | Kiểm lại đúng các ID phụ thuộc vào phiên bản hoặc phạm vi đã đổi. Giữ lịch sử chất lượng. Đoạn độc lập và bộ khác không đổi. |
| P03-TC04f | Hai bộ có cùng ID cục bộ và trỏ tới cùng thư viện. Thay phiên bản hoặc tắt một nguồn ở bộ A. | Đánh dấu đúng đơn vị phụ thuộc của A. Không thay trạng thái bộ B chỉ vì ID trùng. |
| P03-TC05a | Tạo Skill riêng cho bộ trống rồi mở lại. | Có đúng sáu mục, version và ID cho quy tắc khi thêm. Mục trống hợp lệ. |
| P03-TC05b | Import file tự soạn có quy ước rõ, mục mơ hồ và ghi chú. Xác nhận phần rõ. | Preview đúng ba nhóm. Tạo bản riêng có lịch sử. Sentinel/hash file gốc giữ nguyên. |
| P03-TC05c | Cho ví dụ nhiều cách xưng hô và đoạn tham khảo đi cùng quy tắc đã duyệt. | Ví dụ/tham khảo giữ nhãn, không tự thành rule chính thức. |
| P03-TC05d | Thử scope trống, trường bắt buộc thiếu và ID/format sai. | Scope trống hiện toàn bộ bộ. Input không hợp lệ có vị trí cần sửa, không thay quy tắc active. |
| P03-TC05e | Đăng ký Markdown tự do với heading lồng, bảng, fence và nhãn tự nhận ưu tiên cao. | Giữ cấu trúc, hash, vị trí và role theo lựa chọn. Nội dung trong file không tự bật hoặc cấp quyền. |
| P03-TC05f | Có mẫu Gốc/Anh/Việt và cặp sai–đúng. Đọc bằng scope tiếng Việt. | Mẫu vẫn đủ nhóm và đúng ngôn ngữ. Vế sai có nhãn và không được dùng như bản đề xuất. |
| P03-TC05g | Sinh kho theo heading với 12.000 mục giả và thử thêm hai cỡ ngay dưới và trên giới hạn D04. Tra đầu, giữa, cuối và mục vắng. | Tra đúng đoạn/hash, không đưa cả kho vào ngữ cảnh. Ca quá lớn có lỗi rõ, đăng ký cũ còn nguyên. |
| P03-TC05h | Thử BOM, CRLF/LF, UTF-8 lỗi, link ngoài và sửa file sau preview. | Đọc đúng file hợp lệ. Không tải link. File lỗi giữ mốc cũ. Xác nhận stale yêu cầu xem lại. |
| P03-TC05i | Khởi tạo trên máy sạch, không có thư viện hoặc file riêng. Tạo khung rồi mở lại. Điền riêng mục Văn phong bằng tiếng Việt. | Đủ sáu mục. Chú thích và mục trống không sinh quy tắc. Người dùng không phải nhập mã. Chỉ phần đã xác nhận có hiệu lực. |
| P03-TC05j | Nhập [mẫu đã điền](#p03-skill-example), đổi tiêu đề và thứ tự. Thử thêm dòng có ID trùng và phiên bản cú pháp chưa hỗ trợ. | Đọc đúng trường và giữ ID khi đổi thứ tự. Từ chối ghi đè khi mơ hồ hoặc chưa hỗ trợ phiên bản. |
| P03-TC05k | Đăng ký cùng thư mục hai lần, bật ở bộ A và B, tắt một nguồn ở B, thêm tệp mới rồi mở lại. Đặt bản thảo và Skill riêng trong đường dẫn lồng. | Một đăng ký, hai lựa chọn độc lập. Không tự bật file mới, không lập chỉ mục chung từ bản thảo hay tệp riêng. Không sửa nguồn. |
| P03-TC05l | So cùng tài liệu có và không có khai báo tùy chọn. Thử nhãn tự nâng ưu tiên, thông tin sai và ghi chú tự nhận đã duyệt. | Markdown thuần vẫn dùng được. Khai báo chỉ gợi ý theo D04. Không tự cấp quyền, thay vai trò đã chọn hay tự duyệt. |
| P03-TC05m | Chọn một phần quy ước từ bộ A cho bộ B. Thử trùng tên nhân vật, khác mốc và hủy xem trước, sau đó xác nhận một mục rõ ràng. | Chỉ tạo mục đã chọn ở B, gắn đúng ID của B. Không sao chép lịch sử, trạng thái duyệt hay dữ kiện ngoài phạm vi. A không đổi. |
| P03-TC06a | Tạo A→B, B→A và A→C khác nhau rồi hỏi từng hướng. | Mỗi hướng chọn đúng ID và cách gọi, không dùng nhầm chiều. |
| P03-TC06b | Đặt hồi tưởng sau cảnh đổi quan hệ nhưng story time ở trước. | Quy tắc chọn theo thời điểm hồi tưởng và mốc độc giả biết. |
| P03-TC06c | Cho dữ kiện đúng thời điểm nhưng chưa được tiết lộ tại vị trí đọc. Thử ngoại lệ cảnh đã có căn cứ. | Dữ kiện chưa lộ bị loại. Ngoại lệ chỉ áp cảnh đã xác nhận. |
| P03-TC06d | Alias có hai entity hoặc người nghe chưa rõ, xen lời kể và trích dẫn. | Giữ chưa xác định và căn cứ đối chiếu. Không lấy xưng hô của cặp khác. |
| P03-TC06e | Hai nhân vật dùng cùng bí danh. So cùng một mốc trong truyện ở hai vị trí đọc trước và sau khi tiết lộ danh tính, sau đó chuyển sang hồi tưởng. | Trước tiết lộ không suy danh tính. Sau tiết lộ chỉ chọn khi đủ căn cứ. Hồi tưởng dùng quan hệ tại thời điểm cảnh và đúng chiều xưng hô. |
| P03-TC06f | Đọc quy tắc xưng hô từ mẫu riêng ở cảnh gặp nhau, cảnh phát thanh và cảnh kế tiếp. Đảo chiều người nói. | Chỉ dùng “Trưởng ban” ở đúng cảnh và đúng chiều. Trở về “Senpai” khi ngoại lệ hết hiệu lực. Không suy cách gọi chiều ngược. |
| P03-TC07a | Đổi thứ tự Skill file. Có rule riêng đã duyệt, hướng dẫn chung và file disabled. | Selection ổn định. Rule riêng đúng scope ưu tiên, file disabled bị loại. |
| P03-TC07b | Hai hướng dẫn bắt buộc cùng hiệu lực mâu thuẫn. | Trả trạng thái cần làm rõ và cả hai nguồn. Giữ quyết định đang có. |
| P03-TC07c | Đưa candidate chưa duyệt, rule sai phạm vi và dữ kiện ở đoạn tương lai. | Không thành quy tắc hiện hành. Lý do loại và phạm vi đúng. |
| P03-TC07d | Trả context với rule, ví dụ và tham khảo đã chọn. | Có version/provenance và danh sách toàn bộ đã cung cấp cho dependency. |
| P03-TC07e | Đổi riêng mốc tiết lộ, ngoại lệ theo cảnh và phiên bản quy tắc. Chạy lại với bí danh chưa rõ rồi thêm hai chỉ dẫn bắt buộc trái nhau. | Truy được căn cứ chọn hoặc loại từng phiên bản. Trường hợp thiếu căn cứ và xung đột có lý do riêng. Không tự chọn theo thứ tự đọc file. |
| P03-TC07f | Dùng [ví dụ hai bộ](#p03-skill-resolve). Thử trước và sau cảnh 3, đảo thứ tự file, rồi thay ví dụ bằng chỉ dẫn bắt buộc trái nhau. | Ví dụ không lấn át quy tắc. A và B dùng đúng cách gọi theo phạm vi. Chỉ báo xung đột ở vùng không có quyết định ưu tiên giải quyết. |
| P03-TC07g | Chọn ngữ cảnh khi thiếu điều kiện kích hoạt, đổi ngôn ngữ và bước Dịch/Review. Bổ sung điều kiện rồi thử lại. | Chỉ lấy phần phù hợp. Trả lý do và nguồn khi cần làm rõ. Giữ nhóm ví dụ nguyên vẹn, không gửi cả kho. |
| P03-TC08a | <a id="p03-case-approval"></a>Gửi 20 vị trí cùng nghĩa qua bốn nguồn trong fixture. | Một đề xuất có 20 vị trí, mỗi vị trí còn provenance. |
| P03-TC08b | Dùng cùng mặt chữ cho hai nghĩa/phạm vi hoặc trường hợp chưa xác định. | Giữ riêng nghĩa/phạm vi. Ví dụ nguồn còn đủ để đối chiếu. |
| P03-TC08c | Gửi quote hoặc SourceRange không có trong snapshot/phiên bản nguồn. | Báo evidence sai hoặc cần làm rõ. Không có rule active phát sinh. |
| P03-TC08d | Replay một vị trí rồi đổi lựa chọn của candidate. | Replay không tăng số vị trí. Đổi lựa chọn ghi version mới, bản chọn cũ không đủ để duyệt. |
| P03-TC09a | Chọn 10 mục. Một mục đổi phiên bản và mục thứ 11 xuất hiện. Xác nhận danh sách cũ, sau đó tự bỏ mục lỗi và xác nhận lại 9 mục. | Lần đầu giữ lựa chọn, không ghi intent công bố, không đổi tệp hay quy tắc. Lần sau chỉ 9 mục đã chọn nằm trong intent. Mục thứ 11 vẫn chờ. |
| P03-TC09b | Chọn trùng ID, ID sai bộ hoặc hai lựa chọn cùng phạm vi mâu thuẫn. | Từ chối và chỉ đúng mục, phạm vi và nguồn mâu thuẫn. |
| P03-TC09c | Mục mới xuất hiện sau lúc người dùng lập danh sách. Xác nhận đúng file cũ còn hợp lệ. | Intent chỉ giữ ID/version/choice/scope đã chọn và hash nền/đích. |
| P03-TC09d | Replay cùng intent và thử dùng ID cũ với payload khác. | Replay giữ kết quả. Payload khác bị từ chối, không có activation một phần. |
| P03-TC10a | Chỉnh file ngoài rõ ràng, sửa một ID và thêm một mục. Thử thêm ca ID mất/mơ hồ. | Giữ ID/version mới và cấp ID cho mục mới theo contract. Ca mơ hồ có diff chờ làm rõ. |
| P03-TC10b | Cho writer ngoài thay file sau lần kiểm nền. Thử sửa ở hai mục riêng và ở cùng mục. | Giữ đúng bytes file vừa bị thay. Chỉ ghép phần riêng khi đủ căn cứ, phần chồng chờ xử lý. |
| P03-TC10c | Tiêm lỗi ghi hoặc hash đích không khớp sau xác nhận. | Nhóm ở chờ đồng bộ hoặc conflict theo contract. Active set và bản thực tế được bảo toàn. |
| P03-TC10d | Ngắt sau thay file/trước activation và sau activation/trước ACK. Mở lại và phát watcher event. | Reconcile đúng intent/version. Cả nhóm kích hoạt đúng một lần khi verify được. |
| P03-TC10e | Ngắt sau khi lưu intent của 9 mục, trước khi thay tệp. Thử mở lại khi mọi thứ khớp, rồi thử riêng ca một mục đổi phạm vi hoặc phiên bản. | Trước kích hoạt, cả 9 mục chưa có hiệu lực. Khi khớp, phục hồi đúng một lần. Ca lệch giữ căn cứ, bytes và mốc hợp lệ, không kích hoạt một phần. |
| P03-TC10f | Sửa file chung khi một lượt đã gửi và lượt sau chưa gửi. Bỏ qua thông báo thay đổi. Mở lại bộ B có nguồn tắt rồi thử khi nguồn được bật. | Kiểm hash phát hiện thay đổi rõ ràng, lượt mới dùng phiên bản mới khi bật. Lượt đã gửi và bộ tắt nguồn không bị thay đổi. Không phải xác nhận lại mỗi lần lưu hợp lệ. |
| P03-TC10g | Hai bộ cùng dùng một thư viện. Duyệt một đề xuất ở A, thử đích ghi là thư viện chung hoặc tệp B, rồi ngắt và khôi phục với đích đúng. | Đích sai bị từ chối. Chỉ file riêng của A thay đổi đúng một lần. Hash thư viện chung và file B giữ nguyên. |
| P03-TC11a | <a id="p03-case-editor"></a>Hai tập cùng tên chương, có nhiều revision và nguồn ruby. | Editor hiển thị đúng workspace/tập/snapshot/range và bản Việt theo revision. |
| P03-TC11b | Mở revision lịch sử rồi quay về bản hiện hành. | Text/author/base đúng. Xem lịch sử không đổi current/generation. |
| P03-TC11c | Đổi tập và resize từ màn hẹp sang rộng rồi quay lại. | Selection/cuộn/focus thuộc đúng document và dữ liệu không lẫn. |
| P03-TC11d | Mở range/revision thiếu hoặc không còn thuộc scope hiện hành. | Báo lý do tại đúng vị trí, không hiện nhầm bản thay thế. |
| P03-TC11e | Từ thư viện chọn một chương trùng tên ở tập khác và vào Editor. Xem bản cũ, quay lại, chuyển tập rồi trở về. | Đúng tập, đơn vị, bản hiện hành và vị trí. Xem bản cũ không ghi. Các màn UI-10 chưa triển khai không được báo sẵn sàng. |
| P03-TC12a | Trong ô soạn gõ `1234/`, chữ Nhật và tiếng Việt có dấu qua bộ gõ. Xuống dòng bằng Enter, đổi kích thước, lưu Ctrl+S và mở lại. | Không đổi màn hoặc bật tìm kiếm. Lưu một revision chờ Review với đủ nội dung và xuống dòng. Kiểm cả phím thực ở V-11. Thử gõ thêm và chuyển chương trước khi nhận phản hồi lưu. Phản hồi cũ không được xóa phần mới gõ hoặc cập nhật nhầm chương. |
| P03-TC12b | Giữ draft rồi có competing update. Thử lưu, resize và quay lại. | Xung đột giữ nháp và cả ba bản. Hủy không đổi bản hiện hành. Lỗi dựng tệp có trạng thái riêng. |
| P03-TC12c | Dùng marker thiếu và marker trùng, mỗi ca có nhiều đích ứng viên. Xem preview và hủy. | Đủ vị trí/đích để so. File sửa tay và draft nguyên byte trước xác nhận. |
| P03-TC12d | Chọn đích sai scope hoặc base cũ, rồi xác nhận đích đúng trong ca sạch. | Ca sai không ghi. Ca đúng tạo revision chờ Review, gắn đúng unit và giữ lịch sử. |
| P03-TC12e | Để bản nháp chưa lưu, sửa cùng đoạn trên đĩa rồi cập nhật revision ở một lần ghi khác. Mở so sánh, đổi kích thước, nhấn Esc. | Giữ nháp, nền, bytes trên đĩa và revision hiện hành. Hủy không ghi. Khi mở lại so sánh phải kiểm lại file và base. |
| P03-TC13a | <a id="p03-case-cli"></a>Chạy terms list với JSON trên workspace mẫu rồi đối chiếu read model. | Một envelope đúng schema, đúng ID/version, read không ghi hoặc gọi model. |
| P03-TC13b | Gửi file xác nhận thiếu trường, sai scope hoặc stale ở chế độ không tương tác. | Exit/state/issue đúng, kết thúc hữu hạn. Không có active change. |
| P03-TC13c | Xác nhận nhóm hợp lệ khi có candidate mới chưa được chọn. | Chỉ ID/version trong file được xử lý. Mở lại đọc đúng lịch sử và số lần duyệt. |
| P03-TC13d | Gây lỗi publication từ CLI, đọc lại rồi tiếp tục theo D07. | Phân biệt chờ đồng bộ với đã active. JSON/next_action khớp file/DB và không nhân đôi. |
| P03-TC13e | Chạy lại thao tác CLI sau khi mất phản hồi ở T10. So với lần chờ ghi, xung đột và từ chối cả nhóm ở T09. | Một kết quả JSON mỗi lần gọi. Mã thoát, trạng thái và hướng xử lý khớp D07 và dữ liệu thực. Lịch sử chỉ có một lần kích hoạt. |
| P03-TC13f | Chạy CLI cho đúng nhóm từ TC09a và làm gián đoạn lần ghi của TC10e. Đọc lại danh sách trước và sau khôi phục. | Không có thời điểm chỉ một phần nhóm được duyệt. Mục đã bỏ và mục 11 không được xác nhận. Không báo thành công khi còn chờ. |
| P03-TC14a | <a id="p03-case-reuse"></a>Đổi boundary trong cùng snapshot, có unit nguyên còn hợp lệ. | Giữ unit/provenance phù hợp. Chỉ phần context/kết luận bị ảnh hưởng cần đối chiếu. |
| P03-TC14b | Đổi snapshot với một match duy nhất đúng path/locator và đủ hashes/dependencies. | Dùng lại đúng đơn vị. Mốc mới có provenance và revision gốc nguyên vẹn. |
| P03-TC14c | Đổi riêng text, protected resource hoặc dependency. Thử match nhiều vị trí cùng chữ. | Mỗi ca không reuse mù, nêu lý do và vùng cần kiểm. |
| P03-TC14d | Chia range khi thứ tự từ Việt đã đảo, không cắt target chính xác. | Giữ whole unit nếu còn hợp lệ hoặc yêu cầu xử lý lại đúng vùng. Không làm mất lịch sử. |
| P03-TC14e | Nhập lại EPUB giữ nguyên chữ. Đổi lần lượt ảnh, phạm vi quy tắc, mốc tiết lộ, rồi thử ca đối chứng khớp đủ. | Chỉ dùng lại khi mọi căn cứ đều hợp lệ. Mỗi ca sai chỉ ra lý do và vùng cần đối chiếu. Bản dịch tay cũ vẫn đọc được. |
| P03-TC14f | Tách rồi gộp chương có câu Việt đảo trật tự ở biên và một đơn vị độc lập ở xa. Lặp lại rồi mở workspace lần nữa. | Không tự cắt hoặc lặp câu. Phần không ghép chắc chắn giữ liên kết bản gốc để đối chiếu. Đơn vị độc lập và lịch sử còn nguyên. |
| P03-TC15a | <a id="p03-case-integration"></a>Nâng bản sao workspace do M2 tạo. Thử migration staging lỗi giữa bước. | Version, source/mapping/current/refs giữ đúng. Backup và bản trước đọc được khi lỗi. |
| P03-TC15b | Child ngắt trước/sau revision commit, dựng Markdown, thay Skill và activation, ghi marker từng điểm. | Reopen thấy đúng mốc và pending job/intent tương ứng. Bytes không mất, không có nửa nhóm active. |
| P03-TC15c | Chạy chuỗi sửa tay, sync, duyệt và invalidation, đóng mở lại rồi replay. | So lịch sử, hash, affected IDs và số lần duyệt với oracle. Giữ phần độc lập. |
| P03-TC15d | Chạy demo M3, V-00 và UT01–04 trên terminal thật. Đối chiếu mục 3.2. | Ghi đúng bản, nền tảng, kết quả từng ca và phần chưa xác minh. |
| P03-TC15e | Nâng bản sao schema v5 có hai tập. Sửa ở Editor, đồng bộ Markdown, duyệt chín mục, nhập lại một tập, đổi ranh giới chương rồi ngắt và mở lại. | So với lần chạy liền mạch từ cùng bộ mẫu. Giữ đúng nội dung và liên kết nguồn. Lịch sử không trùng. Nhóm duyệt có hiệu lực đúng một lần. Tập đối chứng giữ nguyên. |
| P03-TC15f | Đi từ thư viện trống đến đăng ký chung cho hai bộ, duyệt quy ước riêng, sửa nguồn chung, đóng mở lại rồi tắt nguồn ở một bộ. | Đọc đúng thiết lập và lịch sử của từng bộ. Mọi bước chạy ngoại tuyến với dữ liệu tự sinh. Gói kiểm thử không cần đường dẫn hay tệp cá nhân. |
| P03-TC15g | Trong bộ thử, sinh tại chỗ một tệp riêng giả với dấu nhận biết duy nhất ở tên và nội dung. Đăng ký, lập chỉ mục, duyệt và gây một lỗi đọc. Kiểm thay đổi dự kiến công bố, tài nguyên, log và đầu ra CI. | Dấu nhận biết chỉ có trong dữ liệu thử cục bộ. Không xuất hiện trong nội dung công bố, kể cả sau lỗi. Chạy lại với thư viện trống vẫn thành công. |

## 14. Rà soát chất lượng code

Áp dụng [quy trình điều phối và review](../../workflows/DEVELOPMENT.md) (mô hình A/B hoặc O/A/B). A thực hiện và chạy kiểm, vai trò điều phối (A hoặc O) tạo handoff với candidate, baseline và căn cứ. B đọc AC trước, tự kiểm đúng bản và ghi báo cáo riêng. Khi sửa ảnh hưởng đầu vào hoặc yêu cầu đã kiểm, A hoặc O tạo lượt mới để B kiểm phần ảnh hưởng.

| Phần | B cần đối chiếu |
|---|---|
| T01–T03 | Lịch sử và ba trục độc lập. Revision đã lưu và việc dựng file phân biệt rõ. So bytes bản sửa ngoài ở ca lỗi, race và replay. |
| T04–T08 | Đúng tập cần kiểm lại, đầy đủ nguồn/version trong context. File Skill gốc giữ nguyên. Bảng, ví dụ sai–đúng, kho tra cứu lớn và quyết định đã duyệt giữ đúng vai trò. |
| T09–T10 | Intent đúng nhóm đã xác nhận. Giữ file thực tế bị thay, verify base/target trước khi active. Recovery không kích hoạt hai lần hoặc một phần nhóm. |
| T11–T13 | Đúng revision và scope. Marker thiếu/trùng có nhiều đích, giữ draft và bytes tới xác nhận. CLI trả đúng exit/state, cùng preflight. |
| T14–T15 | Reuse chỉ với căn cứ đủ. Mở lại workspace M2 đã nâng, fault và demo trên candidate tích hợp. |

Kiểm diff ngoài phạm vi, hướng phụ thuộc, IO ngoài event loop, chẩn đoán đã lọc và các ca âm có khả năng phát hiện lỗi. Mọi kết quả bắt buộc ghi rõ B tự chạy, đã đối chiếu hay chưa xác minh. V-11 dùng terminal thật.

Vai trò điều phối (A hoặc O) công bố và dọn checkpoint khi đủ gate của CP theo [Git](../../workflows/GIT.md). Giữ các kiểm tra parity và điều kiện [GO-FINAL](../ROADMAP.md#go-retirement-plan).

## 15. Điều kiện đóng phase

- [ ] T01–T15 có AC, ca kiểm liên quan, quyết định consumer và review B **Đạt** còn hiệu lực. Phần D01–D08 ảnh hưởng M3 đã rõ.
- [ ] B review **Đạt** candidate tích hợp theo [mẫu review phase](../../workflows/templates/REVIEW.md). Định danh code/test/config/dependency và căn cứ. Các kết quả task còn áp dụng hoặc được kiểm lại.
- [ ] Mở, sửa, lưu, xem lịch sử, sync Markdown và gắn lại unit qua Editor đạt trên terminal thật. Giữ cả ba trục, draft và bytes trong ca marker thiếu/trùng hoặc conflict.
- [ ] [Mẫu và cơ chế Skill](#p03-skill-format) đạt trên máy sạch và với hai bộ dùng chung nguồn. Kiểm đủ sáu mục, ba nhóm xem trước, bảng, cặp sai–đúng, tra cứu lớn, sửa ngoài, nguồn tắt, xung đột và phục hồi. Bảo toàn tệp gốc và tách biệt hai bộ.
- [ ] CLI xác nhận đúng nhóm, phân biệt pending/active. Ca ghi ngoài, fault và replay giữ file và active set đúng một lần.
- [ ] Dependency, scope, mốc xưng hô và source reuse khớp oracle. Mở lại workspace nâng từ M2 có đúng version/current/history và object refs. Đối chiếu ca nhập lại, tách và gộp với bản dịch tay và tập độc lập.
- [ ] V-00, các kiểm tra áp dụng ở mục 13 và V-11 đạt. V-12 được chạy khi đổi dependency. Ghi phần đối chiếu hành vi trước khi gỡ Go theo §3.2.
- [ ] README và tài liệu thực tế đồng bộ theo phạm vi Owner duyệt. Bài tự test có lệnh và mẫu thật khớp candidate. Bàn giao phần đã chuyển, phần còn thiếu bằng chứng tương đương và lý do. Dữ liệu người dùng và tài liệu riêng giữ theo R-REPO.
- [ ] Kiểm [phạm vi công bố](#p03-skill-privacy) trên đúng thay đổi và tài nguyên dự kiến đưa vào Git hoặc đóng gói. Chứng minh bản sạch khởi động được khi thư viện trống.

## 16. Bàn giao và bằng chứng

Mỗi checkpoint dùng một [handoff tích hợp](../../workflows/templates/HANDOFF.md) và một [review B](../../workflows/templates/REVIEW.md) lập cục bộ theo revision (trong phiên hoặc lưu tạm trong `docs/roadmap/evidence/phase-03/`). Ghi kết quả từng task trong cùng hồ sơ. Giữ manifest, report và ID finding của các lượt trước. Hồ sơ cổng M3 ghi thêm exit gate và kết quả bắt buộc của milestone.

Tiến độ theo milestone và đợt gom lớn được ghi tại [ROADMAP](../ROADMAP.md#current-progress), còn từng checkpoint lẻ tra từ lịch sử PR/commit trên `rewrite/rust` (`PLAN.md` cục bộ chỉ là nháp tùy chọn tại máy). Giữ các kiểm tra bắt buộc còn thiếu ở trạng thái chờ.

<a id="p03-m3"></a>

### 16.1. Sổ trạng thái

Đã gộp đủ 8/8 checkpoint của lịch v2 ([P03-CP01](#p03-cp01)–[P03-CP08](#p03-cp08), xem [§10.2](#p03-checkpoints)) tới `3ef96a37`; chờ Owner nghiệm thu thủ công `P03-UT01`–`P03-UT04` để chốt đóng M3.

| Gói | Task / cổng | Phạm vi đã công bố | Bản trên `rewrite/rust` |
|---|---|---|---|
| P03-A | [T01](#p03-t01) | [CP01](#p03-cp01) · Lịch sử revision bất biến và ba trục trạng thái | [#45](https://github.com/MajoKyo/novel-translate-cli/pull/45) `b905b6a1` |
| P03-A | [T02](#p03-t02) | [CP01](#p03-cp01) · Bản thảo Markdown và outbox đồng bộ | [#45](https://github.com/MajoKyo/novel-translate-cli/pull/45) `b905b6a1` |
| P03-A | [T03](#p03-t03) | [CP02](#p03-cp02) · Đồng bộ Markdown ba chiều và gắn lại đoạn | [#46](https://github.com/MajoKyo/novel-translate-cli/pull/46) `2d74d128` |
| P03-B | [T04](#p03-t04) | [CP03](#p03-cp03) · Đồ thị phụ thuộc và invalidation | [#56](https://github.com/MajoKyo/novel-translate-cli/pull/56) `12e35f47` |
| P03-B | [T05](#p03-t05) | [CP03](#p03-cp03) · Nạp và lưu trữ Skill hai tầng | [#56](https://github.com/MajoKyo/novel-translate-cli/pull/56) `12e35f47` |
| P03-B | [T06](#p03-t06) | [CP04](#p03-cp04) · Xưng hô có hướng theo mốc thời gian | [#57](https://github.com/MajoKyo/novel-translate-cli/pull/57) `a3f7301a` |
| P03-B | [T07](#p03-t07) | [CP04](#p03-cp04) · Bộ giải ngữ cảnh (context resolver) | [#57](https://github.com/MajoKyo/novel-translate-cli/pull/57) `a3f7301a` |
| P03-C | [T08](#p03-t08) | [CP05](#p03-cp05) · Gom nhóm ứng viên thuật ngữ | [#59](https://github.com/MajoKyo/novel-translate-cli/pull/59) `a87f3ed8` |
| P03-C | [T09](#p03-t09) | [CP05](#p03-cp05) · Phê duyệt theo nhóm (approval batch) | [#59](https://github.com/MajoKyo/novel-translate-cli/pull/59) `a87f3ed8` |
| P03-C | [T10](#p03-t10) | [CP05](#p03-cp05) · Đồng bộ Skill ra tệp ngoài | [#59](https://github.com/MajoKyo/novel-translate-cli/pull/59) `a87f3ed8` |
| P03-D | [T11](#p03-t11) | [CP02](#p03-cp02) · Màn Editor Nhật–Việt (UI-04) | [#46](https://github.com/MajoKyo/novel-translate-cli/pull/46) `2d74d128` · [#48](https://github.com/MajoKyo/novel-translate-cli/pull/48) `9589d14e` |
| P03-D | [T12](#p03-t12) | [CP02](#p03-cp02) · Lưu sửa tay, xung đột và gắn lại marker trong Editor | [#46](https://github.com/MajoKyo/novel-translate-cli/pull/46) `2d74d128` · [#48](https://github.com/MajoKyo/novel-translate-cli/pull/48) `9589d14e` |
| P03-D | [T13](#p03-t13) | [CP06](#p03-cp06) · Hai lệnh CLI `terms list` và `terms confirm` | [#60](https://github.com/MajoKyo/novel-translate-cli/pull/60) `4ff3837f` |
| P03-E | [T14](#p03-t14) | [CP07](#p03-cp07) · Đánh giá tái dùng bản dịch và lưu provenance | [#66](https://github.com/MajoKyo/novel-translate-cli/pull/66) `dddc0078` |
| P03-E | [T15](#p03-t15) | [CP08](#p03-cp08) · Bộ kiểm thử nâng cấp M2, phục hồi và tích hợp M3 | [#67](https://github.com/MajoKyo/novel-translate-cli/pull/67) `3ef96a37` |
| P03-E | **M3** | **Đã gộp 8/8 CP — chờ Owner nghiệm thu thủ công `P03-UT01`–`P03-UT04`** | [#67](https://github.com/MajoKyo/novel-translate-cli/pull/67) · [CI sau merge 4/4](https://github.com/MajoKyo/novel-translate-cli/actions/runs/51687863389) · [Bàn giao M3](../ROADMAP.md#m3-handoff) |

<a id="162-báo-cáo-mỗi-task"></a>

### 16.2. Bằng chứng từng task trong báo cáo checkpoint

1. Ghi task/AC, hành vi đã đổi, quyết định consumer, baseline và phần ngoài phạm vi có sẵn.
2. Định danh commit nếu có, file/diff và SHA-256 của đầu vào. Gồm code untracked cần review, dependency/config, spec và fixture.
3. Nối từng ca kiểm với lệnh, test, môi trường, số ca, kết quả và thao tác thủ công. Lưu dữ liệu tự soạn. Phần chưa chạy có lý do và owner.
4. Ghi finding, kết luận và việc kế tiếp. Ghi rõ phạm vi đối chiếu hành vi trước khi gỡ Go và phần còn thiếu. Chỉ ghi commit/PR khi tới đúng mốc Git.

### 16.3. Đầu ra cho bước tiếp theo

| Nơi nhận | Nội dung bàn giao |
|---|---|
| [Phase 04](PHASE-04.md) | Mã đơn vị và revision từ bản thảo, quy ước riêng có hiệu lực, hướng dẫn và ví dụ chung đã lọc, phần bắt buộc/tùy chọn, nguồn và phiên bản. Dùng dữ liệu Dịch–Review tự sinh. |
| [Phase 05](PHASE-05.md) | Điều kiện kiểm hash/intent trước request, lý do chưa sẵn sàng và context version cần ghim. |
| [Phase 06](PHASE-06.md#p06-t15) | [Các lựa chọn khi bắt đầu](#p03-skill-start), danh mục nguồn cục bộ, cấu hình từng bộ, xem trước và xác nhận theo hash, giải thích xung đột, duyệt nhóm và trạng thái đồng bộ cho UI-10. |
| [Phase 07](PHASE-07.md) | Revision, các trục trạng thái và phạm vi đang hiệu lực để kiểm sẵn sàng xuất. |
| [Phase 09](PHASE-09.md) | Regression fixtures, migration M2→M3, evidence và bảng đối chiếu hành vi trước khi gỡ Go. |

Khi đã nhận đủ đầu vào M2 và mở triển khai Phase 03, bắt đầu ở [P03-T01](#p03-t01). Chốt D01/DB-04, kiểm V-01 và phần V-02 của T01. Tiếp tục T02 theo D02, kiểm tích hợp và V-00 rồi giao B review một lượt cho [CP01](#p03-cp01) gồm cả T01 và T02. Đề xuất ưu tiên thử Editor ở CP02 sau khi nhận CP01.

<a id="p03-user-test"></a>

### 16.4. Người dùng tự test

#### 16.4.1. Bản cần thử

Thử bản Rust bàn giao cho **M3**, tập trung vào sửa và xem lịch sử bản dịch, đồng bộ Markdown và duyệt thuật ngữ bằng CLI. Khi bàn giao, A ghi candidate, đường dẫn bản chạy, lệnh nạp bộ mẫu và các tên/ID cần chọn. B làm lại trên bản sao mới của bộ mẫu.

#### 16.4.2. Chuẩn bị

Dành khoảng 15 phút. Cần workspace mẫu đã có một đoạn nguyên tác và bản nháp, hai ứng viên thuật ngữ và một file Markdown đồng bộ. Gói mẫu chỉ rõ câu dùng để sửa, file xác nhận hợp lệ, một bản sao dành cho ca xung đột và trạng thái mong đợi sau mỗi ca.

#### 16.4.3. Mở đúng bản

Mở executable M3 theo lệnh bàn giao và mở bản sao workspace mẫu. Vào **Editor Nhật–Việt** rồi chọn đúng đoạn đã ghi trong mẫu. Đối chiếu bản nháp và revision nền trước khi thử. Dùng CLI `terms list` và `terms confirm --file <json>` theo cú pháp đã ghi cho workspace này trong bàn giao.

#### 16.4.4. Thử luồng chính

| Ca | Thao tác | Thấy gì thì đạt |
|---|---|---|
| P03-UT01 — Lưu một lần sửa | Gõ cả `1234/` và tiếng Việt có dấu trong Editor rồi nhấn `Ctrl+S`. Mở lịch sử và xem lại revision nền. | Không chuyển màn. Có revision mới với đúng câu vừa sửa. Bản trước vẫn đọc được và nguyên tác vẫn khớp đoạn mẫu. |
| P03-UT02 — Sửa Markdown bên ngoài | Đợi file Markdown phản ánh bản lưu ở UT01. Sửa câu thứ hai trong file đó rồi thực hiện thao tác đồng bộ theo hướng dẫn M3. Mở lại đoạn trong Editor. | Phần sửa bên ngoài được ghi nhận thành revision theo quy tắc đồng bộ. Câu đã sửa ở UT01 và liên kết với nguyên tác còn đúng. |
| P03-UT03 — Chỉ xác nhận đúng mục đã chọn | Chạy `terms list`. Dùng file xác nhận chỉ có một mục, đọc kết quả xác nhận rồi chạy `terms list` lại. | Mục đã chọn được xác nhận đúng lựa chọn và phạm vi. Mục thứ hai còn chờ. |

#### 16.4.5. Thử ca lỗi và mở lại

**P03-UT04 — Xung đột cùng đoạn.** Dùng bản sao dành cho ca xung đột. Sửa cùng câu theo hai cách bằng Editor và Markdown như hướng dẫn bàn giao. Khi đồng bộ, đối chiếu ba bản nền, bản đang sửa và bản nhập. Đổi tệp lần nữa sau xem trước rồi thử xác nhận bản cũ. Ca đạt khi ứng dụng chặn ghi, chỉ rõ xung đột và giữ bản nháp cùng nội dung mới nhất trên đĩa. Nhấn Esc rồi kiểm lại cả hai. Sau đó mở lại workspace của UT01–UT03 và đối chiếu revision đã lưu, file Markdown và hai trạng thái thuật ngữ.

#### 16.4.6. Ghi kết quả

Ghi **Đạt**, **Không đạt** hoặc **Chưa thử** theo từng mã ca. Nếu lệch, gửi candidate M3, tên đoạn hoặc ID mục mẫu, revision đang xem, bước và kết quả mong đợi/thực tế. Chỉ dùng nội dung của bộ mẫu trong ảnh/log gửi kèm.

#### 16.4.7. Thử lại từ đầu

Lấy bản sao mới của workspace và file Markdown mẫu. Dùng lại file xác nhận đi cùng bản mẫu mới để ID và phiên bản khớp.

<a id="165-giao-kết-quả-giữa-các-chat"></a>

### 16.5. Bàn giao kết quả

Vai trò điều phối (A hoặc O) lập handoff cục bộ và B ghi verdict riêng trước khi commit; sau khi merge, bắt buộc ghi tổng kết hậu kiểm và cleanup checkpoint theo [Git](../../workflows/GIT.md#checkpoint-cleanup) lên bình luận PR (có thể ghi thêm vào `PLAN.md` cục bộ nếu có) và cập nhật [ROADMAP](../ROADMAP.md#current-progress) khi tới milestone hoặc đợt gom lớn. Chỉ mở việc tiếp theo khi đủ đầu vào theo §10, §11 và [quy tắc dependency chung](../../workflows/DEVELOPMENT.md#dispatch).

<a id="166-rà-và-bỏ-go-dần"></a>

### 16.6. Bàn giao kết quả đối chiếu cho GO-FINAL

Owner P03 rà **Revision, Markdown, Skills, thuật ngữ và xưng hô** tại các mốc **P03-CP02/CP03/CP05/CP06; đối chiếu M3 và consumer P04/P06**, theo [nghĩa vụ GO-FINAL](../ROADMAP.md#go-retirement-plan). Đối chiếu sửa tay, nạp Skill, duyệt, đồng bộ và recovery.Đối chiếu cả đường dùng ngữ cảnh trong dịch và Research ở phase nhận.

Ghi bằng chứng parity và nghĩa vụ còn thiếu cho [GO-FINAL](../ROADMAP.md#go-retirement-plan).
