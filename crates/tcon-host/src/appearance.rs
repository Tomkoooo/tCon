//! `GET /api/appearance`: the host's color-theme settings from `~/.tcon/settings.json`, read-only.
//! The phone web app uses them as its default theme until the device picks its own.
use std::path::Path;

use serde::Serialize;

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    /// `workbench.colorTheme`
    pub color_theme: Option<String>,
    /// `workbench.preferredDarkColorTheme`
    pub preferred_dark_color_theme: Option<String>,
    /// `workbench.preferredLightColorTheme`
    pub preferred_light_color_theme: Option<String>,
    /// `window.autoDetectColorScheme` (the desktop treats a missing value as `true`)
    pub auto_detect_color_scheme: bool,
}

/// Read the theme keys; a missing or unreadable settings file gives the desktop defaults.
pub fn read(home: &Path) -> Appearance {
    let v: serde_json::Value = std::fs::read_to_string(home.join(".tcon").join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let s = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
    };
    Appearance {
        color_theme: s("workbench.colorTheme"),
        preferred_dark_color_theme: s("workbench.preferredDarkColorTheme"),
        preferred_light_color_theme: s("workbench.preferredLightColorTheme"),
        auto_detect_color_scheme: v
            .get("window.autoDetectColorScheme")
            .and_then(|x| x.as_bool())
            != Some(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_without_settings_and_reads_keys() {
        let dir = std::env::temp_dir().join(format!("tcon-appearance-{}", uuid::Uuid::new_v4()));
        assert_eq!(
            read(&dir),
            Appearance {
                auto_detect_color_scheme: true,
                ..Default::default()
            }
        );
        std::fs::create_dir_all(dir.join(".tcon")).unwrap();
        std::fs::write(
            dir.join(".tcon/settings.json"),
            r#"{ "workbench.colorTheme": "tCon Brand", "window.autoDetectColorScheme": false, "workbench.preferredLightColorTheme": " " }"#,
        )
        .unwrap();
        let a = read(&dir);
        assert_eq!(a.color_theme.as_deref(), Some("tCon Brand"));
        assert_eq!(a.preferred_light_color_theme, None);
        assert!(!a.auto_detect_color_scheme);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
