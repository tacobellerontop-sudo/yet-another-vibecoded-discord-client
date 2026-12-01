//! Tiny append-only log file for diagnosing Litecord itself (navigation
//! decisions and similar). It never records page content, messages or tokens:
//! only URLs the app decides to open, block or hand to the browser.
//!
//! Enabled with `LITECORD_LOG=1`, and always on in debug builds and the
//! `devtools` build. The file is `litecord.log` in the app's log folder:
//! - Windows: `%LOCALAPPDATA%\<identifier>\logs\litecord.log`
//! - Linux:   `~/.local/share/<identifier>/logs/litecord.log`

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Manager, Runtime};

static LOG_FILE: OnceLock<Option<Mutex<PathBuf>>> = OnceLock::new();

fn enabled_by_env() -> bool {
    cfg!(any(debug_assertions, feature = "devtools"))
        || std::env::var("LITECORD_LOG").as_deref() == Ok("1")
}

/// Pick the log file location. Call once from `setup()`.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let path = if enabled_by_env() {
        app.path().app_log_dir().ok().and_then(|dir| {
            std::fs::create_dir_all(&dir).ok()?;
            Some(dir.join("litecord.log"))
        })
    } else {
        None
    };
    if let Some(p) = &path {
        eprintln!("[litecord] logging to {}", p.display());
    }
    let _ = LOG_FILE.set(path.map(Mutex::new));
}

/// Append one line to the log (and stderr). No-op when logging is off.
pub fn write(line: &str) {
    let Some(Some(path)) = LOG_FILE.get() else {
        return;
    };
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("{secs} {line}");
    eprintln!("[litecord] {line}");
    if let Ok(path) = path.lock() {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&*path) {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// `applog!("format {}", args)`: shorthand for [`write`].
#[macro_export]
macro_rules! applog {
    ($($arg:tt)*) => {
        $crate::applog::write(&format!($($arg)*))
    };
}
