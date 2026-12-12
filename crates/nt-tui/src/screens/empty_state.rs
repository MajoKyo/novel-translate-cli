use crate::navigation::Screen;

pub(crate) struct EmptyState {
    pub(crate) heading: &'static str,
    pub(crate) body: &'static str,
}

pub(crate) const fn empty_state(screen: Screen) -> EmptyState {
    match screen {
        Screen::Welcome => EmptyState {
            heading: "Novel Translate",
            body: "Mở hoặc tạo workspace để bắt đầu.",
        },
        Screen::WorkspaceForm => EmptyState {
            heading: "Tạo hoặc mở workspace",
            body: "Chọn thư mục bằng hộp thoại hoặc nhập đường dẫn trực tiếp.",
        },
        Screen::Overview => EmptyState {
            heading: "Workspace đã sẵn sàng",
            body: "Chưa có tập EPUB nào trong workspace này.",
        },
        Screen::VolumesAndChapters => EmptyState {
            heading: "Chưa có nguồn",
            body: "Chưa có cây sách hoặc chương nào để hiển thị.",
        },
        Screen::ImportEpub => EmptyState {
            heading: "Nhập EPUB",
            body: "Chọn EPUB nguồn để kiểm tra cấu trúc trước khi nhập.",
        },
        Screen::Tasks => EmptyState {
            heading: "Đang phát triển · Phase 05",
            body: "Task Manager chưa được triển khai.",
        },
        Screen::JapaneseVietnameseEditor => EmptyState {
            heading: "Đang phát triển · Phase 03",
            body: "Editor chưa được triển khai; không có bản dịch giả.",
        },
        Screen::Reviewer => EmptyState {
            heading: "Đang phát triển · Phase 04",
            body: "Reviewer chưa được triển khai; không có kết quả review giả.",
        },
        Screen::SkillsAndContext => EmptyState {
            heading: "Đang phát triển · Phase 03",
            body: "Skills chưa được triển khai.",
        },
        Screen::Glossary => EmptyState {
            heading: "Đang phát triển · Phase 03",
            body: "Glossary chưa được triển khai.",
        },
        Screen::CharacterArchive => EmptyState {
            heading: "Đang phát triển · Phase 03",
            body: "Character Archive chưa được triển khai.",
        },
        Screen::StoryContext => EmptyState {
            heading: "Đang phát triển · Phase 06",
            body: "Story Context chưa được triển khai.",
        },
        Screen::ImagesAndExport => EmptyState {
            heading: "Hình ảnh và tài nguyên",
            body: "Ảnh nguồn nằm trong Thư viện.\nĐang phát triển · Phase 07\nNhánh images/edit/ chưa khả dụng trong mốc này.",
        },
        Screen::Export => EmptyState {
            heading: "Đang phát triển · Phase 07",
            body: "Export chưa được triển khai.",
        },
        Screen::SettingsReportsAndHelp => EmptyState {
            heading: "Cài đặt giao diện",
            body: concat!(
                "Phiên bản: ",
                env!("CARGO_PKG_VERSION"),
                "\nChọn Theme, Companion hoặc kiểu ký tự để tùy chỉnh giao diện. AI Provider & Budget đang phát triển ở Phase 05."
            ),
        },
        Screen::Diagnostics => EmptyState {
            heading: "Chẩn đoán",
            body: "Chưa có sự kiện chẩn đoán nào trong phiên hiện tại.",
        },
        Screen::Help => EmptyState {
            heading: "Trợ giúp và phím tắt",
            body: "F1 mở trợ giúp theo màn hình. F3 hoặc Alt+C đổi chế độ Shaula Companion.",
        },
    }
}
