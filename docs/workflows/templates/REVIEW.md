# Review độc lập của B

Mỗi lượt có report và verdict riêng. Giữ ID khi kiểm lại finding.

- ID checkpoint hoặc milestone, các task trong phạm vi và revision. Ghi model do Owner chọn, cấu hình được chỉ định và runtime thực tế nếu biết. Xác nhận B khác model A và dùng phiên riêng.
- Căn cứ đọc trước handoff, AC/TC, dependency, giới hạn và quyết định áp dụng.
- Baseline, tree/diff tích hợp hoặc manifest, file ngoài Git, identity lúc nhận và trước verdict. Ghi bất kỳ thay đổi nào trong lượt.
- Kiểm độc lập từng AC, caller, failure path, regression, assertion và oracle. Ghi lệnh, nền tảng, tên/số ca thực chạy, kết quả, manual và phần chưa kiểm.
- Mỗi finding có ID, mức ảnh hưởng, bằng chứng/cách tái hiện, kết quả mong đợi và thực tế. Khi kiểm lại, đối chiếu phản hồi A và đóng hoặc mở lại ID. Tách ý kiến tùy chọn.
- Với CP/phase/cổng, kiểm toàn bộ phạm vi tích hợp và exit gate, tương thích, khôi phục, bài thử Owner, phần còn chờ và consumer đủ điều kiện. Nếu gộp báo cáo, nêu rõ kết quả từng phạm vi.
- Chọn đúng một verdict **Đạt**, **Cần sửa** hoặc **Chưa đủ bằng chứng** cho phạm vi bàn giao. Ghi lý do, việc cần tiếp tục, probe cần giữ và trả lượt cho A.
