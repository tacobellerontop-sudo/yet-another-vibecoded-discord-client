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
    /// Client mods from the mods folder (see `mods.rs`). Off by default.
    pub mods: Mods,
    /// Optional plugins (see `plugins/`). All off by default.
    pub plugins: Plugins,
    /// Memory and GPU trade-offs (see `lite.rs`).
    pub performance: Performance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Performance {
    /// Tell the webview the page is hidden while Litecord is minimized or in
    /// the tray, so it can throttle the page and drop caches. On by default.
    pub pause_when_hidden: bool,
    /// Also ask WebView2 to trim memory after the window has been unfocused
    /// (but still visible) for a while. Windows only, off by default.
    pub trim_when_unfocused: bool,
    /// Use the GPU for drawing the page. Turning it off saves some memory in
    /// the GPU process but costs CPU, especially for video and screen share.
    pub hardware_acceleration: bool,
    /// Extra Chromium switches for WebView2, for experiments. Windows only.
    /// `--disable-features=` lists are merged with Litecord's own.
    pub extra_browser_args: String,
}

impl Default for Performance {
    fn default() -> Self {
        Self {
            pause_when_hidden: true,
            trim_when_unfocused: false,
            hardware_acceleration: true,
            extra_browser_args: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plugins {
    /// Answer Discord's local RPC ports so discord.com in the browser can
    /// hand invites to Litecord (`plugins/invite_server.rs`).
    pub invite_server: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mods {
    /// Load the `.js` and `.css` files in the mods folder into Discord.
    pub enabled: bool,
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
            mods: Mods::default(),
            plugins: Plugins::default(),
            performance: Performance::default(),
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

/// The settings file as written, or defaults. `None` when it exists but
/// can't be read or parsed.
fn read_file<R: Runtime>(app: &AppHandle<R>) -> Option<Settings> {
    let Some(p) = path(app) else {
        return Some(Settings::default());
    };
    if !p.exists() {
        return Some(Settings::default());
    }
    match std::fs::read_to_string(&p)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str::<Settings>(&s).map_err(|e| e.to_string()))
    {
        Ok(s) => Some(s),
        Err(e) => {
            applog!("settings: could not read {}: {e}", p.display());
            None
        }
    }
}

fn write_file<R: Runtime>(app: &AppHandle<R>, s: &Settings) -> Result<(), String> {
    let p = path(app).ok_or("no config folder")?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&p, json + "\n").map_err(|e| e.to_string())
}

/// Change the settings file in place (without this run's env overrides).
/// Refuses to touch a file it can't parse, so a typo isn't overwritten.
pub fn update<R: Runtime>(
    app: &AppHandle<R>,
    change: impl FnOnce(&mut Settings),
) -> Result<(), String> {
    let mut s = read_file(app).ok_or("settings.json has an error; fix it first")?;
    change(&mut s);
    write_file(app, &s)
}

/// Load settings, writing a default file if there is none.
/// `LITECORD_PTT=<shortcut>` enables push-to-talk with that shortcut for this
/// run without touching the file.
pub fn load<R: Runtime>(app: &AppHandle<R>) -> Settings {
    let exists = path(app).is_some_and(|p| p.exists());
    let mut settings = match read_file(app) {
        Some(s) => {
            if !exists {
                let _ = write_file(app, &s);
            }
            s
        }
        None => {
            applog!("settings: using defaults");
            Settings::default()
        }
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
        assert!(!s.mods.enabled);
        assert!(!s.plugins.invite_server);
        assert!(s.performance.pause_when_hidden);
        assert!(!s.performance.trim_when_unfocused);
        assert!(s.performance.hardware_acceleration);
        assert!(s.performance.extra_browser_args.is_empty());
    }
}
