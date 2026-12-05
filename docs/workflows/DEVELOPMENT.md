# Thực hiện và review tại root

Owner giao mục tiêu, phạm vi và kế hoạch. A triển khai và mặc định kiêm điều phối. A tự chọn việc đủ đầu vào, sửa kỹ thuật, bàn giao checkpoint cho B do Owner chọn, xử lý finding, xác minh, [công bố và dọn](GIT.md), cập nhật PLAN rồi nhận việc kế tiếp trong phạm vi đã duyệt.

<a id="dispatch"></a>

## Nhận việc

1. Đọc dòng hiện hành trong PLAN, [graph](../roadmap/PARALLEL_TASKS.json), thẻ task và dependency trực tiếp. Ghim phiên bản đặc tả, ADR, AC/TC, đầu vào và quyết định liên quan. Phân xử theo phạm vi và phê duyệt của từng nguồn như [bản đồ tài liệu](../README.md). Nếu thiếu căn cứ, tìm lại đúng bản trước khi xử lý phần phụ thuộc.
2. Làm một task, hoặc đăng ký trước trong PLAN một nhóm 2–3 task gắn chặt với đầu ra kiểm được. Ghi phạm vi, trách nhiệm đối với hợp đồng chung và ID migration. Dùng [Spec Kit](SPEC_KIT.md) đúng đối tượng. Mỗi checkpoint (CP) có 1–3 task. Giữ thành viên, cạnh và cổng đã duyệt. Thứ tự số CP chỉ giúp tra cứu.
3. Các task trong cùng CP có thể dùng đầu ra của nhau theo thứ tự dependency và được nghiệm thu cùng nhau. Với đầu vào từ CP khác, chỉ nhận sau verdict Đạt bao phủ task cung cấp. Trong cùng phase có thể nhận trước công bố khi thẻ task cho phép. Giữa các phase phải ghim published head, merge SHA, ancestry, review và hậu kiểm của CP cung cấp. CP chỉ có tài liệu private dùng manifest và verdict đã bàn giao.
4. Đối chiếu HEAD, index, thay đổi trên đĩa, input local và trạng thái thực với receipt khi tiếp tục phiên. Các trường `status` và `parallelExamples` trong graph chỉ phản ánh kế hoạch. Giữ riêng trạng thái chờ dependency, chờ review, chờ công bố, chờ hậu kiểm và chờ người nghiệm thu.

<a id="ownership"></a>

## Một người thao tác root

Dùng duy nhất checkout gốc cho công việc mới. PLAN có một người ghi, mặc định là A. Mỗi việc đang mở chỉ cần mã task/CP, phạm vi, người giữ lượt, candidate, trạng thái, link bằng chứng và bước tiếp. Khi đổi vai, người trước dừng Git, build, test, watcher, formatter và các tác vụ nền có thể ghi. Xác nhận đã nhường quyền trước khi người sau thao tác. Khi mất phiên, kiểm tiến trình và identity trước khi tiếp quản.

Chỉ người giữ lượt dùng Git hoặc chạy tác vụ có thể thay đổi trạng thái chung. Nhiều người có thể đọc đầu vào cố định và phân tích song song. Trong lượt B, A dừng ghi kể cả PLAN và con trỏ Spec Kit. B chỉ dùng output thử riêng và ghi report của B. Chọn DB, profile, cổng và fixture biệt lập khi có nguy cơ nhiễm dữ liệu.

<a id="regression"></a>

## Bảo vệ hành vi và hợp đồng

A được sửa implementation đã merge ở bất kỳ phase nào trong phạm vi mục tiêu. Áp dụng cùng tiêu chuẩn cho bug, refactor, tối ưu, đổi ranh giới nội bộ, nâng dependency, xử lý conflict ở core hoặc test và sửa lỗi sau merge.

- Nêu lý do, hành vi phải giữ và căn cứ được duyệt. Nếu chạm nhiều miền, lần theo caller, public API/CLI, dạng lưu, lỗi, UX, nền tảng và consumer liên quan. Giữ tương thích dữ liệu cũ và migration đã phát hành. Ghi quyết định kỹ thuật có ảnh hưởng bền vững vào ADR thích hợp.
- Giữ hoặc bổ sung regression test. Tái hiện lỗi trên baseline khi có thể, kiểm cả đường lỗi và hành vi lân cận. Dùng oracle độc lập. Với thay đổi hiệu năng, so trên đầu vào và môi trường tương đương.
- Chỉ sửa kỳ vọng sai khi yêu cầu hiện hành xác định rõ kết quả đúng. Ghi căn cứ và kiểm lại coverage của cả hai phía khi giải conflict. Cấm bỏ, skip, nới assertion, đổi golden theo output sai hoặc giảm gate để che regression. B kiểm cả test và implementation.

<a id="review"></a>

## Cố định và kiểm độc lập

Trong lúc triển khai, A chạy ca nhỏ khi cần chẩn đoán. Khi hoàn tất CP, A kiểm tất cả AC/TC bắt buộc của từng task và các đường tích hợp trên bản ghép theo [chiến lược kiểm thử](TEST_STRATEGY.md). A chốt candidate đã kiểm, ghi kết quả vào một [handoff](templates/HANDOFF.md) theo revision, chuyển sang `Chờ review` và nhường root. B review một lượt cho toàn CP, kể cả khi CP có nhiều task hoặc chỉ thay tài liệu.

- **Bản Git.** Ghi commit nền, base tích hợp, branch và phạm vi. A stage đúng các file cho phép, gồm file mới, sau khi kiểm index không lẫn nội dung ngoài phạm vi. Ghim tree ID bằng `git write-tree`. Ghi diff theo base và parent dự kiến. Ghim thêm cấu hình, dependency, file untracked/ignored, spec, ADR, fixture và quyền ảnh hưởng kết quả bằng revision hoặc SHA-256. Với bản thuần private, dùng danh sách file và hash có thể đọc lại. Bảo toàn input thật khi không thể khôi phục từ Git.
- **Bắt đầu kiểm.** B dùng phiên và model khác A theo [AGENTS](../../AGENTS.md#independent-review). B đọc yêu cầu, AC và cổng trước nhận định của A. So HEAD, index với tree đã ghim, diff với base, thay đổi chưa stage và nội dung thực trên đĩa, kể cả input ngoài Git. Xử lý quy tắc xuống dòng khi cần so byte. Root có thay đổi độc lập được giữ nếu chứng minh chúng không ảnh hưởng candidate.
- **Kết luận.** B tự chạy kiểm tra phù hợp, xem assertion, consumer, failure path, test discovery, oracle và kiểm thủ công. Ghi môi trường, lệnh, số ca liên quan thực chạy, kết quả và giới hạn. So lại identity trước khi viết [report độc lập](templates/REVIEW.md). B giữ nguyên source, test chính thức, tài liệu, PLAN và report của A. B trả lượt cho A.
- **Verdict.** Chọn một trong `Đạt`, `Cần sửa`, `Chưa đủ bằng chứng`. Mỗi finding có ID ổn định, ảnh hưởng, căn cứ và cách tái hiện. P0–P2 vi phạm nghĩa vụ hoặc AC và chặn nghiệm thu phạm vi tương ứng. P3 là đề nghị tùy chọn. Ghi riêng đề nghị tùy chọn. Thiếu kiểm bắt buộc hoặc có writer chen ngang khiến identity bất định thì giữ chờ xác minh. Khi chờ model B do Owner chọn, giữ `Chờ review`.
- **Sửa và kiểm lại.** A sửa hoặc phản hồi bằng spec/test. Chỉ B đóng hoặc mở lại finding. Giữ report từng vòng. Nếu chỉ bổ sung bằng chứng, đối chiếu lại cùng candidate. Đổi source, test, base, contract hoặc căn cứ thì ghim revision mới và B kiểm lại phần bị ảnh hưởng cùng bản tích hợp. Cập nhật tiến độ thuần túy nằm ngoài candidate.

## Điều kiện hoàn thành

Để hoàn thành CP, A đồng bộ tài liệu và đáp ứng các AC, phép kiểm bắt buộc của từng task. B ghi một verdict cho các task và phần tích hợp trong cùng báo cáo. Chỉ đóng CP khi B kết luận Đạt trên đúng candidate. Nếu checkpoint và mốc bàn giao PR dùng đúng candidate và cùng đầu vào, dùng lại verdict cùng các kết quả còn hiệu lực. Công bố và xác nhận consumer theo [Git](GIT.md).

Review cuối phase hoặc cổng từng phần kiểm toàn bộ ma trận, phạm vi tích hợp, manual, quyết định còn mở, rollback và exit gate trên candidate cuối. Với M0 giữ từng cổng và giới hạn nền tảng. Với M2–M9 kiểm các milestone tiên quyết, bài thử và xác nhận con người khi được yêu cầu. Kết quả giả lập, test rỗng hoặc một bản build thành công chỉ chứng minh phần đã thực sự kiểm.

<a id="escalation"></a>

## Quyết định thuộc Owner

A tự xử lý chi tiết triển khai, tổ chức code, dependency trong giới hạn, lỗi CI, tài liệu, finding, kiểm thử, Git và cleanup được cấp. Truy lại phê duyệt đã có trước khi chuyển quyết định.

Hỏi Owner khi cần đổi mục tiêu, phạm vi hay yêu cầu đã duyệt, kiến trúc nền tảng, hợp đồng quan trọng, UX lớn, ngân sách, ranh giới bảo mật/quyền dữ liệu, hoặc chấp nhận rủi ro mất dữ liệu không phục hồi. Gửi quyết định phát hành và nghiệm thu milestone đến đúng người. Tôn trọng quyền riêng về README và nhánh trong [quy trình Git](GIT.md).

Nêu ngắn vấn đề, lý do cần quyết định, phương án, khuyến nghị và tác động. Ghi blocker, chỉ dừng phần phụ thuộc và tiếp tục việc độc lập đủ điều kiện khi root an toàn. Với trở ngại kỹ thuật, tự thử cách khắc phục hợp lệ, ghi phần chưa xác minh và báo chặn cụ thể nếu hết cách.
