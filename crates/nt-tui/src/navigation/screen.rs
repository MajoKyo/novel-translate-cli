#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TopbarGroup {
    Library,
    Translation,
    Context,
    Publishing,
}

impl TopbarGroup {
    pub(crate) const ALL: [Self; 4] = [
        Self::Library,
        Self::Translation,
        Self::Context,
        Self::Publishing,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Library => "Thư viện",
            Self::Translation => "Dịch thuật",
            Self::Context => "Ngữ cảnh",
            Self::Publishing => "Xuất bản",
        }
    }

    pub(crate) const fn key(self) -> char {
        match self {
            Self::Library => '1',
            Self::Translation => '2',
            Self::Context => '3',
            Self::Publishing => '4',
        }
    }

    pub(crate) const fn first_screen(self) -> Screen {
        match self {
            Self::Library => Screen::Overview,
            Self::Translation => Screen::JapaneseVietnameseEditor,
            Self::Context => Screen::SkillsAndContext,
            Self::Publishing => Screen::ImagesAndExport,
        }
    }
}

/// The 17 user-visible routes in the approved TUI v0.4 screen inventory.
/// Workspace forms and global utilities stay routable without pretending that
/// unfinished Phase 03–07 behavior exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Screen {
    Welcome,
    WorkspaceForm,
    Overview,
    VolumesAndChapters,
    ImportEpub,
    JapaneseVietnameseEditor,
    Reviewer,
    SkillsAndContext,
    Glossary,
    CharacterArchive,
    StoryContext,
    Tasks,
    ImagesAndExport,
    Export,
    SettingsReportsAndHelp,
    Diagnostics,
    Help,
}

impl Screen {
    pub(crate) const ALL: [Self; 17] = [
        Self::Welcome,
        Self::WorkspaceForm,
        Self::Overview,
        Self::VolumesAndChapters,
        Self::ImportEpub,
        Self::JapaneseVietnameseEditor,
        Self::Reviewer,
        Self::SkillsAndContext,
        Self::Glossary,
        Self::CharacterArchive,
        Self::StoryContext,
        Self::Tasks,
        Self::ImagesAndExport,
        Self::Export,
        Self::SettingsReportsAndHelp,
        Self::Diagnostics,
        Self::Help,
    ];

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Welcome => "Chào mừng",
            Self::WorkspaceForm => "Workspace",
            Self::Overview => "Tổng quan",
            Self::VolumesAndChapters => "Tập và chương",
            Self::ImportEpub => "Nhập EPUB",
            Self::Tasks => "Task Manager",
            Self::JapaneseVietnameseEditor => "Editor",
            Self::Reviewer => "Reviewer",
            Self::SkillsAndContext => "Skills",
            Self::Glossary => "Glossary",
            Self::CharacterArchive => "Character Archive",
            Self::StoryContext => "Story Context",
            Self::ImagesAndExport => "Hình ảnh",
            Self::Export => "Export",
            Self::SettingsReportsAndHelp => "Cài đặt",
            Self::Diagnostics => "Chẩn đoán",
            Self::Help => "Trợ giúp",
        }
    }

    pub(crate) const fn topbar_group(self) -> Option<TopbarGroup> {
        match self {
            Self::Overview | Self::VolumesAndChapters | Self::ImportEpub => {
                Some(TopbarGroup::Library)
            }
            Self::JapaneseVietnameseEditor | Self::Reviewer => Some(TopbarGroup::Translation),
            Self::SkillsAndContext
            | Self::Glossary
            | Self::CharacterArchive
            | Self::StoryContext => Some(TopbarGroup::Context),
            Self::ImagesAndExport | Self::Export => Some(TopbarGroup::Publishing),
            Self::Welcome
            | Self::WorkspaceForm
            | Self::Tasks
            | Self::SettingsReportsAndHelp
            | Self::Diagnostics
            | Self::Help => None,
        }
    }

    pub(crate) const fn phase(self) -> Option<&'static str> {
        match self {
            Self::JapaneseVietnameseEditor
            | Self::SkillsAndContext
            | Self::Glossary
            | Self::CharacterArchive => Some("Phase 03"),
            Self::Reviewer => Some("Phase 04"),
            Self::Tasks => Some("Phase 05"),
            Self::StoryContext => Some("Phase 06"),
            Self::Export => Some("Phase 07"),
            Self::Welcome
            | Self::WorkspaceForm
            | Self::Overview
            | Self::VolumesAndChapters
            | Self::ImportEpub
            | Self::ImagesAndExport
            | Self::SettingsReportsAndHelp
            | Self::Diagnostics
            | Self::Help => None,
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Welcome => 0,
            Self::WorkspaceForm => 1,
            Self::Overview => 2,
            Self::VolumesAndChapters => 3,
            Self::ImportEpub => 4,
            Self::JapaneseVietnameseEditor => 5,
            Self::Reviewer => 6,
            Self::SkillsAndContext => 7,
            Self::Glossary => 8,
            Self::CharacterArchive => 9,
            Self::StoryContext => 10,
            Self::Tasks => 11,
            Self::ImagesAndExport => 12,
            Self::Export => 13,
            Self::SettingsReportsAndHelp => 14,
            Self::Diagnostics => 15,
            Self::Help => 16,
        }
    }

    pub(crate) fn group_screens(group: TopbarGroup) -> &'static [Self] {
        match group {
            TopbarGroup::Library => &[Self::Overview, Self::VolumesAndChapters, Self::ImportEpub],
            TopbarGroup::Translation => &[Self::JapaneseVietnameseEditor, Self::Reviewer],
            TopbarGroup::Context => &[
                Self::SkillsAndContext,
                Self::Glossary,
                Self::CharacterArchive,
                Self::StoryContext,
            ],
            TopbarGroup::Publishing => &[Self::ImagesAndExport, Self::Export],
        }
    }
}
