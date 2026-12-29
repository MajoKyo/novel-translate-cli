# Thực hiện, điều phối và review tại root

Quy trình hỗ trợ đồng thời mô hình **A/B** mặc định (Model A triển khai và điều phối; Model B review độc lập) và mô hình **O/A/B** (Orchestrator O lập kế hoạch, chia việc, quản lý tiến độ theo [ROADMAP](../roadmap/ROADMAP.md#current-progress) và PR, Git, candidate, chọn B và cleanup; các Model A được phân công triển khai, viết test và tự kiểm trong lượt viết được cấp; Model B review độc lập). Yêu cầu rõ ràng của Owner về phạm vi (ví dụ chỉ kiểm tra hoặc phân tích) có hiệu lực xuyên suốt và không phát sinh branch, phiếu, commit hay PR.

## Mô hình hoạt động và ma trận quyền hạn

Trong mô hình **A/B**, Model A giữ toàn bộ quyền triển khai và điều phối trong phạm vi được giao (lựa chọn task đủ dependency, nghiên cứu song song bằng agent đọc, sửa implementation đã merge khi cần, bổ sung regression test, xử lý lỗi build/test/CI/conflict, tự chọn B khi Owner chưa chỉ định, quản lý Git/tiến độ/cleanup). Trong mô hình **O/A/B**, O có thể giao các phần việc phù hợp cho nhiều A (kể cả model thấp hơn cho tác vụ tương ứng) và trực tiếp rà soát đầu ra của từng A trước khi chuyển sang review B; **hoạt động tự kiểm của chính phiên Orchestrator không được tính là review B**.

| Quyền hạn | O | A khi có O | A thông thường | B |
|---|:---:|:---:|:---:|:---:|
| Đọc source và tài liệu | ✓ | ✓ | ✓ | ✓ |
| Phân tích yêu cầu | ✓ | ✓ | ✓ | ✓ |
| Lập kế hoạch tổng thể | ✓ | | ✓ | |
| Phân công agent | ✓ | | ✓ | |
| Quản lý dependency | ✓ | | ✓ | |
| Cập nhật tiến độ (`ROADMAP.md` theo milestone/đợt gom, bình luận PR và `PLAN.md` cục bộ nếu có) | ✓ | | ✓ | |
| Triển khai source code | | ✓ | ✓ | |
| Viết và sửa test | | ✓ | ✓ | |
| Chạy kiểm thử | ✓ | ✓ | ✓ | ✓ |
| Tự kiểm implementation | ✓ | ✓ | ✓ | |
| Thao tác Git thay đổi trạng thái | ✓ | | ✓ | |
| Cố định candidate | ✓ | | ✓ | |
| Chọn reviewer B | ✓ | | ✓ | |
| Review độc lập | | | | ✓ |
| Đóng finding độc lập | | | | ✓ |
| Công bố PR và merge được cấp quyền | ✓ | | ✓ | |
| Chịu trách nhiệm cleanup | ✓ | | ✓ | |

### Quy tắc lựa chọn Model B

1. Ưu tiên model và cấu hình do Owner chỉ định.
2. Nếu chưa có chỉ định, A hoặc O tự chọn reviewer phù hợp trong các model khả dụng, ghi nhận model yêu cầu và model thực tế khi xác định được; không ghi cứng tên hay phiên bản model cụ thể trong quy tắc dự án.
3. B phải chạy trong phiên mới, độc lập với quá trình triển khai và khác tất cả các model A đã tham gia implementation của candidate; B được phép dùng cùng loại model với O nếu chạy trong phiên mới và model đó không tham gia implementation.
4. B tự đánh giá từ yêu cầu, specification, candidate và bằng chứng cần thiết. Nếu không có B hợp lệ, giữ trạng thái `Chờ review` và tiếp tục các công việc độc lập đủ điều kiện.

<a id="workflow-tiers"></a>

## Phân loại nhiệm vụ và mức kiểm soát

| Công việc | Spec Kit | Review | Công bố |
|---|---|---|---|
| Nghiên cứu, phân tích, kiểm tra | Không | Không | Không |
| Sửa chính tả, liên kết tài liệu thông thường | Không | Tự kiểm | Draft PR |
| Cập nhật tài liệu thông thường | Không | Tự kiểm | Draft PR |
| Bug fix nhỏ ngoài roadmap | Rút gọn | Tự kiểm | Draft PR |
| Refactor nội bộ rủi ro thấp | Rút gọn | Tự kiểm | Draft PR |
| Điều chỉnh UI nhỏ ngoài roadmap | Rút gọn | Tự kiểm | Draft PR |
| Sửa nhỏ trong checkpoint roadmap | Rút gọn | B tại checkpoint | Theo quy trình checkpoint |
| Tính năng roadmap mới | Đầy đủ | B | Theo quy trình checkpoint |
| Thay đổi kiến trúc, hợp đồng, migration | Đầy đủ | B | Theo quy trình có review |
| Bảo mật, dữ liệu, quyền agent, CI | Theo ảnh hưởng thiết kế | B | Theo quy trình có review |
| Milestone và nghiệm thu | Kế thừa hồ sơ | B và con người theo yêu cầu | Theo exit gate |

<a id="high-risk"></a>

### Xác định thay đổi rủi ro cao

Bắt buộc review độc lập B khi thay đổi ảnh hưởng đến kiến trúc nền tảng và ranh giới crate; public API, CLI contract, JSON schema hoặc định dạng lưu trữ; database, migration, transaction và recovery; tính toàn vẹn của EPUB, bản dịch hoặc lịch sử revision; credential, bảo mật và quyền truy cập dữ liệu; provider, ngân sách, chi phí token và cơ chế thực thi; điều kiện nghiệm thu hoặc chất lượng kiểm thử; quyền hạn agent, quy trình review và CI bảo vệ dự án; hoặc thao tác có khả năng làm mất dữ liệu. Khi một nhiệm vụ thuộc nhiều nhóm, áp dụng mức kiểm tra cao nhất có liên quan.

<a id="dispatch"></a>

## Nhận việc và quy tắc dependency

| Quan hệ | Điều kiện nhận đầu vào |
|---|---|
| Task cùng checkpoint | Đầu ra kỹ thuật sẵn sàng và đã kiểm tra phần liên quan |
| Checkpoint khác cùng phase | Có verdict B hợp lệ, cho phép nhận trước công bố khi thẻ task quy định |
| Checkpoint khác phase | Đã review, merge và hậu kiểm |
| Checkpoint private | Manifest, verdict B và xác nhận bàn giao |
| Milestone | Đủ điều kiện nghiệm thu tương ứng |

1. Đọc [bảng tiến độ](../roadmap/ROADMAP.md#phase-status), [mốc đã thực hiện](../roadmap/ROADMAP.md#current-progress), lịch sử PR/commit đã gộp trên `rewrite/rust`, [graph](../roadmap/PARALLEL_TASKS.json), thẻ task và dependency trực tiếp (cùng `PLAN.md` cục bộ nếu máy hiện tại có bản nháp lượt đang chạy); ghim phiên bản đặc tả, ADR, AC/TC và quyết định hiệu lực. Dùng [Spec Kit](SPEC_KIT.md) theo đúng cấp độ.
2. Giữ thành viên checkpoint, cạnh dependency và cổng đã duyệt. Mỗi nhóm task trong cùng checkpoint dùng chung đầu ra theo thứ tự dependency và kiểm tích hợp chung trước khi giao B; không chặn nhầm giữa các task cùng checkpoint để chờ commit hay verdict riêng.
3. Đối chiếu HEAD, index, thay đổi trên đĩa, input local và các PR đã gộp/đang mở khi khôi phục hoặc tiếp nhận phiên. Các trường `status` và `parallelExamples` trong graph chỉ là ảnh chụp khi lập kế hoạch.
4. Khi chuyển máy (Windows ↔ Linux), ưu tiên merge xong checkpoint hiện tại vào `rewrite/rust` trước khi đổi máy; nếu buộc phải chuyển giữa chừng, đẩy nhánh và mở draft PR để đồng bộ mã nguồn, đồng thời không mặc định coi candidate ở máy mới là đã B `Đạt` khi thiếu bằng chứng review B hợp lệ (phải xác nhận hoặc chạy lại lượt B trên máy mới). Quyền nhận đầu vào checkpoint cùng phase trước công bố vẫn giữ nguyên khi bằng chứng B hợp lệ hiện diện trong cùng môi trường làm việc.

<a id="ownership"></a>

## Một người thao tác root

Giữ nguyên nguyên tắc **một người ghi, nhiều người đọc** trên checkout gốc. Nhiều agent có thể nghiên cứu, phân tích, đọc source và chuẩn bị kế hoạch cho nhiệm vụ độc lập song song; khi cần sửa file, O phân lượt viết tuần tự cho từng A và agent nhận lượt chỉ sửa trong phạm vi được giao. Không mặc định tạo worktree, checkout hoặc thư mục `target` riêng cho từng agent.

Chỉ người giữ lượt ghi dùng Git hoặc chạy tác vụ thay đổi trạng thái chung. Khi đổi lượt (kể cả bàn giao cho B), người trước dừng build, test, watcher, formatter và tác vụ ghi rồi xác nhận trả lượt; khi mất phiên, kiểm tra tiến trình và trạng thái thực trước khi tiếp quản. Trong lượt B review, A và O dừng mọi thao tác làm thay đổi candidate kể cả `PLAN.md` và `.specify/feature.json`; B chỉ dùng output thử riêng và ghi report B.

<a id="regression"></a>

## Bảo vệ hành vi, hợp đồng và xử lý lỗi

A (hoặc O phân công A) được sửa implementation đã merge trong phạm vi mục tiêu cho bug, refactor, tối ưu, đổi ranh giới nội bộ, nâng dependency hoặc xử lý conflict. Mọi thay đổi tuân thủ [ranh giới kiến trúc, hợp đồng dùng chung, xử lý lỗi, đặt tên và tổ chức thành phần](../../AGENTS.md#architecture-and-engineering-rules).

- Nêu lý do, hành vi phải giữ và căn cứ được duyệt; theo dõi caller, public API/CLI, dạng lưu, đường lỗi, UX, nền tảng và consumer liên quan. Giữ tương thích dữ liệu cũ và migration đã phát hành; ghi quyết định bền vững vào ADR thích hợp.
- Giữ hoặc bổ sung regression test bằng oracle độc lập; tái hiện lỗi trên baseline khi có thể; kiểm cả đường lỗi và hành vi lân cận. Cấm bỏ, skip, nới assertion, đổi golden theo output sai hoặc giảm gate để che regression.

<a id="review"></a>

## Quản lý tiến độ, candidate và review độc lập

[ROADMAP.md](../roadmap/ROADMAP.md#current-progress) (mục §2 và §8, theo dõi trong Git) là nguồn sự thật về tiến độ các milestone và đợt gom lớn, kết hợp với lịch sử PR/commit đã gộp trên `rewrite/rust` cho từng checkpoint lẻ giữa phase để mọi máy Windows và Linux đồng bộ trực tiếp qua `git pull`. File `PLAN.md` cục bộ chỉ là tùy chọn cho ghi chú nháp của lượt đang mở và không bắt buộc hiện diện trên bản clone mới; không cập nhật `PLAN.md` sau từng chỉnh sửa nhỏ.

- **Xác định candidate:** Dùng baseline commit, Git tree (`git write-tree`) và staged diff để xác định candidate; chỉ bổ sung SHA-256 cho đầu vào ngoài Git có ảnh hưởng thực tế; không sao chép toàn bộ repository hay toàn bộ tài liệu sang thư mục snapshot. Cập nhật tiến độ đơn thuần nằm ngoài candidate.
- **Handoff:** Công việc thông thường miễn B chỉ cần một bản tổng kết gọn trên mô tả PR (phạm vi, thay đổi, kiểm thử, kết quả, giới hạn). Checkpoint roadmap hoặc thay đổi rủi ro cao lập một [handoff tích hợp](templates/HANDOFF.md) cục bộ (trong phiên hoặc lưu tạm trong `docs/roadmap/evidence/`) cho cả lượt trước khi commit (kể cả khi nhiều A tham gia cùng checkpoint); khi mở PR công khai, bắt buộc ghi mã CP/task được phủ cùng dòng tối giản `B review: Đạt` trên mô tả PR (hoặc bình luận hậu kiểm), giữ sạch tiêu đề branch/commit/PR/merge và không đẩy nguyên văn log review lên PR.
- **Review và finding:** B đối chiếu candidate cục bộ lúc đầu và trước verdict, tự chạy kiểm tra cần thiết trên môi trường phù hợp và ghi một [report độc lập](templates/REVIEW.md) cục bộ (trong phiên hoặc lưu tạm trong `docs/roadmap/evidence/`) với verdict `Đạt`, `Cần sửa` hoặc `Chưa đủ bằng chứng`. Finding `P0–P2` chặn nghiệm thu phần liên quan; `P3` là khuyến nghị tùy chọn. Chỉ B đóng hoặc mở lại finding độc lập. Khi sửa finding, chạy lại phần kiểm bị ảnh hưởng và đường tích hợp liên quan; tái sử dụng kết quả còn hiệu lực khi candidate, đầu vào và phạm vi không đổi; không lặp nhiều lượt review trùng nhau giữa từng task, checkpoint và PR khi cùng một báo cáo hợp lệ đã bao phủ đúng phạm vi. Không đẩy nguyên văn log review nội bộ, tên model hay chi tiết finding lên PR công khai; trên mô tả PR chỉ cần dòng tối giản `B review: Đạt` kèm mã CP/task được phủ.

<a id="điều-kiện-hoàn-thành"></a>

### Điều kiện hoàn thành

Đóng checkpoint khi hoàn tất AC và kiểm tra bắt buộc của các task trong phạm vi, đồng bộ tài liệu liên quan, nhận verdict `Đạt` từ B trên đúng candidate (tái sử dụng verdict/kết quả còn hiệu lực nếu candidate, đầu vào và phạm vi không đổi), rồi hoàn tất công bố, hậu kiểm và cleanup theo [Git](GIT.md). Review cuối phase hoặc milestone kiểm toàn bộ ma trận, phần tích hợp, manual, quyết định còn mở, rollback, exit gate và xác nhận con người khi được yêu cầu.

<a id="escalation"></a>

## Thẩm quyền quyết định và chuyển Owner

Agent chủ động xử lý tổ chức code trong ranh giới được duyệt, chi tiết triển khai, refactor implementation đã merge trong phạm vi nhiệm vụ, bổ sung/cải thiện test, sửa lỗi build/lint/CI/dependency tương thích, xử lý finding của B, biên tập/tổ chức tài liệu, phân loại mức Spec Kit, chọn B khi Owner chưa chỉ định, và quản lý tài nguyên tạm cùng cleanup được cấp quyền.

Chỉ chuyển Owner khi cần thay đổi mục tiêu hoặc yêu cầu sản phẩm đã duyệt; thay đổi kiến trúc nền tảng hoặc hợp đồng quan trọng; thay đổi UX lớn; thay đổi ngân sách hoặc quyền dịch vụ trả phí; chấp nhận nguy cơ mất dữ liệu không phục hồi; chỉnh sửa `README.md` gốc và banner; nghiệm thu milestone cần con người; hoặc phát hành chính thức và thay đổi quyền nhánh. Khi gặp quyết định thuộc Owner, chỉ tạm dừng phần phụ thuộc trực tiếp và tiếp tục các công việc độc lập đủ điều kiện.
