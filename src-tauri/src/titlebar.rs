//! Window buttons inside Discord's top bar (see `shim/titlebar.js`).
//!
//! The main window has no native frame; the script draws the buttons and asks
//! for window actions through one IPC command, `titlebar`, granted to
//! `https://discord.com` and `https://*.discord.com` in the main window. It
//! can only minimize, maximize, close, drag, and switch the native frame.
//!
//! A window without a frame can't be moved or closed if the script doesn't
//! run (offline error page, a captcha page), so the native frame comes back
//! when a page hasn't reported in shortly after it started loading.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Deserialize;
use tauri::ipc::CapabilityBuilder;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::{applog, MAIN_LABEL};

const SCRIPT: &str = include_str!("../../shim/titlebar.js");
const CONFIG_SLOT: &str = "/*LITECORD_CONFIG*/ null";
const REPORT_TIMEOUT: Duration = Duration::from_secs(8);

/// Page loads so far, and the latest one whose script reported in.
static PAGE: AtomicU64 = AtomicU64::new(0);
static REPORTED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// The buttons are in Discord's top bar.
    Bar,
    /// The buttons float in the corner (no top bar on this page).
    Strip,
    /// Discord's top bar wasn't found: use the native frame.
    Native,
    Minimize,
    /// Toggle between maximized and normal.
    Maximize,
    /// Same as the native close button, so it can hide to the tray.
    Close,
    Drag,
    /// Only report whether the window is maximized.
    State,
}

pub fn script() -> String {
    // WebView2 drags the window through CSS `app-region`, which wry enables.
    let config = serde_json::json!({ "nativeDrag": cfg!(windows) });
    SCRIPT.replacen(CONFIG_SLOT, &config.to_string(), 1)
}

pub fn enable<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    app.add_capability(
        CapabilityBuilder::new("litecord-titlebar")
            .remote("https://discord.com".into())
            .remote("https://*.discord.com".into())
            .local(false)
            .window(MAIN_LABEL)
            .permission("allow-titlebar"),
    )
}

/// Bring the native frame back unless the page that just started loading
/// reports in.
pub fn watch_page<R: Runtime>(app: &AppHandle<R>) {
    let page = PAGE.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(REPORT_TIMEOUT);
        let superseded = PAGE.load(Ordering::SeqCst) != page;
        if superseded || REPORTED.load(Ordering::SeqCst) == page {
            return;
        }
        applog!("title bar: no report from the page, using the native frame");
        if let Some(w) = app.get_webview_window(MAIN_LABEL) {
            let _ = w.set_decorations(true);
        }
    });
}

fn set_frame<R: Runtime>(window: &WebviewWindow<R>, native: bool) -> tauri::Result<()> {
    REPORTED.store(PAGE.load(Ordering::SeqCst), Ordering::SeqCst);
    if window.is_decorated()? != native {
        window.set_decorations(native)?;
    }
    Ok(())
}

/// Run a title bar action. Returns whether the window is maximized.
#[tauri::command]
pub fn titlebar<R: Runtime>(window: WebviewWindow<R>, action: Action) -> Result<bool, String> {
    let result = match action {
        Action::Bar | Action::Strip | Action::Native => {
            applog!("title bar: {action:?}");
            set_frame(&window, action == Action::Native)
        }
        Action::Minimize => window.minimize(),
        Action::Maximize => window.is_maximized().and_then(|maximized| {
            if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }),
        Action::Close => window.close(),
        Action::Drag => window.start_dragging(),
        Action::State => Ok(()),
    };
    result
        .and_then(|()| window.is_maximized())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_slot_is_filled() {
        assert!(SCRIPT.contains(CONFIG_SLOT), "placeholder missing from JS");
        let s = script();
        assert!(!s.contains(CONFIG_SLOT));
        assert!(s.contains(r#"{"nativeDrag":"#));
    }

    #[test]
    fn only_known_actions_parse() {
        let parse = |s: &str| serde_json::from_value::<Action>(s.into());
        assert_eq!(parse("maximize").unwrap(), Action::Maximize);
        assert!(parse("destroy").is_err());
    }
}
