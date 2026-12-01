//! Optional `window.DiscordNative` shim (see `shim/discordnative.js`).
//!
//! Off unless `LITECORD_SHIM=1|discover` or `--shim[=discover]` is given.
//! When on, and only then:
//! - the shim script is injected into the main window;
//! - one IPC command, `shim_log`, is granted to `https://discord.com` and
//!   `https://*.discord.com` in the main window, so the shim can append its
//!   records to a log file. Nothing else is exposed to the page.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::CapabilityBuilder;
use tauri::{AppHandle, Manager, Runtime};

use crate::{applog, MAIN_LABEL};

const SCRIPT: &str = include_str!("../../shim/discordnative.js");
const CONFIG_SLOT: &str = "/*LITECORD_CONFIG*/ null";
/// fzstd 0.1.1 (MIT, Arjun Barrett), the UMD build from npm, unmodified.
/// Only injected in [`Mode::On`], for the `discord_zstd` handler.
const FZSTD: &str = include_str!("../../shim/vendor/fzstd.js");
const FZSTD_SLOT: &str = "/*LITECORD_FZSTD*/ null";

/// Hard limits so a misbehaving page can't fill the disk.
const MAX_ENTRY_LEN: usize = 400;
const MAX_ENTRIES_PER_CALL: usize = 500;
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    /// `LITECORD_SHIM=1` / `--shim`. Discover mode plus the few real
    /// handlers that discovery showed are needed (phase 4).
    On,
    Discover,
}

fn parse_mode(value: &str) -> Option<Mode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" => Some(Mode::Off),
        "1" | "on" | "true" => Some(Mode::On),
        "discover" => Some(Mode::Discover),
        _ => None,
    }
}

/// Read the mode from the command line (wins) or `LITECORD_SHIM`.
pub fn mode_from(args: &[String], env: Option<&str>) -> Mode {
    for a in args.iter().skip(1) {
        if a == "--shim" {
            return Mode::On;
        }
        if let Some(v) = a.strip_prefix("--shim=") {
            return parse_mode(v).unwrap_or(Mode::On);
        }
    }
    env.and_then(parse_mode).unwrap_or(Mode::Off)
}

pub fn mode() -> Mode {
    let args: Vec<String> = std::env::args().collect();
    mode_from(&args, std::env::var("LITECORD_SHIM").ok().as_deref())
}

/// `LITECORD_SHIM_ABSENT`: comma-separated DiscordNative paths to report as missing.
pub fn absent_paths() -> Vec<String> {
    std::env::var("LITECORD_SHIM_ABSENT")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// The shim script with its configuration filled in.
pub fn script(mode: Mode, absent: &[String]) -> String {
    let mut config = serde_json::json!({ "mode": mode, "absent": absent });
    if mode == Mode::On {
        config["system"] = system_info();
    }
    let script = SCRIPT.replacen(CONFIG_SLOT, &config.to_string(), 1);
    if mode != Mode::On {
        return script;
    }
    // The UMD wrapper sees `module`/`exports` and fills them instead of
    // setting a global, so fzstd stays private to the shim.
    let fzstd = format!(
        "(function () {{ var module = {{ exports: {{}} }}, exports = module.exports;\n\
         /* fzstd 0.1.1, MIT License, Copyright (c) 2020 Arjun Barrett */\n{FZSTD}\n\
         return module.exports; }})()"
    );
    script.replacen(FZSTD_SLOT, &fzstd, 1)
}

/// Facts about this machine for handler mode, in the form Node.js reports
/// them (`process.platform`, `os.arch()`, `os.release()`), because the app
/// splits and compares them (discovery run 5: settings crashed on stubs).
/// Nothing here describes Discord's client, only the OS Litecord runs on.
fn system_info() -> serde_json::Value {
    let platform = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        other => other,
    };
    serde_json::json!({ "platform": platform, "arch": arch, "release": os_release() })
}

#[cfg(windows)]
fn os_release() -> String {
    let v = windows_version::OsVersion::current();
    format!("{}.{}.{}", v.major, v.minor, v.build)
}

#[cfg(target_os = "linux")]
fn os_release() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn os_release() -> String {
    String::new()
}

struct LogFile(Mutex<Option<PathBuf>>);

/// Grant `shim_log` to discord.com in the main window and open the log file.
pub fn enable<R: Runtime>(app: &AppHandle<R>, mode: Mode, absent: &[String]) -> tauri::Result<()> {
    app.add_capability(
        CapabilityBuilder::new("litecord-shim-log")
            .remote("https://discord.com".into())
            .remote("https://*.discord.com".into())
            .local(false)
            .window(MAIN_LABEL)
            .permission("allow-shim-log"),
    )?;

    let path = app.path().app_log_dir().ok().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Some(dir.join(format!("discordnative-{secs}.log")))
    });
    if let Some(p) = &path {
        let header = format!(
            "# Litecord {} DiscordNative shim log\n# mode={mode:?} absent={absent:?}\n# os={} webview={}\n",
            app.package_info().version,
            std::env::consts::OS,
            tauri::webview_version().unwrap_or_else(|_| "unknown".into()),
        );
        let _ = std::fs::write(p, header);
        applog!("DiscordNative shim {mode:?}: logging to {}", p.display());
    }
    app.manage(LogFile(Mutex::new(path)));
    Ok(())
}

/// Append shim records to the log file. Only reachable from discord.com in
/// the main window, and only when the shim is enabled (see [`enable`]).
#[tauri::command]
pub fn shim_log<R: Runtime>(app: AppHandle<R>, entries: Vec<String>) {
    let Some(state) = app.try_state::<LogFile>() else {
        return;
    };
    let Ok(guard) = state.0.lock() else { return };
    let Some(path) = guard.as_ref() else { return };
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_FILE_BYTES {
        return;
    }
    let Ok(mut f) = OpenOptions::new().append(true).open(path) else {
        return;
    };
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for e in entries.iter().take(MAX_ENTRIES_PER_CALL) {
        let line: String = e
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_ENTRY_LEN)
            .collect();
        let _ = writeln!(f, "{secs} {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn off_by_default() {
        assert_eq!(mode_from(&args(&["litecord"]), None), Mode::Off);
        assert_eq!(mode_from(&args(&["litecord"]), Some("0")), Mode::Off);
        assert_eq!(mode_from(&args(&["litecord"]), Some("bogus")), Mode::Off);
    }

    #[test]
    fn env_and_flags() {
        assert_eq!(mode_from(&args(&["x"]), Some("discover")), Mode::Discover);
        assert_eq!(mode_from(&args(&["x"]), Some("1")), Mode::On);
        assert_eq!(mode_from(&args(&["x", "--shim"]), None), Mode::On);
        assert_eq!(
            mode_from(&args(&["x", "--shim=discover"]), Some("0")),
            Mode::Discover
        );
    }

    #[test]
    fn config_slot_is_filled() {
        assert!(SCRIPT.contains(CONFIG_SLOT), "placeholder missing from JS");
        let s = script(Mode::Discover, &["DiscordNative.a".into()]);
        assert!(s.contains(r#"{"absent":["DiscordNative.a"],"mode":"discover"}"#));
        assert!(!s.contains(CONFIG_SLOT));
    }

    #[test]
    fn fzstd_only_in_handler_mode() {
        assert!(
            SCRIPT.contains(FZSTD_SLOT),
            "fzstd placeholder missing from JS"
        );
        let discover = script(Mode::Discover, &[]);
        assert!(discover.contains(FZSTD_SLOT));
        assert!(!discover.contains("_e.Decompress=I"));
        let on = script(Mode::On, &[]);
        assert!(!on.contains(FZSTD_SLOT));
        assert!(on.contains("_e.Decompress=I"));
        assert!(on.contains(r#""system":{"arch":"#));
        assert!(!discover.contains(r#""system""#));
    }
}
