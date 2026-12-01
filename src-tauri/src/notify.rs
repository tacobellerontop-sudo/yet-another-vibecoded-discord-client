//! Native notifications for the page's web notifications.
//!
//! Discord (in browser mode) uses the standard web `Notification` API. The
//! webview engines let the host intercept those natively, so no JavaScript is
//! injected and no IPC is exposed to the page:
//!
//! - WebKitGTK: the `show-notification` signal.
//! - WebView2: `NotificationReceived` (`ICoreWebView2_24`, runtime 124+).
//!
//! The title and body the page asked to show are passed straight to the OS
//! notification service; nothing is stored or logged. Clicking the
//! notification brings the window back and tells the page it was clicked, so
//! Discord jumps to the conversation.

use tauri::{AppHandle, Runtime, WebviewWindow};

use crate::{applog, tray};

/// What the user did with a native notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Clicked,
    Closed,
}

/// Show a native notification on a background thread and report what the
/// user did with it through `done` (also on that background thread).
pub fn show_native(
    identifier: String,
    title: String,
    body: String,
    done: impl FnOnce(Outcome) + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&title).body(&body).appname("Litecord");

        #[cfg(target_os = "linux")]
        {
            n.action("default", "Open");
            n.icon("litecord");
            n.hint(notify_rust::Hint::DesktopEntry("Litecord".into()));
        }

        #[cfg(not(windows))]
        let _ = &identifier;
        #[cfg(windows)]
        if let Some(id) = windows_app_id(&identifier) {
            n.app_id(&id);
        }

        let handle = match n.show() {
            Ok(h) => h,
            Err(e) => {
                applog!("notification failed: {e}");
                done(Outcome::Closed);
                return;
            }
        };
        let mut done = Some(done);
        let _ = handle.wait_for_response(|r: &notify_rust::NotificationResponse| {
            let outcome = if matches!(r, notify_rust::NotificationResponse::Default) {
                Outcome::Clicked
            } else {
                Outcome::Closed
            };
            if let Some(f) = done.take() {
                f(outcome);
            }
        });
        if let Some(f) = done.take() {
            f(Outcome::Closed);
        }
    });
}

/// Windows only shows toasts for an AppUserModelID that an installed Start
/// menu shortcut registers. Tauri's MSI/NSIS installers register the bundle
/// identifier; a portable exe has none, so fall back to the default
/// (Windows PowerShell) ID there.
#[cfg(windows)]
fn windows_app_id(identifier: &str) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_string_lossy().to_lowercase();
    let installed = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .any(|dir| exe.starts_with(&dir.to_lowercase()));
    installed.then(|| identifier.to_string())
}

/// Hook the main webview's web notifications.
pub fn install<R: Runtime>(window: &WebviewWindow<R>, app: &AppHandle<R>) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    linux::install(window, app)?;
    #[cfg(windows)]
    windows::install(window, app)?;
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (window, app);
    Ok(())
}

/// Called on the main thread when a notification was clicked.
fn on_clicked<R: Runtime>(app: &AppHandle<R>) {
    tray::show_main(app);
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use webkit2gtk::{NotificationExt, WebViewExt};

    thread_local! {
        // Page notifications waiting for a click, keyed by WebKit's id.
        // GObjects aren't Send, so they stay on the GTK main thread.
        static PENDING: RefCell<BTreeMap<u64, webkit2gtk::Notification>> =
            const { RefCell::new(BTreeMap::new()) };
    }

    pub fn install<R: Runtime>(window: &WebviewWindow<R>, app: &AppHandle<R>) -> tauri::Result<()> {
        let app = app.clone();
        window.with_webview(move |webview| {
            webview
                .inner()
                .connect_show_notification(move |_view, notification| {
                    let id = notification.id();
                    let title = notification
                        .title()
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let body = notification
                        .body()
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    PENDING.with(|p| {
                        let mut p = p.borrow_mut();
                        p.insert(id, notification.clone());
                        while p.len() > 50 {
                            p.pop_first();
                        }
                    });
                    let app2 = app.clone();
                    show_native(
                        app.config().identifier.clone(),
                        title,
                        body,
                        move |outcome| {
                            let app3 = app2.clone();
                            let _ = app2.run_on_main_thread(move || {
                                let n = PENDING.with(|p| p.borrow_mut().remove(&id));
                                if outcome == Outcome::Clicked {
                                    on_clicked(&app3);
                                    if let Some(n) = n {
                                        n.clicked();
                                    }
                                }
                            });
                        },
                    );
                    // Handled: don't let WebKit show its own notification.
                    true
                });
        })
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Notification, ICoreWebView2_24,
    };
    use webview2_com::{take_pwstr, NotificationReceivedEventHandler};
    use windows_core::{Interface, PWSTR};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        // COM objects stay on the UI thread that created them.
        static PENDING: RefCell<BTreeMap<u64, ICoreWebView2Notification>> =
            const { RefCell::new(BTreeMap::new()) };
    }

    fn read(f: impl FnOnce(*mut PWSTR) -> windows_core::Result<()>) -> String {
        let mut s = PWSTR::null();
        if f(&mut s).is_ok() {
            take_pwstr(s)
        } else {
            String::new()
        }
    }

    pub fn install<R: Runtime>(window: &WebviewWindow<R>, app: &AppHandle<R>) -> tauri::Result<()> {
        let app = app.clone();
        window.with_webview(move |webview| {
            // SAFETY: runs on the UI thread; the controller is owned by wry.
            unsafe {
                let Ok(core) = webview.controller().CoreWebView2() else {
                    return;
                };
                let Ok(core24) = core.cast::<ICoreWebView2_24>() else {
                    applog!("WebView2 runtime too old for NotificationReceived; using its default notifications");
                    return;
                };
                let handler = NotificationReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let notification = args.Notification()?;
                    let title = read(|p| notification.Title(p));
                    let body = read(|p| notification.Body(p));
                    args.SetHandled(true)?;
                    let _ = notification.ReportShown();

                    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    PENDING.with(|p| {
                        let mut p = p.borrow_mut();
                        p.insert(id, notification);
                        while p.len() > 50 {
                            p.pop_first();
                        }
                    });
                    let app2 = app.clone();
                    show_native(app.config().identifier.clone(), title, body, move |outcome| {
                        let app3 = app2.clone();
                        let _ = app2.run_on_main_thread(move || {
                            let n = PENDING.with(|p| p.borrow_mut().remove(&id));
                            if outcome == Outcome::Clicked {
                                on_clicked(&app3);
                            }
                            if let Some(n) = n {
                                let _ = match outcome {
                                    Outcome::Clicked => n.ReportClicked(),
                                    Outcome::Closed => n.ReportClosed(),
                                };
                            }
                        });
                    });
                    Ok(())
                }));
                let mut token = 0i64;
                if let Err(e) = core24.add_NotificationReceived(&handler, &mut token) {
                    applog!("could not hook WebView2 notifications: {e}");
                }
            }
        })
    }
}
