use crate::navigation::Screen;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ComingSoonInfo {
    pub(crate) title: &'static str,
    pub(crate) phase: &'static str,
    pub(crate) summary: &'static str,
}

pub(crate) const fn info(screen: Screen) -> Option<ComingSoonInfo> {
    let phase = match screen.phase() {
        Some(phase) => phase,
        None => return None,
    };
    let summary = match screen {
        Screen::Reviewer => "Không có kết quả review giả. Tính năng này sẽ có khi tới Phase 04.",
        Screen::SkillsAndContext => {
            "Quản lý Skills UI sẽ hoàn thiện ở Phase 06 (core & CLI terms có từ Phase 03)."
        }
        Screen::Glossary => {
            "Glossary UI sẽ hoàn thiện ở Phase 06 (core & CLI terms có từ Phase 03)."
        }
        Screen::CharacterArchive => {
            "Character Archive UI sẽ hoàn thiện ở Phase 06 (core & CLI terms có từ Phase 03)."
        }
        Screen::StoryContext => "Story Context sẽ được triển khai trong Phase 06.",
        Screen::Tasks => "Task Manager sẽ được triển khai trong Phase 05.",
        Screen::Export => "Export sẽ được triển khai trong Phase 07.",
        Screen::Welcome
        | Screen::WorkspaceForm
        | Screen::Overview
        | Screen::VolumesAndChapters
        | Screen::ImportEpub
        | Screen::JapaneseVietnameseEditor
        | Screen::ImagesAndExport
        | Screen::SettingsReportsAndHelp
        | Screen::Diagnostics
        | Screen::Help => return None,
    };
    Some(ComingSoonInfo {
        title: screen.title(),
        phase,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::info;
    use crate::navigation::Screen;

    #[test]
    fn tc24_all_future_phase_routes_have_an_explicit_phase_and_no_mock_data() {
        let future = [
            Screen::Reviewer,
            Screen::SkillsAndContext,
            Screen::Glossary,
            Screen::CharacterArchive,
            Screen::StoryContext,
            Screen::Tasks,
            Screen::Export,
        ];
        assert_eq!(Screen::ALL.len(), 17);
        for screen in future {
            let view = info(screen).expect("future screen is a placeholder");
            assert!(view.phase.starts_with("Phase "));
            assert!(view.summary.contains("Phase "));
            assert!(!view.summary.contains("%"));
        }
        assert!(info(Screen::Overview).is_none());
        assert!(info(Screen::JapaneseVietnameseEditor).is_none());
        assert!(info(Screen::Welcome).is_none());
        assert!(info(Screen::ImportEpub).is_none());
    }
}
