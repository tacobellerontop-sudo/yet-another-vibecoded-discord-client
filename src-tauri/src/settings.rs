//! User settings, stored as JSON in the app's config folder:
//! - Windows: `%APPDATA%\io.github.litecord.desktop\settings.json`
//! - Linux:   `~/.config/io.github.litecord.desktop/settings.json`
//!
//! The file is created with defaults on first start. Edit it from the tray
//! menu ("Edit settings…") and restart Litecord to apply changes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

use crate::applog;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Inject `shim/hide-download-prompts.css`.
    pub hide_download_prompts: bool,
    /// Show the page's web notifications as native OS notifications.
    pub native_notifications: bool,
    /// Show the mention count on the taskbar / launcher and tray icon.
    pub unread_badge: bool,
    /// Make Litecord the handler for `discord://` links (browser "Open in
    /// app"). Off by default because the official client uses it too.
    pub open_discord_links: bool,
    pub push_to_talk: PushToTalk,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PushToTalk {
    pub enabled: bool,
    /// Global shortcut, e.g. "F13", "Pause", "Ctrl+Shift+KeyM".
    /// Set the same key as your push-to-talk keybind in Discord.
    pub shortcut: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            hide_download_prompts: true,
            native_notifications: true,
            unread_badge: true,
            open_discord_links: false,
            push_to_talk: PushToTalk::default(),
        }
    }
}

impl Default for PushToTalk {
    fn default() -> Self {
        Self {
            enabled: false,
            shortcut: "F13".into(),
        }
    }
}

pub fn path<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("settings.json"))
}

/// Load settings, writing a default file if there is none.
/// `LITECORD_PTT=<shortcut>` enables push-to-talk with that shortcut for this
/// run without touching the file.
pub fn load<R: Runtime>(app: &AppHandle<R>) -> Settings {
    let mut settings = match path(app) {
        Some(p) if p.exists() => match std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<Settings>(&s).map_err(|e| e.to_string()))
        {
            Ok(s) => s,
            Err(e) => {
                applog!(
                    "settings: could not read {}: {e}; using defaults",
                    p.display()
                );
                Settings::default()
            }
        },
        Some(p) => {
            let s = Settings::default();
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_string_pretty(&s) {
                let _ = std::fs::write(&p, json + "\n");
            }
            s
        }
        None => Settings::default(),
    };

    if let Ok(sc) = std::env::var("LITECORD_PTT") {
        if !sc.trim().is_empty() {
            settings.push_to_talk.enabled = true;
            settings.push_to_talk.shortcut = sc.trim().to_string();
        }
    }
    settings
}

/// Change one top-level key in settings.json, keeping everything else in the
/// file (including keys this version doesn't know) as it is.
pub fn set_value<R: Runtime>(
    app: &AppHandle<R>,
    key: &str,
    value: serde_json::Value,
) -> Result<(), String> {
    let p = path(app).ok_or("no config folder")?;
    let mut doc = match std::fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str::<serde_json::Value>(&s)
            .map_err(|e| format!("{} is not valid JSON: {e}", p.display()))?,
        Err(_) => serde_json::to_value(Settings::default()).map_err(|e| e.to_string())?,
    };
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object", p.display()))?;
    obj.insert(key.to_string(), value);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&p, json + "\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"pushToTalk":{"enabled":true}}"#).unwrap();
        assert!(s.push_to_talk.enabled);
        assert_eq!(s.push_to_talk.shortcut, "F13");
        assert!(s.close_to_tray);
        assert!(s.hide_download_prompts);
        assert!(!s.open_discord_links);
    }
}
