use crate::navigation::Screen;
use crate::theme::SymbolMode;

pub(crate) const fn help_summary(screen: Screen) -> &'static str {
    match screen {
        Screen::Welcome => "Welcome: C tạo workspace, O mở workspace, F10 cài đặt, F1 trợ giúp.",
        Screen::WorkspaceForm => {
            "Chọn thư mục hoặc nhập đường dẫn, dùng Tab để chuyển giữa các điều khiển."
        }
        Screen::Overview => "Workspace chưa có EPUB. Dùng mục Nhập EPUB để chọn nguồn.",
        Screen::VolumesAndChapters => "Chưa có nguồn. Cây sách và danh sách chương chưa khả dụng.",
        Screen::ImportEpub => "Chọn EPUB nguồn để xem cấu trúc và nhập vào workspace.",
        Screen::Tasks => "Task Manager đang phát triển ở Phase 05.",
        Screen::JapaneseVietnameseEditor => {
            "Editor đang phát triển ở Phase 03; chưa có bản dịch giả."
        }
        Screen::Reviewer => "Reviewer đang phát triển ở Phase 04; chưa có kết quả giả.",
        Screen::SkillsAndContext => "Skills đang phát triển ở Phase 03.",
        Screen::Glossary => "Glossary đang phát triển ở Phase 03.",
        Screen::CharacterArchive => "Character Archive đang phát triển ở Phase 03.",
        Screen::StoryContext => "Story Context đang phát triển ở Phase 06.",
        Screen::ImagesAndExport => {
            "Ảnh nguồn Phase 02 được xem trong Thư viện; nhánh images/edit/ đang phát triển ở Phase 07."
        }
        Screen::Export => "Export đang phát triển ở Phase 07.",
        Screen::SettingsReportsAndHelp => {
            "Theme, Companion và Unicode/ASCII được cấu hình tại màn này. AI Provider & Budget đang phát triển ở Phase 05."
        }
        Screen::Diagnostics => "Nhật ký chẩn đoán của phiên hiện tại.",
        Screen::Help => {
            "F1 trợ giúp · F3/Alt+C Companion · F10 Cài đặt · Ctrl+B Sidebar · Ctrl+I Inspector · F11 Focus mode."
        }
    }
}

pub(crate) fn help_summary_with_symbols(screen: Screen, mode: SymbolMode) -> String {
    let summary = help_summary(screen);
    if mode == SymbolMode::Unicode {
        return summary.to_owned();
    }
    summary
        .replace('·', "|")
        .replace("↑/↓", "Up/Down")
        .replace("←/→", "Left/Right")
}
