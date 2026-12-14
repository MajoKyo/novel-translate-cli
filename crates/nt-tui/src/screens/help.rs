use crate::navigation::Screen;
use crate::palette::fuzzy_match_rank;
use crate::theme::SymbolMode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ShortcutStatus {
    Ready,
    Planned(&'static str),
}

impl ShortcutStatus {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ready => "Có sẵn",
            Self::Planned(phase) => phase,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ShortcutEntry {
    pub(crate) keys: &'static str,
    pub(crate) keys_ascii: &'static str,
    pub(crate) context: &'static str,
    pub(crate) description: &'static str,
    pub(crate) description_ascii: &'static str,
    pub(crate) status: ShortcutStatus,
}

impl ShortcutEntry {
    pub(crate) const fn display_keys(self, mode: SymbolMode) -> &'static str {
        match mode {
            SymbolMode::Unicode => self.keys,
            SymbolMode::Ascii => self.keys_ascii,
        }
    }

    pub(crate) const fn display_description(self, mode: SymbolMode) -> &'static str {
        match mode {
            SymbolMode::Unicode => self.description,
            SymbolMode::Ascii => self.description_ascii,
        }
    }
}

pub(crate) const SHORTCUT_ENTRIES: [ShortcutEntry; 17] = [
    ShortcutEntry {
        keys: "F1",
        keys_ascii: "F1",
        context: "Toàn cục",
        description: "Mở trợ giúp theo ngữ cảnh & bảng phím tắt có tìm kiếm",
        description_ascii: "Mo tro giup theo ngu canh & bang phim tat co tim kiem",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Ctrl+P",
        keys_ascii: "Ctrl+P",
        context: "Toàn cục",
        description: "Mở Command Palette tìm kiếm nhanh & chạy mọi lệnh",
        description_ascii: "Mo Command Palette tim kiem nhanh & chay moi lenh",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "F2",
        keys_ascii: "F2",
        context: "Thư viện",
        description: "Mở \"Thao tác khác\" cho tập & chương (đổi tên/gộp/tách/scope)",
        description_ascii: "Mo \"Thao tac khac\" cho tap & chuong (doi ten/gop/tach/scope)",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "F3 / Alt+C",
        keys_ascii: "F3 / Alt+C",
        context: "Toàn cục",
        description: "Xoay chế độ Shaula Companion (Expanded/Compact/Event/Hidden)",
        description_ascii: "Xoay che do Shaula Companion (Expanded/Compact/Event/Hidden)",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "F10",
        keys_ascii: "F10",
        context: "Toàn cục",
        description: "Mở / đóng Cài đặt 4 danh mục (Theme, Companion, Unicode/ASCII)",
        description_ascii: "Mo / dong Cai dat 4 danh muc (Theme, Companion, Unicode/ASCII)",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Ctrl+D",
        keys_ascii: "Ctrl+D",
        context: "Toàn cục",
        description: "Mở Báo cáo & Nhật ký Diagnostics (DiagnosticStore 256 mục)",
        description_ascii: "Mo Bao cao & Nhat ky Diagnostics (DiagnosticStore 256 muc)",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Ctrl+T",
        keys_ascii: "Ctrl+T",
        context: "Toàn cục",
        description: "Mở Task Manager (Đang phát triển ở Phase 05)",
        description_ascii: "Mo Task Manager (Dang phat trien o Phase 05)",
        status: ShortcutStatus::Planned("Phase 05"),
    },
    ShortcutEntry {
        keys: "1–4 / Alt+1–4",
        keys_ascii: "1-4 / Alt+1-4",
        context: "Toàn cục (ngoài ô nhập)",
        description: "Chuyển 4 nhóm: Thư viện, Dịch thuật, Ngữ cảnh, Xuất bản",
        description_ascii: "Chuyen 4 nhom: Thu vien, Dich thuat, Ngu canh, Xuat ban",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Tab / Shift+Tab",
        keys_ascii: "Tab / Shift+Tab",
        context: "Toàn cục / Overlay",
        description: "Chuyển focus giữa vùng shell hoặc khóa bên trong Overlay đang mở",
        description_ascii: "Chuyen focus giua vung shell hoac khoa ben trong Overlay dang mo",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Ctrl+B / Ctrl+I",
        keys_ascii: "Ctrl+B / Ctrl+I",
        context: "Toàn cục",
        description: "Ẩn / hiện Contextual Sidebar và Inspector Panel",
        description_ascii: "An / hien Contextual Sidebar va Inspector Panel",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "F11",
        keys_ascii: "F11",
        context: "Toàn cục",
        description: "Bật / tắt Focus Mode tối đa vùng làm việc",
        description_ascii: "Bat / tat Focus Mode toi da vung lam viec",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "/",
        keys_ascii: "/",
        context: "Thư viện / Trợ giúp",
        description: "Bật ô lọc tìm chương (hoặc lọc phím tắt) có Text Input Guard",
        description_ascii: "Bat o loc tim chuong (hoac loc phim tat) co Text Input Guard",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "O / S / U / G",
        keys_ascii: "O / S / U / G",
        context: "Image Viewer",
        description: "Mở thư mục ảnh / Lưu bản sao / Vị trí truyện / Nhảy tới ảnh",
        description_ascii: "Mo thu muc anh / Luu ban sao / Vi tri truyen / Nhay toi anh",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "← / → / Esc",
        keys_ascii: "Left / Right / Esc",
        context: "Image Viewer / Overlay",
        description: "Chuyển ảnh trước-sau / Đóng overlay hoặc trở về đúng vị trí cũ",
        description_ascii: "Chuyen anh truoc-sau / Dong overlay hoac tro ve dung vi tri cu",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "C / O",
        keys_ascii: "C / O",
        context: "Welcome / Overview",
        description: "Tạo workspace mới hoặc mở workspace hiện có",
        description_ascii: "Tao workspace moi hoac mo workspace hien co",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "e / Ctrl+S",
        keys_ascii: "e / Ctrl+S",
        context: "Editor",
        description: "Vào chế độ sửa / Lưu revision bản dịch mới",
        description_ascii: "Vao che do sua / Luu revision ban dich moi",
        status: ShortcutStatus::Ready,
    },
    ShortcutEntry {
        keys: "Ctrl+C",
        keys_ascii: "Ctrl+C",
        context: "Toàn cục",
        description: "Thoát ứng dụng an toàn và khôi phục terminal",
        description_ascii: "Thoat ung dung an toan va khoi phuc terminal",
        status: ShortcutStatus::Ready,
    },
];

pub(crate) fn filter_shortcuts(query: &str, screen: Screen) -> Vec<&'static ShortcutEntry> {
    let trimmed = query.trim();
    let mut entries: Vec<(&'static ShortcutEntry, u8)> = SHORTCUT_ENTRIES
        .iter()
        .filter_map(|entry| {
            let context_boost = if is_context_priority(entry.context, screen) {
                0
            } else {
                10
            };
            if trimmed.is_empty() {
                return Some((entry, context_boost));
            }
            let haystack = format!(
                "{} {} {} {}",
                entry.keys,
                entry.context,
                entry.description,
                entry.status.label()
            );
            let rank = fuzzy_match_rank(trimmed, &haystack)?;
            Some((entry, context_boost + rank))
        })
        .collect();
    entries.sort_by_key(|(_, score)| *score);
    entries.into_iter().map(|(entry, _)| entry).collect()
}

fn is_context_priority(context: &str, screen: Screen) -> bool {
    match screen {
        Screen::Welcome => context.contains("Welcome") || context.contains("Toàn cục"),
        Screen::Overview | Screen::VolumesAndChapters => {
            context.contains("Thư viện") || context.contains("Toàn cục")
        }
        Screen::ImagesAndExport => context.contains("Image Viewer"),
        Screen::JapaneseVietnameseEditor => context.contains("Editor"),
        _ => context.contains("Toàn cục"),
    }
}

pub(crate) const fn help_summary(screen: Screen) -> &'static str {
    match screen {
        Screen::Welcome => {
            "Welcome: C tạo workspace, O mở workspace, Ctrl+P palette, F10 cài đặt, F1 trợ giúp."
        }
        Screen::WorkspaceForm => {
            "Chọn thư mục hoặc nhập đường dẫn, dùng Tab để chuyển giữa các điều khiển."
        }
        Screen::Overview => "Workspace chưa có EPUB. Dùng mục Nhập EPUB để chọn nguồn.",
        Screen::VolumesAndChapters => "Chưa có nguồn. Cây sách và danh sách chương chưa khả dụng.",
        Screen::ImportEpub => "Chọn EPUB nguồn để xem cấu trúc và nhập vào workspace.",
        Screen::Tasks => "Task Manager đang phát triển ở Phase 05.",
        Screen::JapaneseVietnameseEditor => {
            "Editor Nhật–Việt: e/Enter sửa nhiều dòng, Ctrl+S lưu revision, h xem lịch sử, y đồng bộ Markdown."
        }
        Screen::Reviewer => "Reviewer đang phát triển ở Phase 04; chưa có kết quả giả.",
        Screen::SkillsAndContext => "Skills UI đang phát triển ở Phase 06.",
        Screen::Glossary => {
            "Glossary UI đang phát triển ở Phase 06 (dùng CLI `terms` từ Phase 03)."
        }
        Screen::CharacterArchive => "Character Archive UI đang phát triển ở Phase 06.",
        Screen::StoryContext => "Story Context đang phát triển ở Phase 06.",
        Screen::ImagesAndExport => {
            "Ảnh nguồn Phase 02 được xem trong Thư viện; nhánh images/edit/ đang phát triển ở Phase 07."
        }
        Screen::Export => "Export đang phát triển ở Phase 07.",
        Screen::SettingsReportsAndHelp => {
            "Theme, Companion và Unicode/ASCII được cấu hình tại màn này. AI Provider & Budget đang phát triển ở Phase 05."
        }
        Screen::Diagnostics => "Nhật ký chẩn đoán của phiên hiện tại (DiagnosticStore).",
        Screen::Help => {
            "F1 trợ giúp · Ctrl+P Palette · F2 Thao tác khác · F3/Alt+C Companion · F10 Cài đặt · Ctrl+D Diagnostics."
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
