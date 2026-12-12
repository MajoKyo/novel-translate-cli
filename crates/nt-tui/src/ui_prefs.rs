use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicU64;

use serde::{Deserialize, Serialize};

use crate::companion::CompanionMode;
use crate::theme::{ImageSizePreset, ThemeId};

const MAX_RECENT_WORKSPACES: usize = 8;
#[cfg(test)]
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UiPreferences {
    pub(crate) theme: ThemeId,
    pub(crate) companion_mode: CompanionMode,
    pub(crate) ascii_mode: bool,
    pub(crate) image_size: ImageSizePreset,
    pub(crate) display_names: std::collections::BTreeMap<PathBuf, String>,
    pub(crate) recent_workspaces: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrefsError {
    NoConfigDirectory,
    Read,
    InvalidFormat,
    CreateDirectory,
    Serialize,
    Write,
}

impl UiPreferences {
    #[cfg(test)]
    pub(crate) fn load_default() -> (Self, Option<PrefsError>) {
        (Self::default(), None)
    }

    #[cfg(not(test))]
    pub(crate) fn load_default() -> (Self, Option<PrefsError>) {
        let path = user_config_path();
        Self::load_or_default(path.as_deref())
    }

    pub(crate) fn load_or_default(path: Option<&Path>) -> (Self, Option<PrefsError>) {
        let Some(path) = path else {
            return (Self::default(), Some(PrefsError::NoConfigDirectory));
        };
        match Self::load_from(path) {
            Ok(prefs) => (prefs, None),
            Err(PrefsError::Read) if !path.exists() => (Self::default(), None),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    pub(crate) fn load_from(path: &Path) -> Result<Self, PrefsError> {
        let bytes = std::fs::read(path).map_err(|_| PrefsError::Read)?;
        let mut prefs: Self =
            serde_json::from_slice(&bytes).map_err(|_| PrefsError::InvalidFormat)?;
        prefs.normalize();
        Ok(prefs)
    }

    #[cfg(test)]
    pub(crate) fn save_default(&self) -> Result<(), PrefsError> {
        // Unit-test terminal tours must never read or write the user's profile.
        Ok(())
    }

    #[cfg(not(test))]
    pub(crate) fn save_default(&self) -> Result<(), PrefsError> {
        let path = user_config_path().ok_or(PrefsError::NoConfigDirectory)?;
        self.save_to(&path)
    }

    pub(crate) fn save_to(&self, path: &Path) -> Result<(), PrefsError> {
        let parent = path.parent().ok_or(PrefsError::CreateDirectory)?;
        std::fs::create_dir_all(parent).map_err(|_| PrefsError::CreateDirectory)?;
        let mut normalized = self.clone();
        normalized.normalize();
        let bytes = serde_json::to_vec_pretty(&normalized).map_err(|_| PrefsError::Serialize)?;
        std::fs::write(path, bytes).map_err(|_| PrefsError::Write)
    }

    pub(crate) fn remember_workspace(&mut self, path: &Path) {
        let cleaned = clean_workspace_path(path);
        if cleaned.as_os_str().is_empty() {
            return;
        }
        self.recent_workspaces.retain(|entry| entry != &cleaned);
        self.recent_workspaces.insert(0, cleaned);
        self.recent_workspaces.truncate(MAX_RECENT_WORKSPACES);
        self.display_names
            .retain(|path, _| self.recent_workspaces.contains(path));
    }

    pub(crate) fn recent_workspaces(&self) -> &[PathBuf] {
        &self.recent_workspaces
    }

    fn normalize(&mut self) {
        let mut recent = Vec::with_capacity(MAX_RECENT_WORKSPACES);
        for path in self.recent_workspaces.drain(..) {
            let path = clean_workspace_path(&path);
            if path.as_os_str().is_empty() || recent.contains(&path) {
                continue;
            }
            recent.push(path);
            if recent.len() == MAX_RECENT_WORKSPACES {
                break;
            }
        }
        self.display_names
            .retain(|p, n| recent.contains(p) && !n.chars().any(char::is_control));
        self.recent_workspaces = recent;
    }
}

fn clean_workspace_path(path: &Path) -> PathBuf {
    let value: String = path
        .to_string_lossy()
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    PathBuf::from(value)
}

#[cfg(not(test))]
fn absolute_non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(not(test))]
pub(crate) fn user_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = absolute_non_empty_env("LOCALAPPDATA");
    #[cfg(not(windows))]
    let base = absolute_non_empty_env("XDG_CONFIG_HOME")
        .or_else(|| absolute_non_empty_env("HOME").map(|home| home.join(".config")));
    base.map(|path| path.join("novel-translate-cli").join("ui-prefs.json"))
}

#[cfg(test)]
mod tests {
    use super::{PrefsError, UiPreferences};
    use crate::companion::CompanionMode;
    use crate::theme::{ImageSizePreset, ThemeId};
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    fn test_path(name: &str) -> PathBuf {
        let sequence = super::TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("nt-ui-prefs-{}-{sequence}", std::process::id()))
            .join(name)
    }

    #[test]
    fn tc23_preferences_round_trip_outside_a_workspace() {
        let path = test_path("prefs.json");
        let mut prefs = UiPreferences {
            theme: ThemeId::SakuraDream,
            companion_mode: CompanionMode::Expanded,
            ascii_mode: true,
            image_size: ImageSizePreset::Large,
            ..UiPreferences::default()
        };
        prefs.remember_workspace(PathBuf::from("C:\\fictional\\series").as_path());
        prefs
            .display_names
            .insert(prefs.recent_workspaces[0].clone(), "Tên bộ truyện".into());
        prefs.save_to(&path).expect("write preferences");
        let serialized = std::fs::read_to_string(&path).expect("read serialized preferences");
        assert!(serialized.contains("\"ascii_mode\": true"));
        assert!(serialized.contains("\"image_size\": \"large\""));
        assert!(!serialized.contains("symbol_mode"));
        let loaded = UiPreferences::load_from(&path).expect("read preferences");
        assert_eq!(loaded, prefs);
        assert!(!path.to_string_lossy().contains("workspace\\"));
        std::fs::remove_file(&path).expect("remove preference file");
        std::fs::remove_dir(path.parent().expect("parent")).expect("remove temporary directory");
    }

    #[test]
    fn tc23_legacy_preferences_without_image_size_default_to_medium() {
        let path = test_path("legacy.json");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("make temp dir");
        std::fs::write(
            &path,
            br#"{"theme":"moonlight_archive","companion_mode":"compact","ascii_mode":false,"recent_workspaces":[]}"#,
        )
        .expect("write legacy json");
        let (loaded, error) = UiPreferences::load_or_default(Some(&path));
        assert_eq!(error, None);
        assert_eq!(loaded.theme, ThemeId::MoonlightArchive);
        assert_eq!(loaded.image_size, ImageSizePreset::Medium);
        std::fs::remove_file(&path).expect("remove legacy preference file");
        std::fs::remove_dir(path.parent().expect("parent")).expect("remove temporary directory");
    }

    #[test]
    fn tc23_invalid_preferences_fall_back_to_defaults_and_report_a_safe_error() {
        let path = test_path("broken.json");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("make temp dir");
        std::fs::write(&path, b"{not-json").expect("write invalid JSON");
        let (loaded, error) = UiPreferences::load_or_default(Some(&path));
        assert_eq!(
            loaded,
            UiPreferences::default(),
            "invalid config uses safe defaults"
        );
        assert_eq!(error, Some(PrefsError::InvalidFormat));
        std::fs::remove_file(&path).expect("remove invalid preference file");
        std::fs::remove_dir(path.parent().expect("parent")).expect("remove temporary directory");
    }

    #[test]
    fn tc23_missing_preferences_use_defaults_without_reporting_a_failure() {
        let path = test_path("missing.json");
        let (loaded, error) = UiPreferences::load_or_default(Some(&path));
        assert_eq!(loaded, UiPreferences::default());
        assert_eq!(error, None);
        assert!(!path.exists());
    }

    #[test]
    fn tc23_recent_workspace_list_is_deduplicated_and_bounded() {
        let mut prefs = UiPreferences::default();
        for index in 0..12 {
            prefs.remember_workspace(PathBuf::from(format!("C:\\fictional\\{index}")).as_path());
        }
        prefs.remember_workspace(PathBuf::from("C:\\fictional\\11").as_path());
        assert_eq!(prefs.recent_workspaces().len(), 8);
        assert_eq!(
            prefs.recent_workspaces()[0],
            PathBuf::from("C:\\fictional\\11")
        );
    }

    #[test]
    fn unit_test_save_default_does_not_write_to_the_user_profile() {
        UiPreferences::default()
            .save_default()
            .expect("unit tests must not write profile preferences");
    }
}
