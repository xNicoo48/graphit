//! App settings (`settings.toml`).
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Window layout and preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub window_size: [f32; 2],
    pub sidebar_width: f32,
    pub files_width: f32,
    pub files_visible: bool,
    pub show_hidden: bool,
    pub scrollback: usize,
    pub collapsed_groups: Vec<String>,
    /// Ask GitHub once a day whether a newer release exists.
    pub check_updates: bool,
    /// Last successful update check (Unix seconds, 0 = never).
    pub last_update_check: u64,
    /// UI language: `auto` (system), `en` or `de`.
    pub language: crate::i18n::Language,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window_size: [1200.0, 760.0],
            sidebar_width: 220.0,
            files_width: 250.0,
            files_visible: true,
            show_hidden: false,
            scrollback: 10_000,
            collapsed_groups: Vec::new(),
            check_updates: true,
            last_update_check: 0,
            language: crate::i18n::Language::Auto,
        }
    }
}

impl Settings {
    /// Load, falling back to defaults on any error.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_without_language_load_as_auto() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, "sidebar_width = 300.0\n").unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.sidebar_width, 300.0);
        assert_eq!(s.language, crate::i18n::Language::Auto);
        std::fs::write(&p, "language = \"de\"\n").unwrap();
        assert_eq!(Settings::load(&p).language, crate::i18n::Language::De);
    }

    #[test]
    fn settings_defaults_on_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, "this is = = not toml").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        let d = Settings::default();
        assert_eq!(d.window_size, [1200.0, 760.0]);
        assert_eq!(d.sidebar_width, 220.0);
        assert_eq!(d.files_width, 250.0);
        assert!(d.files_visible);
        assert!(!d.show_hidden);
        assert_eq!(d.scrollback, 10_000);
        let s = Settings {
            sidebar_width: 260.0,
            files_visible: false,
            ..d
        };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
    }
}
