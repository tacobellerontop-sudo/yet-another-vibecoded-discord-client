//! Settings that make the webview lighter on memory and CPU.
//!
//! Only documented, engine-supported knobs are used here; nothing changes how
//! discord.com itself behaves. Camera, microphone, screen share and the login
//! flow are unaffected by the defaults.
//!
//! - WebKitGTK (Linux): "document browser" cache model and no back/forward
//!   page cache. Optional: hardware acceleration off.
//! - WebView2 (Windows), while Litecord is minimized or hidden in the tray:
//!   - memory usage target "low" (`ICoreWebView2_19`), and
//!   - the controller's `IsVisible` set to false (`performance.pauseWhenHidden`,
//!     on by default). Microsoft's docs ask apps to do this on minimize: the
//!     page becomes `document.hidden`, Chromium throttles animations and
//!     WebView2 purges some caches. Scripts, sockets and WebRTC keep running,
//!     like a background browser tab, so voice and notifications still work.
//!     Tauri's `hide()`/minimize don't do this on their own.
//! - Optional (Windows): memory target "low" after the window has been
//!   unfocused for a while (`performance.trimWhenUnfocused`), GPU off
//!   (`performance.hardwareAcceleration`) and extra Chromium switches
//!   (`performance.extraBrowserArgs`).

use std::sync::Mutex;

use tauri::{Runtime, WebviewWindow};

use crate::settings::Performance;

/// Features wry turns off by default; passing our own browser arguments
/// replaces wry's, so they're repeated here.
#[cfg_attr(not(windows), allow(dead_code))]
const WRY_DISABLED_FEATURES: [&str; 3] = ["msWebOOUI", "msPdfOOUI", "msSmartScreenProtection"];

/// How long the window must stay unfocused before `trimWhenUnfocused` asks
/// WebView2 to trim memory.
#[cfg(windows)]
const UNFOCUSED_TRIM_DELAY: std::time::Duration = std::time::Duration::from_secs(120);

/// WebView2 browser arguments for these settings.
///
/// `--disable-features=` lists from `extraBrowserArgs` are merged into one
/// switch, because Chromium only reads the last one.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn browser_args(perf: &Performance) -> String {
    let mut disabled: Vec<String> = WRY_DISABLED_FEATURES
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut rest: Vec<String> = Vec::new();
    if !perf.hardware_acceleration {
        rest.push("--disable-gpu".into());
    }
    for arg in perf.extra_browser_args.split_whitespace() {
        if let Some(list) = arg.strip_prefix("--disable-features=") {
            for f in list.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                if !disabled.iter().any(|d| d == f) {
                    disabled.push(f.to_string());
                }
            }
        } else if !rest.iter().any(|r| r == arg) {
            rest.push(arg.to_string());
        }
    }
    let mut out = format!("--disable-features={}", disabled.join(","));
    for r in rest {
        out.push(' ');
        out.push_str(&r);
    }
    out
}

/// What the main window is doing, and what was last sent to WebView2.
#[derive(Debug, Default)]
struct State {
    pause_when_hidden: bool,
    trim_when_unfocused: bool,
    hidden: bool,
    minimized: bool,
    /// Unfocused for longer than the trim delay.
    idle: bool,
    /// Bumped on every focus change so a stale idle timer does nothing.
    #[cfg_attr(not(windows), allow(dead_code))]
    focus_gen: u64,
    /// (controller visible, memory target normal) last applied.
    applied: Option<(bool, bool)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    pause_when_hidden: false,
    trim_when_unfocused: false,
    hidden: false,
    minimized: false,
    idle: false,
    focus_gen: 0,
    applied: None,
});

impl State {
    /// (controller visible, memory target normal) for the current state.
    fn wanted(&self) -> (bool, bool) {
        let away = self.hidden || self.minimized;
        let visible = !(away && self.pause_when_hidden);
        let normal = !(away || (self.idle && self.trim_when_unfocused));
        (visible, normal)
    }
}

fn update<R: Runtime>(window: &WebviewWindow<R>, change: impl FnOnce(&mut State)) {
    let wanted = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut s);
        let wanted = s.wanted();
        if s.applied == Some(wanted) {
            return;
        }
        s.applied = Some(wanted);
        wanted
    };
    #[cfg(windows)]
    set_webview2_state(window, wanted.0, wanted.1);
    #[cfg(not(windows))]
    let _ = (window, wanted);
}

/// Apply one-off settings right after the main window is built.
pub fn apply<R: Runtime>(window: &WebviewWindow<R>, perf: &Performance) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let gpu = perf.hardware_acceleration;
        window.with_webview(move |webview| {
            use webkit2gtk::{
                CacheModel, HardwareAccelerationPolicy, SettingsExt, WebContextExt, WebViewExt,
            };
            let view = webview.inner();
            if let Some(settings) = WebViewExt::settings(&view) {
                // Discord is a single-page app, so keeping whole previous pages
                // alive for back/forward navigation only costs memory.
                settings.set_enable_page_cache(false);
                if !gpu {
                    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
                }
            }
            if let Some(context) = view.context() {
                // WebKit's default "web browser" model caches the most resources
                // and previously viewed pages. "Document browser" keeps a
                // moderate cache, which is enough for one app on one origin.
                context.set_cache_model(CacheModel::DocumentBrowser);
            }
        })?;
    }

    {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.pause_when_hidden = perf.pause_when_hidden;
        s.trim_when_unfocused = perf.trim_when_unfocused;
    }
    crate::applog!(
        "lite: pauseWhenHidden={} trimWhenUnfocused={} hardwareAcceleration={}",
        perf.pause_when_hidden,
        perf.trim_when_unfocused,
        perf.hardware_acceleration
    );

    #[cfg(windows)]
    {
        let w = window.clone();
        window.on_window_event(move |event| match event {
            tauri::WindowEvent::Resized(_) => {
                let minimized = w.is_minimized().unwrap_or(false);
                update(&w, |s| s.minimized = minimized);
            }
            tauri::WindowEvent::Focused(focused) => {
                let focused = *focused;
                let gen = {
                    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    s.focus_gen = s.focus_gen.wrapping_add(1);
                    if !focused && s.trim_when_unfocused {
                        Some(s.focus_gen)
                    } else {
                        None
                    }
                };
                if focused {
                    update(&w, |s| s.idle = false);
                } else if let Some(gen) = gen {
                    let w2 = w.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(UNFOCUSED_TRIM_DELAY);
                        update(&w2, |s| {
                            if s.focus_gen == gen {
                                s.idle = true;
                            }
                        });
                    });
                }
            }
            _ => {}
        });
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (window, perf);

    Ok(())
}

/// The main window was hidden to the tray (`true`) or shown again.
pub fn set_hidden<R: Runtime>(window: &WebviewWindow<R>, hidden: bool) {
    update(window, |s| {
        s.hidden = hidden;
        if !hidden {
            s.minimized = false;
        }
    });
}

/// Send the controller visibility and memory target to WebView2.
///
/// `ICoreWebView2_19::MemoryUsageTargetLevel` needs WebView2 runtime 114+; on
/// older runtimes the interface is missing and only visibility changes.
#[cfg(windows)]
fn set_webview2_state<R: Runtime>(window: &WebviewWindow<R>, visible: bool, normal: bool) {
    crate::applog!(
        "lite: webview {}, memory target {}",
        if visible { "visible" } else { "hidden" },
        if normal { "normal" } else { "low" }
    );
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
            let controller = webview.controller();
            // Show before raising the target so the page paints at once.
            if visible {
                let _ = controller.SetIsVisible(true);
            }
            if let Ok(core) = controller.CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
            }
            if !visible {
                let _ = controller.SetIsVisible(false);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_args_match_wry() {
        assert_eq!(
            browser_args(&Performance::default()),
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
        );
    }

    #[test]
    fn gpu_off_and_extra_args_merge() {
        let perf = Performance {
            hardware_acceleration: false,
            extra_browser_args: "--disable-features=Foo,msPdfOOUI --js-flags=--x --disable-gpu"
                .into(),
            ..Performance::default()
        };
        assert_eq!(
            browser_args(&perf),
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Foo \
             --disable-gpu --js-flags=--x"
        );
    }

    #[test]
    fn wanted_state() {
        let mut s = State {
            pause_when_hidden: true,
            ..State::default()
        };
        assert_eq!(s.wanted(), (true, true));
        s.minimized = true;
        assert_eq!(s.wanted(), (false, false));
        s.pause_when_hidden = false;
        assert_eq!(s.wanted(), (true, false));
        s.minimized = false;
        s.idle = true;
        assert_eq!(s.wanted(), (true, true));
        s.trim_when_unfocused = true;
        assert_eq!(s.wanted(), (true, false));
    }
}
