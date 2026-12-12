use crate::navigation::Screen;
use crate::state::AppState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PaletteCommandId {
    OpenOverview,
    OpenVolumes,
    OpenImportEpub,
    OpenWorkspaceForm,
    OpenEditor,
    OpenReviewer,
    OpenSkills,
    OpenGlossary,
    OpenCharacters,
    OpenStoryContext,
    OpenImages,
    OpenExport,
    OpenTasks,
    OpenSettings,
    OpenDiagnostics,
    OpenHelp,
    NextTheme,
    ToggleSymbolMode,
    ImageSizeCycle,
    ImageSizeSmall,
    ImageSizeMedium,
    ImageSizeLarge,
    CycleCompanion,
    ToggleSidebar,
    ToggleInspector,
    ToggleFocusMode,
    TerminalSize(u16, u16),
    ToggleFullscreen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PaletteCommand {
    pub(crate) id: PaletteCommandId,
    pub(crate) category: &'static str,
    pub(crate) label: &'static str,
    pub(crate) key_hint: &'static str,
    pub(crate) requires_workspace: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PaletteMatch {
    pub(crate) command: &'static PaletteCommand,
    pub(crate) enabled: bool,
    pub(crate) rank: u8,
}

pub(crate) const PALETTE_COMMANDS: [PaletteCommand; 32] = [
    PaletteCommand {
        id: PaletteCommandId::OpenOverview,
        category: "Thư viện",
        label: "Mở Tổng quan Workspace",
        key_hint: "1",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenVolumes,
        category: "Thư viện",
        label: "Mở Tập & Chương (Volume Hero)",
        key_hint: "F2",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenImportEpub,
        category: "Thư viện",
        label: "Nhập tập truyện mới (Import EPUB)",
        key_hint: "I",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenWorkspaceForm,
        category: "Thư viện",
        label: "Tạo / Mở Workspace",
        key_hint: "O",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenEditor,
        category: "Dịch thuật",
        label: "Mở Editor Nhật-Việt (Phase 03)",
        key_hint: "2",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenReviewer,
        category: "Dịch thuật",
        label: "Mở Reviewer (Phase 04)",
        key_hint: "",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenSkills,
        category: "Ngữ cảnh",
        label: "Quản lý Skills (Phase 03)",
        key_hint: "3",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenGlossary,
        category: "Ngữ cảnh",
        label: "Bảng Thuật ngữ (Phase 03)",
        key_hint: "",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenCharacters,
        category: "Ngữ cảnh",
        label: "Hồ sơ Nhân vật (Phase 03)",
        key_hint: "",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenStoryContext,
        category: "Ngữ cảnh",
        label: "Ngữ cảnh truyện (Phase 06)",
        key_hint: "",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenImages,
        category: "Xuất bản",
        label: "Quản lý Hình ảnh & Quiet Viewer",
        key_hint: "4",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenExport,
        category: "Xuất bản",
        label: "Xuất bản EPUB 3.3 (Phase 07)",
        key_hint: "",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenTasks,
        category: "Hệ thống",
        label: "Mở Task Manager (Phase 05)",
        key_hint: "Ctrl+T",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenSettings,
        category: "Hệ thống",
        label: "Cài đặt ứng dụng & Theme",
        key_hint: "F10",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenDiagnostics,
        category: "Hệ thống",
        label: "Báo cáo & Diagnostics",
        key_hint: "Ctrl+D",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::OpenHelp,
        category: "Hệ thống",
        label: "Trợ giúp & Tra cứu phím tắt",
        key_hint: "F1",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::NextTheme,
        category: "Giao diện",
        label: "Đổi bộ Theme tiếp theo",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ToggleSymbolMode,
        category: "Giao diện",
        label: "Chuyển ký tự Unicode / ASCII Fallback",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ImageSizeCycle,
        category: "Giao diện",
        label: "Đổi kích thước ảnh Sixel tiếp theo",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ImageSizeSmall,
        category: "Giao diện",
        label: "Kích thước ảnh Sixel: Nhỏ",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ImageSizeMedium,
        category: "Giao diện",
        label: "Kích thước ảnh Sixel: Vừa",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ImageSizeLarge,
        category: "Giao diện",
        label: "Kích thước ảnh Sixel: Lớn",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::CycleCompanion,
        category: "Giao diện",
        label: "Xoay chế độ Shaula Companion",
        key_hint: "F3",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ToggleSidebar,
        category: "Giao diện",
        label: "Ẩn / hiện Contextual Sidebar",
        key_hint: "Ctrl+B",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::ToggleInspector,
        category: "Giao diện",
        label: "Ẩn / hiện Inspector Panel",
        key_hint: "Ctrl+I",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::ToggleFocusMode,
        category: "Giao diện",
        label: "Bật / tắt Focus Mode",
        key_hint: "F11",
        requires_workspace: true,
    },
    PaletteCommand {
        id: PaletteCommandId::TerminalSize(80, 24),
        category: "Terminal",
        label: "80 x 24",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::TerminalSize(100, 30),
        category: "Terminal",
        label: "100 x 30",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::TerminalSize(120, 40),
        category: "Terminal",
        label: "120 x 40",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::TerminalSize(160, 45),
        category: "Terminal",
        label: "160 x 45",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::TerminalSize(0, 0),
        category: "Terminal",
        label: "Theo cửa sổ",
        key_hint: "",
        requires_workspace: false,
    },
    PaletteCommand {
        id: PaletteCommandId::ToggleFullscreen,
        category: "Terminal",
        label: "Toàn màn hình (bật/tắt)",
        key_hint: if cfg!(windows) { "Alt+Enter" } else { "" },
        requires_workspace: false,
    },
];

pub(crate) fn filter_commands(query: &str, workspace_open: bool) -> Vec<PaletteMatch> {
    let trimmed = query.trim();
    let mut matches: Vec<PaletteMatch> = PALETTE_COMMANDS
        .iter()
        .filter_map(|command| {
            let enabled = !command.requires_workspace || workspace_open;
            let rank = if trimmed.is_empty() {
                if enabled { 0 } else { 3 }
            } else {
                let haystack = format!(
                    "{} {} {}",
                    command.category, command.label, command.key_hint
                );
                let match_rank = fuzzy_match_rank(trimmed, &haystack)?;
                if enabled { match_rank } else { match_rank + 2 }
            };
            Some(PaletteMatch {
                command,
                enabled,
                rank,
            })
        })
        .collect();
    if !trimmed.is_empty() || !workspace_open {
        matches.sort_by_key(|entry| entry.rank);
    }
    matches
}

pub(crate) fn first_enabled_index(matches: &[PaletteMatch]) -> Option<usize> {
    matches.iter().position(|entry| entry.enabled)
}

pub(crate) fn next_enabled_index(matches: &[PaletteMatch], current: usize, down: bool) -> usize {
    if matches.is_empty() {
        return 0;
    }
    let len = matches.len();
    for step in 1..=len {
        let candidate = if down {
            (current + step) % len
        } else {
            (current + len - (step % len)) % len
        };
        if matches[candidate].enabled {
            return candidate;
        }
    }
    current.min(len - 1)
}

pub(crate) fn apply_palette_command(state: &mut AppState, id: PaletteCommandId) {
    state.close_command_palette();
    match id {
        PaletteCommandId::ToggleFullscreen => state.fullscreen_requested = true,
        PaletteCommandId::TerminalSize(w, h) => state.resize_request = Some((w, h)),
        PaletteCommandId::OpenOverview => state.navigate_to(Screen::Overview),
        PaletteCommandId::OpenVolumes => state.navigate_to(Screen::VolumesAndChapters),
        PaletteCommandId::OpenImportEpub => state.navigate_to(Screen::ImportEpub),
        PaletteCommandId::OpenWorkspaceForm => state.open_workspace_form(),
        PaletteCommandId::OpenEditor => state.navigate_to(Screen::JapaneseVietnameseEditor),
        PaletteCommandId::OpenReviewer => state.navigate_to(Screen::Reviewer),
        PaletteCommandId::OpenSkills => state.navigate_to(Screen::SkillsAndContext),
        PaletteCommandId::OpenGlossary => state.navigate_to(Screen::Glossary),
        PaletteCommandId::OpenCharacters => state.navigate_to(Screen::CharacterArchive),
        PaletteCommandId::OpenStoryContext => state.navigate_to(Screen::StoryContext),
        PaletteCommandId::OpenImages => state.navigate_to(Screen::ImagesAndExport),
        PaletteCommandId::OpenExport => state.navigate_to(Screen::Export),
        PaletteCommandId::OpenTasks => state.navigate_to(Screen::Tasks),
        PaletteCommandId::OpenSettings => state.open_settings(),
        PaletteCommandId::OpenDiagnostics => state.navigate_to(Screen::Diagnostics),
        PaletteCommandId::OpenHelp => state.open_help(),
        PaletteCommandId::NextTheme => state.set_theme(state.theme().next()),
        PaletteCommandId::ToggleSymbolMode => state.toggle_symbol_mode(),
        PaletteCommandId::ImageSizeCycle => state.cycle_image_size(true),
        PaletteCommandId::ImageSizeSmall => {
            state.set_image_size(crate::theme::ImageSizePreset::Small)
        }
        PaletteCommandId::ImageSizeMedium => {
            state.set_image_size(crate::theme::ImageSizePreset::Medium)
        }
        PaletteCommandId::ImageSizeLarge => {
            state.set_image_size(crate::theme::ImageSizePreset::Large)
        }
        PaletteCommandId::CycleCompanion => state.cycle_companion_mode(),
        PaletteCommandId::ToggleSidebar => state.toggle_sidebar(),
        PaletteCommandId::ToggleInspector => state.toggle_inspector(),
        PaletteCommandId::ToggleFocusMode => state.toggle_focus_mode(),
    }
}

pub(crate) fn fold_search_text(input: &str) -> String {
    input
        .chars()
        .flat_map(char::to_lowercase)
        .map(fold_vietnamese_char)
        .collect()
}

pub(crate) fn fuzzy_match_rank(query: &str, target: &str) -> Option<u8> {
    let q_raw = query.to_lowercase();
    let t_raw = target.to_lowercase();
    if t_raw.contains(&q_raw) {
        return Some(0);
    }
    let q = fold_search_text(query);
    let t = fold_search_text(target);
    if q.is_empty() || t.contains(&q) {
        return Some(1);
    }
    let mut query_chars = q.chars().peekable();
    for ch in t.chars() {
        if query_chars.peek().is_some_and(|expected| *expected == ch) {
            query_chars.next();
            if query_chars.peek().is_none() {
                return Some(2);
            }
        }
    }
    None
}

fn fold_vietnamese_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ'
        | 'ẫ' | 'ậ' => 'a',
        'đ' => 'd',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở'
        | 'ỡ' | 'ợ' => 'o',
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{PaletteCommandId, filter_commands};

    #[test]
    fn filters_commands_with_vietnamese_folding_and_subsequence_match() {
        let theme_hits = filter_commands("bao cao", false);
        assert!(
            theme_hits
                .iter()
                .any(|entry| entry.command.id == PaletteCommandId::OpenDiagnostics)
        );
        assert!(!filter_commands("hinh anh", true).is_empty());
        assert!(filter_commands("xyz999", true).is_empty());
        let fuzzy_ed = filter_commands("env", true);
        assert!(
            fuzzy_ed
                .iter()
                .any(|entry| entry.command.id == PaletteCommandId::OpenEditor)
        );
    }

    #[test]
    fn disables_workspace_commands_when_no_workspace_is_open() {
        let hits = filter_commands("hình ảnh", false);
        let images = hits
            .iter()
            .find(|entry| entry.command.id == PaletteCommandId::OpenImages)
            .expect("OpenImages listed");
        assert!(!images.enabled);
    }
}
