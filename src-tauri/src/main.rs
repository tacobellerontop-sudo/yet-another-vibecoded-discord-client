// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Litecord: a thin native window around the official Discord web app.
//!
//! It never reads or changes Discord's messages, tokens or account state,
//! and it does not define `window.DiscordNative` (browser mode). Client mods
//! the user adds to the mods folder are loaded only when switched on.

mod applog;
mod badge;
mod inject;
mod links;
mod lite;
mod mods;
mod nav;
mod notify;
mod plugins;
mod popup;
mod ptt;
mod settings;
mod shim;
mod titlebar;
mod tray;

use tauri::webview::{NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use url::Url;

const START_URL: &str = "https://discord.com/app";
pub(crate) const MAIN_LABEL: &str = "main";

/// Hand a URL to the operating system (default browser or mail client).
pub(crate) fn open_external(app: &AppHandle, url: &Url) {
    match app.opener().open_url(url.as_str(), None::<&str>) {
        Ok(()) => applog!("opened in system browser: {url}"),
        Err(e) => applog!("could not open {url} externally: {e}"),
    }
}

/// Media permissions the webview may hand to discord.com.
///
/// Navigation is restricted to Discord and its captcha providers (see
/// `nav.rs`), so in practice only those origins can ask.
fn permission_policy(kind: PermissionKind, native_notifications: bool) -> PermissionResponse {
    match kind {
        // Web notifications are intercepted and shown natively (notify.rs).
        PermissionKind::Notifications if native_notifications => PermissionResponse::Allow,
        PermissionKind::Microphone | PermissionKind::Camera | PermissionKind::DisplayCapture => {
            if cfg!(target_os = "linux") {
                // WebKitGTK has no built-in prompt; if we return Default the
                // request is silently denied. The OS / xdg-desktop-portal still
                // asks the user before screen sharing.
                PermissionResponse::Allow
            } else {
                // WebView2 and WKWebView show their own permission prompt
                // (and macOS adds its system-level prompt on top).
                PermissionResponse::Default
            }
        }
        _ => PermissionResponse::Default,
    }
}

/// Show a Discord link the OS handed to an already running Litecord.
pub(crate) fn open_link_in_window(app: &AppHandle, url: Url) {
    tray::show_main(app);
    if let Some(w) = app.get_webview_window(MAIN_LABEL) {
        applog!("opening Discord link: {url}");
        if let Err(e) = w.navigate(url) {
            applog!("could not open Discord link: {e}");
        }
    }
}

fn build_main_window(
    app: &tauri::App,
    cfg: &settings::Settings,
    shim_mode: shim::Mode,
    start: Url,
) -> tauri::Result<()> {
    let nav_app = app.handle().clone();
    let popup_app = app.handle().clone();
    let load_app = app.handle().clone();
    let custom_title_bar = cfg.custom_title_bar;

    let mut builder = WebviewWindowBuilder::new(app, MAIN_LABEL, WebviewUrl::External(start))
        .title("Discord (Lite)")
        .inner_size(1280.0, 800.0)
        .min_inner_size(800.0, 500.0)
        .resizable(true)
        // The custom title bar draws its own buttons (see src/titlebar.rs).
        .decorations(!custom_title_bar)
        // Let the page handle HTML5 drag and drop itself, so dragging files
        // into a channel uploads them (Tauri's own handler would swallow the
        // drop on Windows).
        .disable_drag_drop_handler()
        // Persistent, non-incognito profile so the login survives restarts.
        .incognito(false)
        // Every navigation, including iframes on macOS/Linux.
        .on_navigation(move |url| {
            if !nav::decide_any_frame(url) {
                return false;
            }
            // WebView2 only reports main-frame navigations here, so on
            // Windows we can send non-Discord pages straight to the browser.
            if cfg!(windows) && matches!(url.scheme(), "http" | "https") && !nav::is_in_app(url) {
                applog!("navigation leaves Discord: {url}");
                open_external(&nav_app, url);
                return false;
            }
            true
        })
        // window.open() and target=_blank links.
        .on_new_window(move |url, features| {
            let decision = nav::decide_top_level(&url);
            applog!("new window: {url} -> {decision:?}");
            match decision {
                nav::Decision::InApp => NewWindowResponse::Allow,
                nav::Decision::External => {
                    open_external(&popup_app, &url);
                    NewWindowResponse::Deny
                }
                // window.open() with no URL yet; the address is set later.
                nav::Decision::Block if url.as_str() == "about:blank" => {
                    popup::catch_blank(&popup_app, features)
                }
                nav::Decision::Block => NewWindowResponse::Deny,
            }
        })
        // Main-frame fallback for macOS/Linux, where on_navigation can't tell
        // the main frame from an iframe: if the top-level page leaves Discord,
        // open it in the browser and go back to the app.
        .on_page_load(move |window, payload| {
            if payload.event() != PageLoadEvent::Started {
                return;
            }
            if custom_title_bar {
                titlebar::watch_page(&load_app);
            }
            let url = payload.url();
            if matches!(url.scheme(), "http" | "https") && !nav::is_in_app(url) {
                applog!("main frame left Discord: {url}");
                open_external(&load_app, url);
                let _ = window.navigate(START_URL.parse().expect("valid start URL"));
            }
        })
        .on_permission_request({
            let notifications = cfg.native_notifications;
            move |_webview, kind| permission_policy(kind, notifications)
        });

    if custom_title_bar {
        titlebar::enable(app.handle())?;
        // In case the first page never starts loading.
        titlebar::watch_page(app.handle());
        builder = builder.initialization_script(titlebar::script());
    }

    // Off by default: defining DiscordNative switches the web app to desktop
    // mode. See shim/discordnative.js.
    if shim_mode != shim::Mode::Off {
        let absent = shim::absent_paths();
        shim::enable(app.handle(), shim_mode, &absent)?;
        builder = builder.initialization_script(shim::script(shim_mode, &absent));
    }

    // Off by default: the user's own client mods (see src/mods.rs).
    if mods::enabled(cfg.mods.enabled) {
        for script in mods::enable(app.handle())? {
            builder = builder.initialization_script(script);
        }
        mods::set_active(true);
    }

    if cfg.hide_download_prompts {
        builder = builder.initialization_script(inject::hide_download_prompts_script());
    }
    if cfg.unread_badge {
        let badge_app = app.handle().clone();
        builder = builder.on_document_title_changed(move |window, title| {
            badge::apply(&badge_app, &window, badge::parse_title(&title));
        });
    }

    // Keep cookies/localStorage in the app's own data folder. macOS ignores
    // this and always uses WKWebView's default persistent store.
    #[cfg(not(target_os = "macos"))]
    {
        let dir = app.path().app_local_data_dir()?.join("webview");
        builder = builder.data_directory(dir);
    }

    let window = builder.build()?;

    #[cfg(target_os = "linux")]
    window.with_webview(|webview| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        // WebKitGTK ships with getUserMedia and WebRTC switched off.
        if let Some(settings) = WebViewExt::settings(&webview.inner()) {
            settings.set_enable_media_stream(true);
            settings.set_enable_webrtc(true);
            settings.set_enable_mediasource(true);
        }
    })?;

    lite::apply(&window)?;

    if cfg.native_notifications {
        notify::install(&window, app.handle())?;
    }

    // Close button hides to the tray (when there is one) instead of quitting.
    if cfg.close_to_tray {
        let close_app = app.handle().clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::available() {
                    api.prevent_close();
                    tray::hide_main(&close_app);
                }
            }
        });
    }

    // Debug builds and the "devtools" CI artifact can open the inspector on
    // start with LITECORD_DEVTOOLS=1 (it is also reachable via right-click).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    if std::env::var("LITECORD_DEVTOOLS").as_deref() == Ok("1") {
        window.open_devtools();
    }

    #[cfg(not(any(debug_assertions, feature = "devtools")))]
    let _ = window;

    Ok(())
}

fn main() {
    tauri::Builder::default()
        // Only the Rust API is used. Its default click-interception script is
        // switched off: it would inject JS into discord.com and route link
        // clicks through IPC, which the remote page is (correctly) not
        // allowed to call, so the links did nothing.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        // A second launch brings the running window back. When it was
        // started for a Discord link (discord://… or a discord.com URL),
        // that page is opened in the window.
        .plugin(tauri_plugin_single_instance::init(
            |app, args, _cwd| match links::from_args(&args) {
                Some(url) => open_link_in_window(app, url),
                None => tray::show_main(app),
            },
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            shim::shim_log,
            mods::mods_fetch,
            mods::mods_storage_set,
            mods::mods_storage_delete,
            mods::mods_relaunch,
            titlebar::titlebar
        ])
        .setup(|app| {
            applog::init(app.handle());
            let cfg = settings::load(app.handle());
            let args: Vec<String> = std::env::args().collect();
            let start = match links::from_args(&args) {
                Some(url) => {
                    applog!("started for Discord link: {url}");
                    url
                }
                None => START_URL.parse().expect("valid start URL"),
            };
            // Optional plugins, registered before the window is built so
            // their init scripts reach it.
            if cfg.plugins.invite_server {
                app.handle().plugin(plugins::invite_server::init())?;
            }
            build_main_window(app, &cfg, shim::mode(), start)?;
            // Claim or release discord:// to match the setting (also keeps the
            // registration pointing at this exe after it moved or updated).
            #[cfg(any(windows, target_os = "linux"))]
            let _ = links::apply(app.handle(), cfg.open_discord_links);
            if let Err(e) = tray::create(app.handle()) {
                applog!("tray icon unavailable: {e}");
            }
            if cfg.push_to_talk.enabled {
                ptt::register(app.handle(), &cfg.push_to_talk.shortcut);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Litecord");
}
