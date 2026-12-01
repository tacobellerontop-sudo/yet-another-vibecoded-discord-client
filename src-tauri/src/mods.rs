//! Client mods: scripts and styles the user puts in Litecord's mods folder.
//!
//! Off unless `"mods": { "enabled": true }` is set in `settings.json` (the
//! tray's *Mods* menu does that), or `LITECORD_MODS=1` is given for one run.
//! `LITECORD_MODS=0` or `--no-mods` turns them off for one run (safe mode).
//!
//! When on, and only then:
//! - every `.js` and `.css` file at the top of the mods folder is injected
//!   into the main window on `https://discord.com` pages, in file-name order,
//!   before Discord's own scripts run (the "early" load that Vencord's
//!   userscript and Corrode expect);
//! - userscripts (`*.user.js`, or a `// ==UserScript==` header) get a small
//!   `GM_xmlhttpRequest` / `unsafeWindow` / `GM_addStyle` / `GM_info` layer,
//!   which is what Vencord's `Vencord.user.js` build needs;
//! - `window.CorrodeNative` is defined with storage, `fetchText` and
//!   `relaunch` (Corrode's injector contract, API version 1);
//! - four IPC commands are granted to discord.com in the main window:
//!   `mods_fetch`, `mods_storage_set`, `mods_storage_delete`, `mods_relaunch`.
//!
//! Litecord's own code never reads messages or tokens. `mods_fetch` refuses
//! Discord's own servers, so account traffic can't be routed through it; mods
//! talk to Discord through the page, like the web app itself.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::ipc::CapabilityBuilder;
use tauri::{AppHandle, Manager, Runtime};
use url::Url;

use crate::{applog, MAIN_LABEL};

const BRIDGE: &str = include_str!("../../mods/bridge.js");
const CONFIG_SLOT: &str = "/*LITECORD_MODS_CONFIG*/ null";

/// Skip anything bigger: a mod folder is not a place for videos.
const MAX_MOD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_MODS: usize = 64;
const MAX_FETCH_BYTES: u64 = 50 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const MAX_STORAGE_VALUE: usize = 16 * 1024 * 1024;

const README: &str = "\
Litecord mods folder
====================

Every .js and .css file in this folder is loaded into Discord when mods are
turned on (tray icon > Mods > Load mods), in file-name order. Restart
Litecord after adding, removing or changing a file.

- Corrode: tray > Mods > Install or update Corrode (corrode.min.js).
- Vencord: tray > Mods > Install or update Vencord (Vencord.user.js, the
  userscript build). Do not use Vencord's desktop installer for Litecord.
- Userscripts (.user.js) get GM_xmlhttpRequest, GM_addStyle, GM_info and
  unsafeWindow. Other GM_ functions are not provided.
- BetterDiscord themes (.theme.css) load as plain CSS. BetterDiscord
  plugins (.plugin.js) are skipped: they need BetterDiscord's Electron
  runtime (Node's fs, vm and so on), which a webview doesn't have.

To switch one off, rename it (for example add .off to the end).
To start once without any mods, set LITECORD_MODS=0 or use
\"Litecord (no mods).bat\" on Windows.

Client mods are against Discord's Terms of Service and run with full access
to your account. Only use mods you trust.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Plain JS, run as-is in the page (e.g. `corrode.min.js`).
    Script,
    /// Greasemonkey-style userscript, run with the GM layer.
    UserScript,
    Style,
}

#[derive(Debug, Clone)]
pub struct ModFile {
    pub name: String,
    pub kind: Kind,
    pub source: String,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether mods were loaded in this run (for the tray menu).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// What the user asked for, from the command line, `LITECORD_MODS`, or settings.
pub fn enabled_from(args: &[String], env: Option<&str>, setting: bool) -> bool {
    if args.iter().skip(1).any(|a| a == "--no-mods") {
        return false;
    }
    match env.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false") => false,
        Some("1" | "on" | "true") => true,
        _ => setting,
    }
}

pub fn enabled(setting: bool) -> bool {
    let args: Vec<String> = std::env::args().collect();
    enabled_from(
        &args,
        std::env::var("LITECORD_MODS").ok().as_deref(),
        setting,
    )
}

/// `<config dir>/mods`, next to `settings.json`.
pub fn folder<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("mods"))
}

/// Create the mods folder with its README if it isn't there yet.
pub fn ensure_folder<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    let dir = folder(app)?;
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let readme = dir.join("README.txt");
    if !readme.exists() {
        let _ = std::fs::write(&readme, README);
    }
    Some(dir)
}

/// How a file in the mods folder is loaded, or why it is skipped.
pub fn classify(name: &str, source: &str) -> Result<Kind, &'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with('.') {
        return Err("hidden file");
    }
    if lower.ends_with(".plugin.js") {
        return Err("BetterDiscord plugins need BetterDiscord's Electron runtime");
    }
    if lower.ends_with(".css") {
        return Ok(Kind::Style);
    }
    if lower.ends_with(".js") {
        let head = source.trim_start_matches('\u{feff}').trim_start();
        if lower.ends_with(".user.js") || head.starts_with("// ==UserScript==") {
            return Ok(Kind::UserScript);
        }
        return Ok(Kind::Script);
    }
    Err("not a .js or .css file")
}

/// Read the mods folder: loadable files in name order.
pub fn scan(dir: &Path) -> Vec<ModFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect();
    files.sort_by_key(|(name, _)| name.to_lowercase());

    let mut mods = Vec::new();
    for (name, path) in files {
        if name.eq_ignore_ascii_case("README.txt") {
            continue;
        }
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_MOD_BYTES {
            applog!("mods: skipped {name}: larger than 32 MB");
            continue;
        }
        let source = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                applog!("mods: skipped {name}: {e}");
                continue;
            }
        };
        match classify(&name, &source) {
            Ok(kind) => {
                if mods.len() >= MAX_MODS {
                    applog!("mods: skipped {name}: more than {MAX_MODS} mods");
                    continue;
                }
                applog!("mods: loading {name} ({kind:?}, {size} bytes)");
                mods.push(ModFile { name, kind, source });
            }
            Err(why) => applog!("mods: skipped {name}: {why}"),
        }
    }
    mods
}

/// Runs `body` only on https://discord.com pages.
fn on_discord(body: &str) -> String {
    format!(
        "(() => {{\n\
         const h = location.hostname;\n\
         if (location.protocol !== \"https:\" || (h !== \"discord.com\" && !h.endsWith(\".discord.com\"))) return;\n\
         {body}\n\
         }})();"
    )
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).expect("strings serialize")
}

/// A `// @key value` line from a userscript header.
fn userscript_meta(source: &str, key: &str) -> Option<String> {
    let head = source.split("// ==/UserScript==").next()?;
    head.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("//")?.trim_start();
        let rest = rest.strip_prefix('@')?;
        let (k, v) = rest.split_once(char::is_whitespace)?;
        (k == key).then(|| v.trim().to_string())
    })
}

/// The init script for one mod.
pub fn script_for(m: &ModFile) -> String {
    let label = js_string(&m.name);
    match m.kind {
        // Plain scripts run unchanged at the top level, inside an `if` block,
        // so `var` globals they declare (Vencord's browser build declares
        // `var Vencord`) stay global. The guard stops them on other hosts.
        Kind::Script => format!(
            "if (location.protocol === \"https:\" && (location.hostname === \"discord.com\" || location.hostname.endsWith(\".discord.com\"))) {{\n\
             window.__litecordMods?.started({label});\n\
             {source}\n\
             }}\n//# sourceURL=litecord-mods/{name}",
            source = m.source,
            name = m.name,
        ),
        Kind::UserScript => {
            let info = serde_json::json!({
                "name": userscript_meta(&m.source, "name").unwrap_or_else(|| m.name.clone()),
                "version": userscript_meta(&m.source, "version").unwrap_or_default(),
                "file": m.name,
            });
            on_discord(&format!(
                "const gm = window.__litecordMods?.gm({info});\n\
                 if (!gm) return;\n\
                 window.__litecordMods.started({label});\n\
                 (function (unsafeWindow, GM_xmlhttpRequest, GM_addStyle, GM_info, GM) {{\n\
                 {source}\n\
                 }}).call(window, window, gm.GM_xmlhttpRequest, gm.GM_addStyle, gm.GM_info, gm.GM);\n\
                 //# sourceURL=litecord-mods/{name}",
                source = m.source,
                name = m.name,
            ))
        }
        Kind::Style => on_discord(&format!(
            "window.__litecordMods?.addStyle({label}, {css});",
            css = js_string(&m.source)
        )),
    }
}

/// The bridge script: GM layer, `window.CorrodeNative`, style helper.
pub fn bridge_script(
    version: &str,
    storage: &BTreeMap<String, String>,
    names: &[String],
) -> String {
    let config = serde_json::json!({
        "version": version,
        "storage": storage,
        "mods": names,
    });
    BRIDGE.replacen(CONFIG_SLOT, &config.to_string(), 1)
}

// ---------------------------------------------------------------------------
// Storage for CorrodeNative.storage: a JSON file of string keys and values.

/// Writes go to memory at once and to disk shortly after, on a background
/// thread, so a mod that saves often doesn't stall the window.
struct Storage {
    path: Option<PathBuf>,
    map: Arc<Mutex<BTreeMap<String, String>>>,
    dirty: mpsc::Sender<()>,
}

fn storage_path<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("mod-storage.json"))
}

fn read_storage(path: Option<&Path>) -> BTreeMap<String, String> {
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

impl Storage {
    fn new(path: Option<PathBuf>, snapshot: BTreeMap<String, String>) -> Self {
        let map = Arc::new(Mutex::new(snapshot));
        let (dirty, rx) = mpsc::channel::<()>();
        let (writer_map, writer_path) = (map.clone(), path.clone());
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                // Collect a burst of writes into one save.
                std::thread::sleep(Duration::from_millis(300));
                while rx.try_recv().is_ok() {}
                let copy = writer_map.lock().unwrap_or_else(|e| e.into_inner()).clone();
                save_map(writer_path.as_deref(), &copy);
            }
        });
        Self { path, map, dirty }
    }

    fn changed(&self) {
        let _ = self.dirty.send(());
    }

    /// Save now (before a restart).
    fn flush(&self) {
        let copy = self.map.lock().unwrap_or_else(|e| e.into_inner()).clone();
        save_map(self.path.as_deref(), &copy);
    }
}

fn save_map(path: Option<&Path>, map: &BTreeMap<String, String>) {
    let Some(path) = path else { return };
    let Ok(json) = serde_json::to_string(map) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        if let Err(e) = std::fs::rename(&tmp, path) {
            applog!("mods: could not save storage: {e}");
        }
    }
}

/// Load mods, grant the mod commands, and return the init scripts in order.
pub fn enable<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<String>> {
    let Some(dir) = ensure_folder(app) else {
        applog!("mods: no mods folder available");
        return Ok(Vec::new());
    };
    applog!("mods: on, folder {}", dir.display());
    let mods = scan(&dir);

    app.add_capability(
        CapabilityBuilder::new("litecord-mods")
            .remote("https://discord.com".into())
            .remote("https://*.discord.com".into())
            .local(false)
            .window(MAIN_LABEL)
            .permission("allow-mods-fetch")
            .permission("allow-mods-storage-set")
            .permission("allow-mods-storage-delete")
            .permission("allow-mods-relaunch"),
    )?;

    let path = storage_path(app);
    let snapshot = read_storage(path.as_deref());
    let names: Vec<String> = mods.iter().map(|m| m.name.clone()).collect();
    let mut scripts = vec![on_discord(&bridge_script(
        &app.package_info().version.to_string(),
        &snapshot,
        &names,
    ))];
    scripts.extend(mods.iter().map(script_for));
    app.manage(Storage::new(path, snapshot));
    Ok(scripts)
}

#[tauri::command]
pub fn mods_storage_set<R: Runtime>(app: AppHandle<R>, key: String, value: String) {
    let Some(s) = app.try_state::<Storage>() else {
        return;
    };
    if key.len() > 1024 || value.len() > MAX_STORAGE_VALUE {
        return;
    }
    let mut map = s.map.lock().unwrap_or_else(|e| e.into_inner());
    if map.get(&key) == Some(&value) {
        return;
    }
    map.insert(key, value);
    s.changed();
}

#[tauri::command]
pub fn mods_storage_delete<R: Runtime>(app: AppHandle<R>, key: String) {
    let Some(s) = app.try_state::<Storage>() else {
        return;
    };
    let mut map = s.map.lock().unwrap_or_else(|e| e.into_inner());
    if map.remove(&key).is_some() {
        s.changed();
    }
}

/// Restart Litecord, so changed mod files and settings take effect.
#[tauri::command]
pub fn mods_relaunch<R: Runtime>(app: AppHandle<R>) {
    if let Some(s) = app.try_state::<Storage>() {
        applog!("mods: relaunch requested by a mod");
        s.flush();
        app.request_restart();
    }
}

// ---------------------------------------------------------------------------
// Fetch without CORS, for GM_xmlhttpRequest and CorrodeNative.fetchText.

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchRequest {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// Base64.
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchResponse {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    final_url: String,
    /// Base64.
    body: String,
}

/// Discord's own servers. Mods reach those through the page, never through
/// Litecord, so no account request passes through Litecord's code.
pub fn is_discord_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    [
        "discord.com",
        "discordapp.com",
        "discord.gg",
        "discord.media",
    ]
    .iter()
    .any(|d| host == *d || host.ends_with(&format!(".{d}")))
        && host != "cdn.discordapp.com"
}

/// Only plain web URLs to hosts other than Discord's.
pub fn check_url(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!(
            "only http and https URLs are allowed, not {}",
            url.scheme()
        ));
    }
    let host = url.host_str().unwrap_or_default();
    if is_discord_host(host) {
        return Err(format!(
            "{host} is Discord's own server; use the page's fetch for it"
        ));
    }
    Ok(())
}

/// HTTP client. Certificates are checked against the operating system's
/// trust store, so HTTPS-scanning antivirus and company proxies work like in
/// the browser. `follow` lets ureq follow redirects itself and treats HTTP
/// errors as errors (downloads); otherwise the caller sees every response.
fn agent(timeout: Duration, follow: bool) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    let mut cfg = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(timeout));
    if !follow {
        cfg = cfg.http_status_as_error(false).max_redirects(0);
    }
    cfg.build().into()
}

fn do_fetch(req: FetchRequest) -> Result<FetchResponse, String> {
    let method = req.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let method = ureq::http::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let body = match req.body {
        Some(b) if !b.is_empty() => Some(
            base64::engine::general_purpose::STANDARD
                .decode(b)
                .map_err(|e| e.to_string())?,
        ),
        _ => None,
    };
    let timeout = req
        .timeout_ms
        .filter(|&ms| ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(60))
        .min(Duration::from_secs(300));
    let agent = agent(timeout, false);

    let mut url = Url::parse(&req.url).map_err(|e| e.to_string())?;
    let mut method = method;
    let mut body = body;
    for _ in 0..=MAX_REDIRECTS {
        check_url(&url)?;
        let mut builder = ureq::http::Request::builder()
            .method(method.clone())
            .uri(url.as_str());
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let resp = match &body {
            Some(b) => agent.run(builder.body(b.clone()).map_err(|e| e.to_string())?),
            None => agent.run(builder.body(()).map_err(|e| e.to_string())?),
        }
        .map_err(|e| e.to_string())?;

        let status = resp.status();
        if status.is_redirection() {
            if let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) {
                url = url.join(loc).map_err(|e| e.to_string())?;
                if status != ureq::http::StatusCode::TEMPORARY_REDIRECT
                    && status != ureq::http::StatusCode::PERMANENT_REDIRECT
                {
                    method = ureq::http::Method::GET;
                    body = None;
                }
                continue;
            }
        }

        let headers = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let status_text = status.canonical_reason().unwrap_or("").to_string();
        let mut bytes = Vec::new();
        resp.into_body()
            .into_reader()
            .take(MAX_FETCH_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_FETCH_BYTES {
            return Err("response is larger than 50 MB".into());
        }
        return Ok(FetchResponse {
            status: status.as_u16(),
            status_text,
            headers,
            final_url: url.to_string(),
            body: base64::engine::general_purpose::STANDARD.encode(bytes),
        });
    }
    Err("too many redirects".into())
}

#[tauri::command]
pub async fn mods_fetch<R: Runtime>(
    app: AppHandle<R>,
    request: FetchRequest,
) -> Result<FetchResponse, String> {
    if app.try_state::<Storage>().is_none() {
        return Err("mods are off".into());
    }
    tauri::async_runtime::spawn_blocking(move || do_fetch(request))
        .await
        .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Installing known mods from the tray.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    Corrode,
    Vencord,
}

impl Known {
    pub fn label(self) -> &'static str {
        match self {
            Known::Corrode => "Corrode",
            Known::Vencord => "Vencord",
        }
    }
}

const CORRODE_RELEASE: &str =
    "https://github.com/tacobellerontop-sudo/corrode/releases/download/latest-main/";
/// Vencord's web userscript build, the one its README offers for browsers.
const VENCORD_USERSCRIPT: &str =
    "https://github.com/Vendicated/Vencord/releases/download/devbuild/Vencord.user.js";

fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = agent(Duration::from_secs(120), true);
    let mut bytes = Vec::new();
    agent
        .get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_body()
        .into_reader()
        .take(MAX_MOD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() as u64 > MAX_MOD_BYTES {
        return Err(format!("{url}: larger than 32 MB"));
    }
    Ok(bytes)
}

#[derive(Deserialize)]
struct CorrodeManifest {
    main: String,
    #[serde(rename = "injectorApiVersion")]
    injector_api_version: u32,
    files: BTreeMap<String, CorrodeFile>,
}

#[derive(Deserialize)]
struct CorrodeFile {
    sha256: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Download `which` into the mods folder. Returns the file name written.
pub fn install(dir: &Path, which: Known) -> Result<String, String> {
    let (name, bytes) = match which {
        Known::Corrode => {
            let manifest: CorrodeManifest =
                serde_json::from_slice(&download(&format!("{CORRODE_RELEASE}manifest.json"))?)
                    .map_err(|e| format!("Corrode manifest: {e}"))?;
            if manifest.injector_api_version != 1 {
                return Err(format!(
                    "Corrode needs injector API {}, Litecord speaks 1",
                    manifest.injector_api_version
                ));
            }
            if manifest.main.contains(['/', '\\']) || !manifest.main.ends_with(".js") {
                return Err(format!("unexpected Corrode file name {}", manifest.main));
            }
            let expected = manifest
                .files
                .get(&manifest.main)
                .map(|f| f.sha256.to_ascii_lowercase())
                .ok_or("Corrode manifest lists no checksum")?;
            let bytes = download(&format!("{CORRODE_RELEASE}{}", manifest.main))?;
            if sha256_hex(&bytes) != expected {
                return Err("Corrode download doesn't match its checksum".into());
            }
            (manifest.main, bytes)
        }
        Known::Vencord => ("Vencord.user.js".to_string(), download(VENCORD_USERSCRIPT)?),
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{name}.download"));
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
    applog!("mods: installed {name} ({} bytes)", bytes.len());
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn off_unless_asked() {
        assert!(!enabled_from(&args(&["x"]), None, false));
        assert!(enabled_from(&args(&["x"]), None, true));
        assert!(enabled_from(&args(&["x"]), Some("1"), false));
        assert!(!enabled_from(&args(&["x"]), Some("0"), true));
        assert!(!enabled_from(&args(&["x", "--no-mods"]), Some("1"), true));
        assert!(enabled_from(&args(&["x"]), Some("bogus"), true));
    }

    #[test]
    fn classifies_files() {
        assert_eq!(classify("corrode.min.js", "(()=>{})()"), Ok(Kind::Script));
        assert_eq!(classify("Vencord.user.js", ""), Ok(Kind::UserScript));
        assert_eq!(
            classify("thing.js", "\u{feff}\n// ==UserScript==\n"),
            Ok(Kind::UserScript)
        );
        assert_eq!(classify("Midnight.theme.css", ""), Ok(Kind::Style));
        assert!(classify("Foo.plugin.js", "").is_err());
        assert!(classify("corrode.min.js.off", "").is_err());
        assert!(classify(".hidden.js", "").is_err());
    }

    #[test]
    fn scans_in_name_order() {
        let dir = std::env::temp_dir().join(format!("litecord-mods-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, c) in [
            ("b.css", "a{}"),
            ("A.js", "1"),
            ("x.plugin.js", "2"),
            ("README.txt", "hi"),
            ("c.js.off", "3"),
        ] {
            std::fs::write(dir.join(n), c).unwrap();
        }
        let names: Vec<_> = scan(&dir).into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["A.js", "b.css"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn userscript_header() {
        let src = "// ==UserScript==\n// @name            Vencord\n// @version 1.2.3\n// ==/UserScript==\nfoo()";
        assert_eq!(userscript_meta(src, "name").as_deref(), Some("Vencord"));
        assert_eq!(userscript_meta(src, "version").as_deref(), Some("1.2.3"));
        let s = script_for(&ModFile {
            name: "Vencord.user.js".into(),
            kind: Kind::UserScript,
            source: src.into(),
        });
        assert!(s.contains("unsafeWindow, GM_xmlhttpRequest"));
        assert!(s.contains(r#""name":"Vencord""#));
        assert!(s.contains("location.hostname"));
    }

    #[test]
    fn plain_scripts_stay_top_level() {
        let s = script_for(&ModFile {
            name: "browser.js".into(),
            kind: Kind::Script,
            source: "var Vencord = 1;\n</script>".into(),
        });
        assert!(s.starts_with("if (location.protocol"));
        assert!(s.contains("\nvar Vencord = 1;\n</script>\n}"));
    }

    #[test]
    fn bridge_config_is_filled() {
        assert!(BRIDGE.contains(CONFIG_SLOT));
        let mut storage = BTreeMap::new();
        storage.insert("corrode:x".to_string(), "\"</script>\"".to_string());
        let s = bridge_script("0.1.0", &storage, &["a.js".into()]);
        assert!(!s.contains(CONFIG_SLOT));
        assert!(s.contains(r#""mods":["a.js"]"#));
        assert!(s.contains("CorrodeNative"));
    }

    #[test]
    fn refuses_discord_servers() {
        for u in [
            "https://discord.com/api/v9/users/@me",
            "https://canary.discord.com/api",
            "https://discordapp.com/x",
            "https://gateway.discord.gg/",
            "https://DISCORD.COM./api",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(check_url(&Url::parse(u).unwrap()).is_err(), "{u}");
        }
        for u in [
            "https://raw.githubusercontent.com/x/y.css",
            "https://cdn.discordapp.com/attachments/1/2/a.png",
            "https://notdiscord.com/",
        ] {
            assert!(check_url(&Url::parse(u).unwrap()).is_ok(), "{u}");
        }
    }

    #[test]
    fn storage_round_trip() {
        let path =
            std::env::temp_dir().join(format!("litecord-mod-storage-{}.json", std::process::id()));
        let mut map = BTreeMap::new();
        map.insert("corrode:a".to_string(), "{\"x\":1}".to_string());
        let s = Storage::new(Some(path.clone()), map);
        s.map.lock().unwrap().insert("b".into(), "2".into());
        s.flush();
        let back = read_storage(Some(&path));
        assert_eq!(back.get("corrode:a").map(String::as_str), Some("{\"x\":1}"));
        assert_eq!(back.get("b").map(String::as_str), Some("2"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn hex_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Manual end-to-end check, run by hand:
    /// `LITECORD_MODS_E2E=<dir> cargo test -- --ignored install_and_dump`.
    /// Downloads Corrode and Vencord with [`install`] into `<dir>/mods` and
    /// writes the init scripts Litecord would inject to `<dir>/scripts.json`.
    #[test]
    #[ignore]
    fn install_and_dump() {
        let root = PathBuf::from(std::env::var("LITECORD_MODS_E2E").expect("LITECORD_MODS_E2E"));
        let dir = root.join("mods");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(install(&dir, Known::Corrode).unwrap(), "corrode.min.js");
        assert_eq!(install(&dir, Known::Vencord).unwrap(), "Vencord.user.js");
        let mods = scan(&dir);
        let names: Vec<String> = mods.iter().map(|m| m.name.clone()).collect();
        let mut storage = BTreeMap::new();
        storage.insert("corrode:e2e".to_string(), "from-file".to_string());
        let mut scripts = vec![on_discord(&bridge_script("0.0.0-e2e", &storage, &names))];
        scripts.extend(mods.iter().map(script_for));
        std::fs::write(
            root.join("scripts.json"),
            serde_json::to_string(&serde_json::json!({ "names": names, "scripts": scripts }))
                .unwrap(),
        )
        .unwrap();
    }
}
