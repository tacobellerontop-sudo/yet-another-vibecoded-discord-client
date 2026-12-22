//! Tray icon: show/hide the window, edit settings, client mods, quit.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_opener::OpenerExt;

use crate::badge::{self, Unread};
use crate::mods::{self, Known};
use crate::{applog, links, notify, settings, MAIN_LABEL};

const TRAY_ID: &str = "litecord-tray";
static TRAY_OK: AtomicBool = AtomicBool::new(false);
static LAST_UNREAD: Mutex<Option<Unread>> = Mutex::new(None);

/// `true` once the tray icon exists (close-to-tray needs it).
pub fn available() -> bool {
    TRAY_OK.load(Ordering::Relaxed)
}

/// Show the main window if hidden/minimized, otherwise hide it.
pub fn toggle_main<R: Runtime>(app: &AppHandle<R>) {
    let Some(w) = app.get_webview_window(MAIN_LABEL) else {
        return;
    };
    let visible = w.is_visible().unwrap_or(false);
    let minimized = w.is_minimized().unwrap_or(false);
    if visible && !minimized {
        hide_main(app);
    } else {
        show_main(app);
    }
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN_LABEL) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        #[cfg(windows)]
        crate::lite::set_webview2_memory_target(&w, true);
    }
}

pub fn hide_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN_LABEL) {
        let _ = w.hide();
        #[cfg(windows)]
        crate::lite::set_webview2_memory_target(&w, false);
    }
}

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "Show / Hide", true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", "Edit settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Litecord", true, None::<&str>)?;
    // Ticked when discord:// links open this copy of Litecord right now, so
    // it also shows when the official client has taken them back.
    let links_item = CheckMenuItem::with_id(
        app,
        "discord-links",
        "Open Discord links in Litecord",
        cfg!(any(windows, target_os = "linux")),
        links::is_registered(app),
        None::<&str>,
    )?;
    let titlebar_item = CheckMenuItem::with_id(
        app,
        "custom-title-bar",
        "Title bar inside Discord (restarts)",
        true,
        settings::load(app).custom_title_bar,
        None::<&str>,
    )?;
    let sep = PredefinedMenuItem::separator(app)?;
    let mods_menu = Submenu::with_items(
        app,
        "Mods",
        true,
        &[
            &CheckMenuItem::with_id(
                app,
                "mods-toggle",
                "Load mods (restarts)",
                true,
                mods::active(),
                None::<&str>,
            )?,
            &MenuItem::with_id(app, "mods-folder", "Open mods folder", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(
                app,
                "mods-corrode",
                "Install or update Corrode (restarts)",
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(
                app,
                "mods-vencord",
                "Install or update Vencord (restarts)",
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "restart", "Restart Litecord", true, None::<&str>)?,
        ],
    )?;
    let plugins_menu = Submenu::with_items(
        app,
        "Plugins",
        true,
        &[&CheckMenuItem::with_id(
            app,
            "plugin-invite-server",
            "Browser \u{201c}Open in app\u{201d} server (restarts)",
            true,
            settings::load(app).plugins.invite_server,
            None::<&str>,
        )?],
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &toggle,
            &links_item,
            &titlebar_item,
            &settings_item,
            &mods_menu,
            &plugins_menu,
            &sep,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Discord (Lite)")
        .menu(&menu)
        // Left click toggles the window (Windows); the menu is on right click.
        // Linux tray hosts always show the menu and don't report clicks.
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "toggle" => toggle_main(app),
            "discord-links" => {
                let want = !links::is_registered(app);
                let result = links::apply(app, want).and_then(|()| {
                    settings::set_value(app, "openDiscordLinks", serde_json::Value::Bool(want))
                });
                if let Err(e) = result {
                    applog!("could not change discord:// handler: {e}");
                }
                let _ = links_item.set_checked(links::is_registered(app));
            }
            "custom-title-bar" => {
                let on = !settings::load(app).custom_title_bar;
                match settings::update(app, |s| s.custom_title_bar = on) {
                    Ok(()) => app.restart(),
                    Err(e) => tell(app, "Couldn't change the title bar setting", &e),
                }
            }
            "settings" => {
                if let Some(p) = settings::path(app) {
                    if let Err(e) = app.opener().open_path(p.to_string_lossy(), None::<&str>) {
                        applog!("could not open settings file: {e}");
                    }
                }
            }
            "mods-toggle" => {
                let on = !mods::active();
                match settings::update(app, |s| s.mods.enabled = on) {
                    Ok(()) => {
                        applog!(
                            "mods: turned {} from the tray",
                            if on { "on" } else { "off" }
                        );
                        app.restart();
                    }
                    Err(e) => tell(app, "Couldn't change the mods setting", &e),
                }
            }
            "mods-folder" => match mods::ensure_folder(app) {
                Some(dir) => {
                    if let Err(e) = app.opener().open_path(dir.to_string_lossy(), None::<&str>) {
                        applog!("could not open mods folder: {e}");
                    }
                }
                None => tell(
                    app,
                    "No mods folder",
                    "Litecord couldn't create its mods folder.",
                ),
            },
            "mods-corrode" => install_mod(app, Known::Corrode),
            "mods-vencord" => install_mod(app, Known::Vencord),
            "plugin-invite-server" => {
                let on = !settings::load(app).plugins.invite_server;
                match settings::update(app, |s| s.plugins.invite_server = on) {
                    Ok(()) => {
                        applog!(
                            "invite server plugin: turned {} from the tray",
                            if on { "on" } else { "off" }
                        );
                        app.restart();
                    }
                    Err(e) => tell(app, "Couldn't change the plugin setting", &e),
                }
            }
            "restart" => app.restart(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    TRAY_OK.store(true, Ordering::Relaxed);
    Ok(())
}

/// Show a short native notification about a tray action.
fn tell<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    applog!("{title}: {body}");
    notify::show_native(
        app.config().identifier.clone(),
        title.to_string(),
        body.to_string(),
        |_| {},
    );
}

/// Download a known mod into the mods folder, switch mods on, and restart.
fn install_mod<R: Runtime>(app: &AppHandle<R>, which: Known) {
    let Some(dir) = mods::ensure_folder(app) else {
        tell(
            app,
            "No mods folder",
            "Litecord couldn't create its mods folder.",
        );
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let result = mods::install(&dir, which)
            .and_then(|_| settings::update(&app, |s| s.mods.enabled = true));
        match result {
            Ok(()) => app.request_restart(),
            Err(e) => tell(&app, &format!("Couldn't install {}", which.label()), &e),
        }
    });
}

/// Update the tray tooltip and icon for the unread state.
pub fn set_unread<R: Runtime>(app: &AppHandle<R>, unread: Unread) {
    {
        let mut last = LAST_UNREAD.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(unread) {
            return;
        }
        *last = Some(unread);
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let tip = match (unread.mentions, unread.any) {
        (0, false) => "Discord (Lite)".to_string(),
        (0, true) => "Discord (Lite): unread messages".to_string(),
        (1, _) => "Discord (Lite): 1 mention".to_string(),
        (n, _) => format!("Discord (Lite): {n} mentions"),
    };
    let _ = tray.set_tooltip(Some(tip));
    if let Some(icon) = badge::tray_icon_with_badge(app, unread) {
        let _ = tray.set_icon(Some(icon));
    }
}
