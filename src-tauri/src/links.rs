//! Opening Discord links from other apps (the browser's "Open in app",
//! a `discord://` link, or a discord.com / discord.gg URL passed on the
//! command line) in the Litecord window.
//!
//! The `discord://` scheme is only claimed when the user turns it on
//! (`openDiscordLinks` in settings.json, or the tray menu), because the
//! official Discord client uses the same scheme. Litecord remembers the
//! previous handler and puts it back when the option is turned off.
//!
//! The URL mapping is free of Tauri types so it can be unit tested anywhere.

use url::Url;

/// The URL scheme Discord's web app uses for "Open in app" links.
pub const SCHEME: &str = "discord";

/// Hosts whose https links are accepted on the command line and rewritten to
/// `https://discord.com`.
const DISCORD_HOSTS: &[&str] = &[
    "discord.com",
    "www.discord.com",
    "ptb.discord.com",
    "canary.discord.com",
    "discordapp.com",
    "www.discordapp.com",
];

/// Map a link handed to Litecord by the OS to the discord.com page to show.
///
/// Accepts `discord://-/channels/…`, `discord:///invite/…`,
/// `discord://invite/…`, `https://discord.com/…` (and the other Discord
/// hosts) and `https://discord.gg/CODE`. Anything else returns `None`, so a
/// link can only ever open a page on `https://discord.com`.
pub fn to_discord_url(arg: &str) -> Option<Url> {
    let arg = arg.trim();
    let parsed = Url::parse(arg).ok()?;
    let (path, query) = match parsed.scheme() {
        SCHEME => {
            // Everything after "discord:", which may be "//-/x", "///x" or
            // "//x"; the first segment is a placeholder host or the start of
            // the path.
            let rest = &arg[SCHEME.len() + 1..];
            let rest = rest.trim_start_matches('/');
            let (head, tail) = rest.split_once('/').unwrap_or((rest, ""));
            let head_is_host =
                head == "-" || DISCORD_HOSTS.iter().any(|h| head.eq_ignore_ascii_case(h));
            let rest = if head_is_host {
                tail.to_string()
            } else {
                rest.to_string()
            };
            // Split off the query ourselves; drop any fragment.
            let rest = rest.split('#').next().unwrap_or("");
            let (p, q) = rest.split_once('?').unwrap_or((rest, ""));
            (format!("/{p}"), q.to_string())
        }
        "https" => {
            let host = parsed.host_str()?.to_ascii_lowercase();
            let query = parsed.query().unwrap_or("").to_string();
            if host == "discord.gg" || host == "www.discord.gg" {
                let code = parsed.path().trim_matches('/');
                if code.is_empty() {
                    return None;
                }
                (format!("/invite/{code}"), query)
            } else if DISCORD_HOSTS.contains(&host.as_str()) {
                (parsed.path().to_string(), query)
            } else {
                return None;
            }
        }
        _ => return None,
    };

    let path = path.trim_end_matches('/');
    let path = if path.is_empty() { "/app" } else { path };
    let mut url = Url::parse("https://discord.com").ok()?;
    url.set_path(path);
    if !query.is_empty() {
        url.set_query(Some(&query));
    }
    // set_path percent-encodes and resolves dot segments, but make sure the
    // result is still a plain discord.com page.
    if url.host_str() != Some("discord.com") || url.scheme() != "https" {
        return None;
    }
    Some(url)
}

/// The first Discord link among the process arguments (`args[0]` is the
/// program and is skipped).
pub fn from_args<S: AsRef<str>>(args: &[S]) -> Option<Url> {
    args.iter().skip(1).find_map(|a| to_discord_url(a.as_ref()))
}

/// Escape a path for the `Exec` key of a .desktop file.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn desktop_exec_quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[cfg(any(windows, target_os = "linux"))]
mod os {
    use std::path::PathBuf;

    use serde::{Deserialize, Serialize};
    use tauri::{AppHandle, Manager, Runtime};

    /// What the `discord://` handler was before Litecord took it over.
    #[derive(Debug, Default, Serialize, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Previous {
        /// Windows: the values under `HKCU\Software\Classes\discord`.
        pub class_name: Option<String>,
        pub icon: Option<String>,
        pub command: Option<String>,
        /// Linux: the previous default .desktop file.
        pub desktop_file: Option<String>,
    }

    pub fn backup_path<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
        app.path()
            .app_config_dir()
            .ok()
            .map(|d| d.join("discord-link-handler-backup.json"))
    }

    pub fn save_previous<R: Runtime>(app: &AppHandle<R>, prev: &Previous) -> Result<(), String> {
        let p = backup_path(app).ok_or("no config folder")?;
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(prev).map_err(|e| e.to_string())?;
        std::fs::write(&p, json + "\n").map_err(|e| e.to_string())
    }

    pub fn take_previous<R: Runtime>(app: &AppHandle<R>) -> Option<Previous> {
        let p = backup_path(app)?;
        let prev = std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let _ = std::fs::remove_file(&p);
        prev
    }

    pub fn current_exe() -> Result<String, String> {
        let exe = tauri::utils::platform::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.to_string_lossy().to_string();
        // A \\?\ prefix would end up in the registry command line.
        Ok(exe.strip_prefix(r"\\?\").unwrap_or(&exe).to_string())
    }
}

#[cfg(windows)]
mod imp {
    use tauri::{AppHandle, Runtime};
    use windows_registry::CURRENT_USER;

    use super::os::{current_exe, save_previous, take_previous, Previous};
    use super::SCHEME;

    fn key() -> String {
        format!(r"Software\Classes\{SCHEME}")
    }

    fn our_command() -> Result<String, String> {
        Ok(format!("\"{}\" \"%1\"", current_exe()?))
    }

    fn read(path: &str) -> Option<String> {
        CURRENT_USER.open(path).ok()?.get_string("").ok()
    }

    pub fn is_registered() -> bool {
        match (
            read(&format!(r"{}\shell\open\command", key())),
            our_command(),
        ) {
            (Some(cmd), Ok(ours)) => cmd.eq_ignore_ascii_case(&ours),
            _ => false,
        }
    }

    pub fn register<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let base = key();
        let exe = current_exe()?;
        let command = read(&format!(r"{base}\shell\open\command"));
        // Remember the official client's (or anyone else's) entry, but don't
        // overwrite an older backup with our own entry.
        if command.is_some() && !is_registered() {
            save_previous(
                app,
                &Previous {
                    class_name: read(&base),
                    icon: read(&format!(r"{base}\DefaultIcon")),
                    command,
                    desktop_file: None,
                },
            )?;
        }
        let e = |e: windows_core::Error| e.to_string();
        let k = CURRENT_USER.create(&base).map_err(e)?;
        k.set_string("", "URL:Discord Protocol").map_err(e)?;
        k.set_string("URL Protocol", "").map_err(e)?;
        CURRENT_USER
            .create(format!(r"{base}\DefaultIcon"))
            .map_err(e)?
            .set_string("", format!("{exe},0"))
            .map_err(e)?;
        CURRENT_USER
            .create(format!(r"{base}\shell\open\command"))
            .map_err(e)?
            .set_string("", our_command()?)
            .map_err(e)?;
        Ok(())
    }

    pub fn unregister<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let base = key();
        let ours = is_registered();
        let prev = take_previous(app);
        let e = |e: windows_core::Error| e.to_string();
        match prev {
            Some(Previous {
                class_name,
                icon,
                command: Some(command),
                ..
            }) if ours => {
                let k = CURRENT_USER.create(&base).map_err(e)?;
                k.set_string("", class_name.as_deref().unwrap_or("URL:Discord Protocol"))
                    .map_err(e)?;
                k.set_string("URL Protocol", "").map_err(e)?;
                if let Some(icon) = icon {
                    CURRENT_USER
                        .create(format!(r"{base}\DefaultIcon"))
                        .map_err(e)?
                        .set_string("", icon)
                        .map_err(e)?;
                }
                CURRENT_USER
                    .create(format!(r"{base}\shell\open\command"))
                    .map_err(e)?
                    .set_string("", command)
                    .map_err(e)?;
            }
            // Nothing to restore: remove our entry, but never someone else's.
            _ if ours => CURRENT_USER.remove_tree(&base).map_err(e)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::PathBuf;
    use std::process::Command;

    use tauri::{AppHandle, Manager, Runtime};

    use super::os::{current_exe, save_previous, take_previous, Previous};
    use super::{desktop_exec_quote, SCHEME};

    fn mime() -> String {
        format!("x-scheme-handler/{SCHEME}")
    }

    fn file_name<R: Runtime>(app: &AppHandle<R>) -> String {
        format!("{}.discord-links.desktop", app.config().identifier)
    }

    fn applications_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
        app.path().data_dir().ok().map(|d| d.join("applications"))
    }

    fn query_default() -> Option<String> {
        let out = Command::new("xdg-mime")
            .args(["query", "default", &mime()])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        let first = s.lines().next()?.trim();
        (!first.is_empty()).then(|| first.to_string())
    }

    fn set_default(desktop_file: &str) -> Result<(), String> {
        let status = Command::new("xdg-mime")
            .args(["default", desktop_file, &mime()])
            .status()
            .map_err(|e| format!("xdg-mime: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("xdg-mime failed: {status}"))
        }
    }

    fn refresh(dir: &std::path::Path) {
        // Optional: not every distro ships desktop-file-utils.
        let _ = Command::new("update-desktop-database").arg(dir).status();
    }

    pub fn is_registered_for<R: Runtime>(app: &AppHandle<R>) -> bool {
        query_default().as_deref() == Some(file_name(app).as_str())
    }

    pub fn register<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let dir = applications_dir(app).ok_or("no data folder")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let ours = file_name(app);
        let previous = query_default();
        if previous.as_deref() != Some(ours.as_str()) {
            save_previous(
                app,
                &Previous {
                    desktop_file: previous,
                    ..Previous::default()
                },
            )?;
        }
        // AppImages must be started through the AppImage, not the extracted
        // binary inside the temporary mount.
        let exec = app
            .env()
            .appimage
            .map(|p| p.to_string_lossy().to_string())
            .map_or_else(current_exe, Ok)?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name} (Discord links)\n\
             Exec={exec} %u\nTerminal=false\nMimeType={mime};\nNoDisplay=true\n",
            name = app.config().product_name.as_deref().unwrap_or("Litecord"),
            exec = desktop_exec_quote(&exec),
            mime = mime(),
        );
        std::fs::write(dir.join(&ours), entry).map_err(|e| e.to_string())?;
        refresh(&dir);
        set_default(&ours)
    }

    pub fn unregister<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let ours = file_name(app);
        let was_ours = is_registered_for(app);
        if let Some(Previous {
            desktop_file: Some(prev),
            ..
        }) = take_previous(app)
        {
            if was_ours {
                let _ = set_default(&prev);
            }
        }
        if let Some(dir) = applications_dir(app) {
            let _ = std::fs::remove_file(dir.join(&ours));
            refresh(&dir);
        }
        Ok(())
    }
}

#[cfg(any(windows, target_os = "linux"))]
pub use os_api::*;

#[cfg(any(windows, target_os = "linux"))]
mod os_api {
    use tauri::{AppHandle, Runtime};

    use crate::applog;

    /// `true` if `discord://` links currently open this copy of Litecord.
    pub fn is_registered<R: Runtime>(_app: &AppHandle<R>) -> bool {
        #[cfg(windows)]
        return super::imp::is_registered();
        #[cfg(target_os = "linux")]
        return super::imp::is_registered_for(_app);
    }

    /// Claim or release `discord://` so the OS matches the setting.
    pub fn apply<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<(), String> {
        let registered = is_registered(app);
        let result = match (enabled, registered) {
            (true, false) => super::imp::register(app),
            (false, true) => super::imp::unregister(app),
            // Already off. If a backup is left over (the official client
            // took the scheme back in the meantime), clear it and our
            // .desktop file without touching the current handler.
            (false, false) => {
                if super::os::backup_path(app).is_some_and(|p| p.exists()) {
                    super::imp::unregister(app)
                } else {
                    Ok(())
                }
            }
            (true, true) => Ok(()),
        };
        match &result {
            Ok(()) if enabled != registered => {
                applog!(
                    "discord:// links: {}",
                    if enabled { "claimed" } else { "released" }
                )
            }
            Ok(()) => {}
            Err(e) => applog!("discord:// links: could not update handler: {e}"),
        }
        result
    }
}

/// macOS (paused) would need an Info.plist entry; nothing to do at runtime.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn is_registered<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn apply<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _enabled: bool) -> Result<(), String> {
    Err("not supported on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(s: &str) -> Option<String> {
        to_discord_url(s).map(|u| u.to_string())
    }

    #[test]
    fn discord_scheme_forms() {
        let ch = Some("https://discord.com/channels/1/2".to_string());
        assert_eq!(map("discord://-/channels/1/2"), ch);
        assert_eq!(map("discord:///channels/1/2"), ch);
        assert_eq!(map("discord://channels/1/2"), ch);
        assert_eq!(map("discord://discord.com/channels/1/2/"), ch);
        assert_eq!(
            map("discord://-/invite/abcDEF"),
            Some("https://discord.com/invite/abcDEF".into())
        );
        assert_eq!(
            map("discord:///invite/abc?event=9#x"),
            Some("https://discord.com/invite/abc?event=9".into())
        );
        assert_eq!(
            map("discord://-/channels/@me"),
            Some("https://discord.com/channels/@me".into())
        );
    }

    #[test]
    fn bare_scheme_opens_the_app() {
        for s in ["discord://", "discord:///", "discord://-/", "discord:"] {
            assert_eq!(map(s), Some("https://discord.com/app".into()), "{s}");
        }
    }

    #[test]
    fn https_links() {
        assert_eq!(
            map("https://discord.gg/abc"),
            Some("https://discord.com/invite/abc".into())
        );
        assert_eq!(
            map("https://ptb.discord.com/channels/1/2"),
            Some("https://discord.com/channels/1/2".into())
        );
        assert_eq!(
            map("https://discordapp.com/invite/x"),
            Some("https://discord.com/invite/x".into())
        );
        assert_eq!(map("https://discord.gg/"), None);
    }

    #[test]
    fn only_discord_com_comes_out() {
        for s in [
            "https://evil.example/channels/1",
            "https://discord.com.evil.example/x",
            "http://discord.com/app",
            "file:///etc/passwd",
            "steam://run/1",
            "--shim",
            "C:\\Users\\x",
        ] {
            assert_eq!(map(s), None, "{s}");
        }
        // Tricks inside the path stay on discord.com.
        for s in [
            "discord://-/..//evil.example/x",
            "discord://-//evil.example/x",
            "discord://-/@evil.example",
            "discord://-/%2F%2Fevil.example",
        ] {
            let u = to_discord_url(s).expect(s);
            assert_eq!(u.host_str(), Some("discord.com"), "{s} -> {u}");
            assert_eq!(u.scheme(), "https");
        }
    }

    #[test]
    fn finds_link_in_args() {
        let args = ["litecord.exe", "--shim", "discord://-/invite/q"];
        assert_eq!(
            from_args(&args).map(|u| u.to_string()),
            Some("https://discord.com/invite/q".into())
        );
        assert_eq!(from_args(&["litecord", "discord://-/x"][..1]), None);
    }

    #[test]
    fn exec_quoting() {
        assert_eq!(
            desktop_exec_quote("/opt/My $App/lite\"cord"),
            "\"/opt/My \\$App/lite\\\"cord\""
        );
    }
}
