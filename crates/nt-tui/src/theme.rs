use ratatui::style::Color;
use ratatui::symbols::border;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemeId {
    #[default]
    StarlightLibrary,
    SakuraDream,
    MoonlightArchive,
}

impl ThemeId {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [
        Self::StarlightLibrary,
        Self::SakuraDream,
        Self::MoonlightArchive,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::StarlightLibrary => "Starlight Library",
            Self::SakuraDream => "Sakura Dream",
            Self::MoonlightArchive => "Moonlight Archive",
        }
    }

    pub(crate) const fn next(self) -> Self {
        match self {
            Self::StarlightLibrary => Self::SakuraDream,
            Self::SakuraDream => Self::MoonlightArchive,
            Self::MoonlightArchive => Self::StarlightLibrary,
        }
    }

    pub(crate) const fn previous(self) -> Self {
        match self {
            Self::StarlightLibrary => Self::MoonlightArchive,
            Self::SakuraDream => Self::StarlightLibrary,
            Self::MoonlightArchive => Self::SakuraDream,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ThemeTokens {
    pub(crate) bg: Color,
    pub(crate) surface: Color,
    pub(crate) surface_elevated: Color,
    pub(crate) surface_selected: Color,
    pub(crate) text_primary: Color,
    pub(crate) text_secondary: Color,
    pub(crate) text_muted: Color,
    pub(crate) accent_primary: Color,
    pub(crate) accent_secondary: Color,
    pub(crate) border: Color,
    pub(crate) border_focused: Color,
    pub(crate) divider: Color,
    pub(crate) success: Color,
    pub(crate) warning: Color,
    pub(crate) error: Color,
    pub(crate) info: Color,
    pub(crate) disabled: Color,
    pub(crate) progress_track: Color,
    pub(crate) progress_fill: Color,
    pub(crate) selection_bg: Color,
    pub(crate) selection_fg: Color,
    pub(crate) overlay_backdrop: Color,
}

impl ThemeTokens {
    pub(crate) const fn for_theme(theme: ThemeId) -> Self {
        match theme {
            ThemeId::StarlightLibrary => Self {
                bg: rgb(20, 19, 33),
                surface: rgb(41, 37, 60),
                surface_elevated: rgb(51, 46, 74),
                surface_selected: rgb(61, 53, 90),
                text_primary: rgb(238, 231, 250),
                text_secondary: rgb(197, 184, 220),
                text_muted: rgb(143, 130, 168),
                accent_primary: rgb(201, 166, 255),
                accent_secondary: rgb(240, 211, 151),
                border: rgb(71, 64, 99),
                border_focused: rgb(201, 166, 255),
                divider: rgb(56, 50, 80),
                success: rgb(126, 224, 168),
                warning: rgb(245, 201, 122),
                error: rgb(255, 125, 151),
                info: rgb(143, 199, 255),
                disabled: rgb(102, 92, 125),
                progress_track: rgb(55, 49, 79),
                progress_fill: rgb(201, 166, 255),
                selection_bg: rgb(201, 166, 255),
                selection_fg: rgb(20, 19, 33),
                overlay_backdrop: rgb(12, 11, 20),
            },
            ThemeId::SakuraDream => Self {
                bg: rgb(36, 25, 36),
                surface: rgb(65, 44, 64),
                surface_elevated: rgb(78, 54, 77),
                surface_selected: rgb(91, 62, 89),
                text_primary: rgb(255, 237, 245),
                text_secondary: rgb(229, 200, 217),
                text_muted: rgb(178, 147, 166),
                accent_primary: rgb(255, 185, 211),
                accent_secondary: rgb(227, 198, 255),
                border: rgb(102, 72, 100),
                border_focused: rgb(255, 185, 211),
                divider: rgb(84, 58, 83),
                success: rgb(139, 227, 178),
                warning: rgb(247, 206, 134),
                error: rgb(255, 131, 155),
                info: rgb(184, 212, 255),
                disabled: rgb(133, 105, 124),
                progress_track: rgb(83, 58, 82),
                progress_fill: rgb(255, 185, 211),
                selection_bg: rgb(255, 185, 211),
                selection_fg: rgb(36, 25, 36),
                overlay_backdrop: rgb(22, 14, 22),
            },
            ThemeId::MoonlightArchive => Self {
                bg: rgb(17, 28, 45),
                surface: rgb(34, 52, 75),
                surface_elevated: rgb(43, 65, 93),
                surface_selected: rgb(49, 77, 110),
                text_primary: rgb(228, 238, 251),
                text_secondary: rgb(184, 205, 228),
                text_muted: rgb(125, 150, 179),
                accent_primary: rgb(137, 201, 244),
                accent_secondary: rgb(231, 212, 157),
                border: rgb(57, 84, 115),
                border_focused: rgb(137, 201, 244),
                divider: rgb(44, 66, 94),
                success: rgb(115, 223, 174),
                warning: rgb(240, 201, 125),
                error: rgb(255, 128, 147),
                info: rgb(154, 214, 255),
                disabled: rgb(88, 111, 138),
                progress_track: rgb(44, 66, 93),
                progress_fill: rgb(137, 201, 244),
                selection_bg: rgb(137, 201, 244),
                selection_fg: rgb(17, 28, 45),
                overlay_backdrop: rgb(10, 17, 29),
            },
        }
    }

    pub(crate) const fn color(self, color: Color, no_color: bool) -> Color {
        if no_color { Color::Reset } else { color }
    }

    pub(crate) const fn color_rgb(color: Color) -> (u8, u8, u8) {
        match color {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => (0, 0, 0),
        }
    }

    #[cfg(test)]
    pub(crate) const fn rgb_tokens(self) -> [Color; 22] {
        [
            self.bg,
            self.surface,
            self.surface_elevated,
            self.surface_selected,
            self.text_primary,
            self.text_secondary,
            self.text_muted,
            self.accent_primary,
            self.accent_secondary,
            self.border,
            self.border_focused,
            self.divider,
            self.success,
            self.warning,
            self.error,
            self.info,
            self.disabled,
            self.progress_track,
            self.progress_fill,
            self.selection_bg,
            self.selection_fg,
            self.overlay_backdrop,
        ]
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SymbolMode {
    #[default]
    Unicode,
    Ascii,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImageSizePreset {
    Small,
    #[default]
    Medium,
    Large,
}

impl ImageSizePreset {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Small => "Nhỏ",
            Self::Medium => "Vừa",
            Self::Large => "Lớn",
        }
    }

    pub(crate) const fn ascii_label(self) -> &'static str {
        match self {
            Self::Small => "Nho",
            Self::Medium => "Vua",
            Self::Large => "Lon",
        }
    }

    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Small => Self::Medium,
            Self::Medium => Self::Large,
            Self::Large => Self::Small,
        }
    }

    pub(crate) const fn previous(self) -> Self {
        match self {
            Self::Small => Self::Large,
            Self::Medium => Self::Small,
            Self::Large => Self::Medium,
        }
    }

    pub(crate) const fn shrink(self) -> Self {
        match self {
            Self::Small | Self::Medium => Self::Small,
            Self::Large => Self::Medium,
        }
    }

    pub(crate) const fn grow(self) -> Self {
        match self {
            Self::Small => Self::Medium,
            Self::Medium | Self::Large => Self::Large,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SymbolSet {
    pub(crate) ascii: bool,
    pub(crate) star: &'static str,
    pub(crate) active: &'static str,
    pub(crate) inactive: &'static str,
    pub(crate) check: &'static str,
    pub(crate) plus: &'static str,
    pub(crate) circle: &'static str,
    pub(crate) open_circle: &'static str,
    pub(crate) warning: &'static str,
    pub(crate) error: &'static str,
    pub(crate) info: &'static str,
    pub(crate) down: &'static str,
    pub(crate) right: &'static str,
    pub(crate) branch: &'static str,
    pub(crate) last_branch: &'static str,
    pub(crate) breadcrumb: &'static str,
    pub(crate) progress_fill: &'static str,
    pub(crate) progress_track: &'static str,
}

impl SymbolSet {
    pub(crate) const fn for_mode(mode: SymbolMode) -> Self {
        match mode {
            SymbolMode::Unicode => Self {
                ascii: false,
                star: "✦",
                active: "◆",
                inactive: "◇",
                check: "✓",
                plus: "+",
                circle: "●",
                open_circle: "○",
                warning: "▲",
                error: "✖",
                info: "ℹ",
                down: "▾",
                right: "▸",
                branch: "├",
                last_branch: "└",
                breadcrumb: "›",
                progress_fill: "█",
                progress_track: "░",
            },
            SymbolMode::Ascii => Self {
                ascii: true,
                star: "*",
                active: "*",
                inactive: "-",
                check: "+",
                plus: "+",
                circle: "o",
                open_circle: ".",
                warning: "!",
                error: "x",
                info: "i",
                down: "v",
                right: ">",
                branch: "|-",
                last_branch: "\\-",
                breadcrumb: ">",
                progress_fill: "#",
                progress_track: "-",
            },
        }
    }

    pub(crate) const fn border_set(self) -> border::Set<'static> {
        if self.ascii {
            border::Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            }
        } else {
            border::PLAIN
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SymbolMode, SymbolSet, ThemeId, ThemeTokens};
    use ratatui::style::Color;

    #[test]
    fn tc23_has_all_three_themes_with_twenty_two_rgb_tokens() {
        let expected = [
            (
                ThemeId::StarlightLibrary,
                Color::Rgb(20, 19, 33),
                Color::Rgb(201, 166, 255),
            ),
            (
                ThemeId::SakuraDream,
                Color::Rgb(36, 25, 36),
                Color::Rgb(255, 185, 211),
            ),
            (
                ThemeId::MoonlightArchive,
                Color::Rgb(17, 28, 45),
                Color::Rgb(137, 201, 244),
            ),
        ];
        assert_eq!(ThemeId::ALL, expected.map(|(theme, _, _)| theme));
        for (theme, bg, accent) in expected {
            let tokens = ThemeTokens::for_theme(theme);
            assert_eq!(tokens.rgb_tokens().len(), 22);
            assert!(
                tokens
                    .rgb_tokens()
                    .iter()
                    .all(|token| matches!(token, Color::Rgb(_, _, _)))
            );
            assert_eq!(tokens.bg, bg);
            assert_eq!(tokens.accent_primary, accent);
            assert_eq!(tokens.border_focused, accent);
        }
    }

    #[test]
    fn tc23_no_color_resolves_every_semantic_token_without_rgb() {
        let tokens = ThemeTokens::for_theme(ThemeId::StarlightLibrary);
        assert!(
            tokens
                .rgb_tokens()
                .iter()
                .all(|token| tokens.color(*token, true) == Color::Reset)
        );
    }

    #[test]
    fn tc23_ascii_symbol_set_has_a_fallback_for_every_visual_marker() {
        let symbols = SymbolSet::for_mode(SymbolMode::Ascii);
        assert_eq!(symbols.star, "*");
        assert_eq!(symbols.active, "*");
        assert_eq!(symbols.breadcrumb, ">");
        assert_eq!(symbols.progress_track, "-");
    }
}
