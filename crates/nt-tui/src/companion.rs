use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CompanionMode {
    Expanded,
    #[default]
    Compact,
    EventOnly,
    Hidden,
}

impl CompanionMode {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 4] =
        [Self::Compact, Self::Expanded, Self::EventOnly, Self::Hidden];

    #[allow(dead_code)]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Expanded => "Expanded",
            Self::EventOnly => "Event-only",
            Self::Hidden => "Hidden",
        }
    }

    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Compact => Self::Expanded,
            Self::Expanded => Self::EventOnly,
            Self::EventOnly => Self::Hidden,
            Self::Hidden => Self::Compact,
        }
    }

    pub(crate) const fn previous(self) -> Self {
        match self {
            Self::Compact => Self::Hidden,
            Self::Expanded => Self::Compact,
            Self::EventOnly => Self::Expanded,
            Self::Hidden => Self::EventOnly,
        }
    }

    pub(crate) const fn rows(self) -> u16 {
        match self {
            Self::Compact | Self::EventOnly => 1,
            Self::Expanded => 3,
            Self::Hidden => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(dead_code)] // Producers for the remaining application events arrive in later roadmap phases.
pub(crate) enum CompanionEvent {
    #[default]
    Welcome,
    WorkspaceCreated,
    WorkspaceOpened,
    ImportStarted,
    ImportCompleted,
    Translating,
    TranslationCompleted,
    Reviewing,
    Warning,
    Error,
    Exporting,
    ExportCompleted,
    Idle,
    NoWorkspace,
}

impl CompanionEvent {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 14] = [
        Self::Welcome,
        Self::WorkspaceCreated,
        Self::WorkspaceOpened,
        Self::ImportStarted,
        Self::ImportCompleted,
        Self::Translating,
        Self::TranslationCompleted,
        Self::Reviewing,
        Self::Warning,
        Self::Error,
        Self::Exporting,
        Self::ExportCompleted,
        Self::Idle,
        Self::NoWorkspace,
    ];

    pub(crate) const fn status(self) -> &'static str {
        match self {
            Self::Welcome | Self::WorkspaceOpened | Self::Idle => "Sẵn sàng",
            Self::WorkspaceCreated
            | Self::TranslationCompleted
            | Self::ImportCompleted
            | Self::ExportCompleted => "Hoàn tất",
            Self::ImportStarted | Self::Translating | Self::Reviewing | Self::Exporting => {
                "Đang thực hiện"
            }
            Self::Warning => "Cần chú ý",
            Self::Error => "Có lỗi",
            Self::NoWorkspace => "Đang chờ",
        }
    }

    pub(crate) const fn is_transient(self) -> bool {
        matches!(
            self,
            Self::Welcome
                | Self::WorkspaceCreated
                | Self::WorkspaceOpened
                | Self::ImportCompleted
                | Self::TranslationCompleted
                | Self::Warning
                | Self::Error
                | Self::ExportCompleted
                | Self::NoWorkspace
        )
    }

    pub(crate) const fn dialogue(self, variant: u8) -> &'static str {
        let index = (variant % 2) as usize;
        let lines = match self {
            Self::Welcome => [
                "Masterrr~! Hôm nay mình cùng chọn một câu chuyện để bắt đầu nhé!",
                "Thư viện Ánh Sao đã sẵn sàng rồi, Master thong thả chọn hành trình nha~",
            ],
            Self::WorkspaceCreated => [
                "Một hành trình mới bắt đầu rồi, Master ơi! Workspace đã được tạo.",
                "Yayyy! Workspace mới tinh luôn. Master có thể nhập tập EPUB đầu tiên~",
            ],
            Self::WorkspaceOpened => [
                "Mừng Master trở lại thư viện~! Dữ liệu vẫn ở nguyên trong workspace.",
                "Chào Master quay lại nhé! Mình tiếp tục từ nơi đang làm dở thôi~",
            ],
            Self::ImportStarted => [
                "Em đang chuẩn bị cấu trúc EPUB cho Master đây!",
                "Đang đọc mục lục và tài nguyên nguồn... chờ em một chút nhé~",
            ],
            Self::ImportCompleted => [
                "Yayyy! Tập truyện đã sẵn sàng để Master kiểm tra cấu trúc.",
                "Nhập tập hoàn tất rồi Master ơi! Nguồn gốc vẫn được giữ nguyên.",
            ],
            Self::Translating => [
                "Cố lên Master~! Mình cứ đi từng đoạn một cho thật chắc nhé.",
                "Em ở đây cổ vũ Master, thong thả làm cho tốt nha~",
            ],
            Self::TranslationCompleted => [
                "Một bước nữa đã xong rồi Master ơi! Có thể tiếp tục sang phần kiểm tra.",
                "Hoàn thành rồi nhé! Mình xem lại nội dung cẩn thận thôi~",
            ],
            Self::Reviewing => [
                "Hmm... em đang chờ Master đối chiếu nội dung và nguyên tác.",
                "Mình kiểm tra từng điểm thật kỹ nhé Master~",
            ],
            Self::Warning => [
                "Master ơi, có cảnh báo cần xem lại trước khi tiếp tục.",
                "Khoan một chút nhé Master, mình kiểm tra thông báo này đã~",
            ],
            Self::Error => [
                "Ểểể?! Có lỗi kỹ thuật rồi. Master xem phần chẩn đoán để biết cách xử lý nhé.",
                "Ui da, có trục trặc kỹ thuật rồi Master ơi. Chi tiết lỗi vẫn nằm trong chẩn đoán nha.",
            ],
            Self::Exporting => [
                "Đang chuẩn bị gói xuất và kiểm tra EPUB đây~",
                "Em đang chờ bước đóng gói hoàn tất nhé Master~",
            ],
            Self::ExportCompleted => [
                "Bước xuất đã hoàn tất rồi Master ơi!",
                "Yayyy! Gói xuất đã sẵn sàng để Master kiểm tra~",
            ],
            Self::Idle => [
                "Em ở đây nếu Master cần giúp nhé~",
                "Mọi thứ đang yên ả. Master cứ thong thả nha~",
            ],
            Self::NoWorkspace => [
                "Mình mở hoặc tạo một workspace nhé Master~",
                "Thư viện đang đợi Master chọn workspace để bắt đầu hành trình!",
            ],
        };
        lines[index]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ShaulaCompanion {
    mode: CompanionMode,
    event: CompanionEvent,
    variant: u8,
    event_pending: bool,
    generation: u64,
}

impl ShaulaCompanion {
    pub(crate) const fn new(mode: CompanionMode) -> Self {
        Self {
            mode,
            event: CompanionEvent::NoWorkspace,
            variant: 0,
            event_pending: false,
            generation: 0,
        }
    }

    pub(crate) const fn mode(self) -> CompanionMode {
        self.mode
    }
    pub(crate) const fn event(self) -> CompanionEvent {
        self.event
    }
    pub(crate) const fn event_pending(self) -> bool {
        self.event_pending
    }
    pub(crate) const fn generation(self) -> u64 {
        self.generation
    }
    pub(crate) const fn status(self) -> &'static str {
        self.event.status()
    }
    pub(crate) const fn dialogue(self) -> &'static str {
        self.event.dialogue(self.variant)
    }

    pub(crate) fn set_mode(&mut self, mode: CompanionMode) {
        self.mode = mode;
    }

    pub(crate) fn cycle_mode(&mut self) {
        self.mode = self.mode.next();
    }

    pub(crate) fn trigger(&mut self, event: CompanionEvent) {
        if self.event == event {
            self.variant = self.variant.wrapping_add(1) % 2;
        } else {
            self.event = event;
            self.variant = 0;
        }
        self.event_pending = !matches!(event, CompanionEvent::Idle | CompanionEvent::NoWorkspace);
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn clear_event(&mut self) {
        self.event_pending = false;
    }
}

impl Default for ShaulaCompanion {
    fn default() -> Self {
        Self::new(CompanionMode::Compact)
    }
}

#[cfg(test)]
mod tests {
    use super::{CompanionEvent, CompanionMode, ShaulaCompanion};

    #[test]
    fn tc23_companion_has_four_modes_and_cycles_from_compact() {
        assert_eq!(CompanionMode::ALL.len(), 4);
        assert_eq!(CompanionMode::default(), CompanionMode::Compact);
        let mut companion = ShaulaCompanion::default();
        let observed = (0..4)
            .map(|_| {
                let mode = companion.mode();
                companion.cycle_mode();
                mode
            })
            .collect::<Vec<_>>();
        assert_eq!(observed, CompanionMode::ALL);
    }

    #[test]
    fn tc23_companion_has_fourteen_events_and_keeps_technical_errors_visible() {
        assert_eq!(CompanionEvent::ALL.len(), 14);
        let mut companion = ShaulaCompanion::default();
        companion.trigger(CompanionEvent::Error);
        assert!(companion.dialogue().contains("lỗi kỹ thuật"));
        assert!(companion.dialogue().contains("chẩn đoán"));
        assert!(companion.event_pending());
        companion.clear_event();
        assert!(!companion.event_pending());
    }
}
