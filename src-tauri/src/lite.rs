//! Settings that make the webview lighter on memory and CPU.
//!
//! Only documented, engine-supported knobs are used here; nothing changes how
//! discord.com itself behaves. Camera, microphone, screen share and the login
//! flow are unaffected.
//!
//! - WebKitGTK (Linux): "document browser" cache model and no back/forward
//!   page cache.
//! - WebView2 (Windows): memory usage target set to "low" while the window is
//!   minimized, back to "normal" when it's restored.

use tauri::{Runtime, WebviewWindow};

/// Apply one-off settings right after the main window is built.
pub fn apply<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    window.with_webview(|webview| {
        use webkit2gtk::{CacheModel, SettingsExt, WebContextExt, WebViewExt};
        let view = webview.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            // Discord is a single-page app, so keeping whole previous pages
            // alive for back/forward navigation only costs memory.
            settings.set_enable_page_cache(false);
        }
        if let Some(context) = view.context() {
            // WebKit's default "web browser" model caches the most resources
            // and previously viewed pages. "Document browser" keeps a
            // moderate cache, which is enough for one app on one origin.
            context.set_cache_model(CacheModel::DocumentBrowser);
        }
    })?;

    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        let w = window.clone();
        let low = AtomicBool::new(false);
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::Resized(_) = event {
                let minimized = w.is_minimized().unwrap_or(false);
                // Only call into WebView2 when the state actually changes.
                if low.swap(minimized, Ordering::Relaxed) != minimized {
                    set_webview2_memory_target(&w, !minimized);
                }
            }
        });
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = window;

    Ok(())
}

/// Ask WebView2 to trim memory (`low`) or go back to `normal`.
///
/// `ICoreWebView2_19::MemoryUsageTargetLevel` (WebView2 runtime 114+). On
/// older runtimes the interface is missing and this does nothing. Scripts keep
/// running at "low", so voice and notifications keep working while minimized.
#[cfg(windows)]
pub fn set_webview2_memory_target<R: Runtime>(window: &WebviewWindow<R>, normal: bool) {
    let _ = window.with_webview(move |webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let level = if normal {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        };
        // SAFETY: called on the UI thread by `with_webview`; the controller
        // and core webview are live COM objects owned by wry.
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
            }
        }
    });
}
