//! Handles `window.open()` calls that start on `about:blank` and only set the
//! real address afterwards, e.g.
//!
//! ```js
//! const w = window.open();   // or window.open("", "_blank")
//! w.opener = null;
//! w.location = "https://example.com/";
//! ```
//!
//! At `window.open()` time the URL is still `about:blank`, so there is
//! nothing to send to the browser yet. We let the webview create a **hidden**
//! window and watch its first real navigation:
//!
//! - a non-Discord link: open it in the system browser, close the window;
//! - a Discord / captcha page: show the window (e.g. an auth popup);
//! - anything else: close it.
//!
//! A popup that never navigates is closed after a short timeout.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, Wry};

use crate::{applog, nav, open_external};

static COUNTER: AtomicUsize = AtomicUsize::new(0);
const BLANK_TIMEOUT: Duration = Duration::from_secs(20);

fn destroy_later(app: &AppHandle, label: String) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = app2.get_webview_window(&label) {
            let _ = w.destroy();
        }
    });
}

fn show_later(app: &AppHandle, label: String) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = app2.get_webview_window(&label) {
            let _ = w.show();
            let _ = w.set_focus();
        }
    });
}

/// Create the hidden catcher window for an `about:blank` popup.
pub fn catch_blank(app: &AppHandle, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
    let label = format!("popup-{}", COUNTER.fetch_add(1, Ordering::Relaxed));
    let nav_app = app.clone();
    let nav_label = label.clone();

    let built = WebviewWindowBuilder::new(
        app,
        &label,
        WebviewUrl::External("about:blank".parse().expect("valid URL")),
    )
    // Required so the popup shares the opener's webview environment.
    .window_features(features)
    .title("Discord (Lite)")
    .visible(false)
    .on_navigation(move |url| {
        if matches!(url.scheme(), "about" | "blob" | "data") {
            return true;
        }
        let decision = nav::decide_top_level(url);
        applog!("popup {nav_label}: {url} -> {decision:?}");
        match decision {
            nav::Decision::InApp => {
                show_later(&nav_app, nav_label.clone());
                true
            }
            nav::Decision::External => {
                open_external(&nav_app, url);
                destroy_later(&nav_app, nav_label.clone());
                false
            }
            nav::Decision::Block => {
                destroy_later(&nav_app, nav_label.clone());
                false
            }
        }
    })
    .build();

    match built {
        Ok(window) => {
            applog!("popup {label}: created hidden catcher for about:blank");
            // Close it if the page never gives it a real address.
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(BLANK_TIMEOUT);
                if let Some(w) = app.get_webview_window(&label) {
                    if !w.is_visible().unwrap_or(true) {
                        applog!("popup {label}: no navigation, closing");
                        destroy_later(&app, label);
                    }
                }
            });
            NewWindowResponse::Create { window }
        }
        Err(e) => {
            applog!("popup: could not create catcher window: {e}");
            NewWindowResponse::Deny
        }
    }
}
