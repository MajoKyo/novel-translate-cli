# Bàn giao của A

Ghi một bản theo revision trong evidence nội bộ. Chỉ dùng các mục áp dụng.

- ID checkpoint hoặc milestone, revision, các task và giao tiếp thuộc phạm vi B cần kết luận.
- Mục tiêu, dependency đã nhận, nhiệm vụ/AC/TC, spec, ADR, quyền và quyết định còn mở. Ghi bản hoặc hash của đầu vào.
- Branch, base/head, parent dự kiến, index tree, cách xem diff, thay đổi ngoài phạm vi. Ghim cả file mới và input riêng có ảnh hưởng. Với CP private, ghi manifest và cách đọc lại.
- Thay đổi, lý do, caller bị ảnh hưởng, hành vi/hợp đồng, dữ liệu cũ, đường lỗi, khả năng khôi phục và regression. Nêu căn cứ nếu sửa oracle.
- Đối chiếu từng AC với test, assertion, lệnh, môi trường, số ca thực chạy, kết quả, thủ công và phần thiếu. Ghi đường dẫn bằng chứng.
- Kết quả tự kiểm, phản hồi từng finding theo ID, giới hạn, tình trạng freeze, vị trí report B và vai nhận lượt.
- Khi giao CP/phase, ghi phạm vi tích hợp, exit gate, manual, bài thử Owner, consumer và nghĩa vụ còn mở. Sau review, ghi riêng kết quả [công bố và cleanup](../GIT.md) vào receipt hoặc PLAN.
