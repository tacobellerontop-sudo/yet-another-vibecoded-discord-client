//! Invite server plugin (opt-in): lets discord.com pages in your normal
//! browser hand invites and channel links to Litecord, the way they do with
//! the official desktop app.
//!
//! Discord's web pages look for a desktop client by opening a WebSocket to
//! `ws://127.0.0.1:6463` … `6472` (Discord's local RPC). When one answers,
//! the invite page sends `INVITE_BROWSER` and shows "Open in app" behaviour
//! instead of "Download App". This plugin answers on one of those ports and
//! understands only the commands that open a page:
//!
//! - `INVITE_BROWSER { code }`            -> `https://discord.com/invite/CODE`
//! - `GUILD_TEMPLATE_BROWSER { code }`    -> `https://discord.com/template/CODE`
//! - `DEEP_LINK { type: "CHANNEL", … }`   -> `https://discord.com/channels/G/C[/M]`
//!
//! Everything else gets an error reply. It is the same protocol the
//! open-source arRPC project (MIT) implements for Vesktop; no Discord code is
//! used.
//!
//! Living alongside the official app: Litecord takes the **highest** free
//! port (6472 down to 6463) and the official app takes the lowest, and
//! browser pages try 6463 first. So with both running, the official app keeps
//! answering, whichever started first, and nothing fails to start.
//!
//! Safety: it listens on 127.0.0.1 only, accepts WebSocket connections only
//! from `https://discord.com` (and ptb/canary) pages, never touches the
//! Discord session, and only ever opens `https://discord.com` pages. The
//! Litecord window itself is kept from connecting (see [`GUARD_SCRIPT`]),
//! so invites opened inside Litecord keep working normally.

use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{http, Message};
use url::Url;

use crate::{applog, tray, MAIN_LABEL};

/// Discord's local RPC port range.
pub const PORTS: std::ops::RangeInclusive<u16> = 6463..=6472;

const MAX_CONNECTIONS: usize = 8;
static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);

/// Injected into Litecord's own window: makes its WebSocket probes of the
/// RPC ports fail as if nothing were listening, so Discord inside Litecord
/// behaves exactly as without the plugin (no loop back to ourselves).
pub const GUARD_SCRIPT: &str = r#"(() => {
  const Orig = window.WebSocket;
  if (!Orig || Orig.__litecordGuard) return;
  const rpc = /^wss?:\/\/(127\.0\.0\.1|localhost|\[::1\]):64(6[3-9]|7[0-2])(\/|\?|$)/i;
  const Guarded = new Proxy(Orig, {
    construct(target, args) {
      const url = String(args[0]);
      return Reflect.construct(target, rpc.test(url) ? ["ws://127.0.0.1:1/"] : args);
    },
  });
  Object.defineProperty(Guarded, "__litecordGuard", { value: true });
  window.WebSocket = Guarded;
})();"#;

/// Pages allowed to talk to the server.
fn origin_allowed(origin: &str) -> bool {
    matches!(
        origin,
        "https://discord.com" | "https://ptb.discord.com" | "https://canary.discord.com"
    )
}

/// Invite and template codes: letters, digits and dashes.
fn valid_code(code: &str) -> bool {
    (1..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn valid_id(id: &str) -> bool {
    (1..=25).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The first message a client receives. The user is a placeholder: the
/// server has no account and never reads the real one.
pub fn ready_payload() -> Value {
    json!({
        "cmd": "DISPATCH",
        "evt": "READY",
        "nonce": null,
        "data": {
            "v": 1,
            "config": {
                "cdn_host": "cdn.discordapp.com",
                "api_endpoint": "//discord.com/api",
                "environment": "production"
            },
            "user": {
                "id": "0",
                "username": "litecord",
                "discriminator": "0",
                "global_name": "Litecord",
                "avatar": null,
                "bot": false,
                "flags": 0,
                "premium_type": 0
            }
        }
    })
}

fn error_reply(cmd: &Value, nonce: &Value, message: &str) -> Value {
    json!({
        "cmd": cmd,
        "evt": "ERROR",
        "nonce": nonce,
        "data": { "code": 4000, "message": message }
    })
}

/// Handle one client message: the reply to send and the page to open.
pub fn handle(text: &str) -> (Value, Option<Url>) {
    let msg: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => {
            return (
                error_reply(&Value::Null, &Value::Null, "Invalid payload"),
                None,
            )
        }
    };
    let cmd = msg.get("cmd").cloned().unwrap_or(Value::Null);
    let nonce = msg.get("nonce").cloned().unwrap_or(Value::Null);
    let args = msg.get("args").cloned().unwrap_or(Value::Null);
    let base = Url::parse("https://discord.com").expect("valid base");

    match cmd.as_str().unwrap_or("") {
        name @ ("INVITE_BROWSER" | "GUILD_TEMPLATE_BROWSER") => {
            let code = args.get("code").and_then(Value::as_str).unwrap_or("");
            if !valid_code(code) {
                return (error_reply(&cmd, &nonce, "Invalid code"), None);
            }
            let kind = if name == "INVITE_BROWSER" {
                "invite"
            } else {
                "template"
            };
            let url = base.join(&format!("/{kind}/{code}")).ok();
            (
                json!({ "cmd": cmd, "evt": null, "nonce": nonce, "data": { "code": code } }),
                url,
            )
        }
        "DEEP_LINK" => {
            let params = args.get("params").cloned().unwrap_or(Value::Null);
            let get = |k: &str| params.get(k).and_then(Value::as_str);
            if args.get("type").and_then(Value::as_str) != Some("CHANNEL") {
                return (error_reply(&cmd, &nonce, "Unsupported deep link"), None);
            }
            let guild = get("guildId").filter(|g| valid_id(g)).unwrap_or("@me");
            let Some(channel) = get("channelId").filter(|c| valid_id(c)) else {
                return (error_reply(&cmd, &nonce, "Invalid channel"), None);
            };
            let mut path = format!("/channels/{guild}/{channel}");
            if let Some(m) = get("messageId").filter(|m| valid_id(m)) {
                path.push('/');
                path.push_str(m);
            }
            (
                json!({ "cmd": cmd, "evt": null, "nonce": nonce, "data": null }),
                base.join(&path).ok(),
            )
        }
        _ => (error_reply(&cmd, &nonce, "Not supported by Litecord"), None),
    }
}

/// Bind the highest free port in [`PORTS`] on 127.0.0.1.
fn bind() -> Option<TcpListener> {
    PORTS
        .rev()
        .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
}

fn open(app: &AppHandle, url: Url) {
    // Already showing it (e.g. a repeated request): just bring the window up.
    let same = app
        .get_webview_window(MAIN_LABEL)
        .and_then(|w| w.url().ok())
        .is_some_and(|cur| cur.path() == url.path());
    if same {
        tray::show_main(app);
    } else {
        crate::open_link_in_window(app, url);
    }
}

// tungstenite's handshake callback type fixes the error type.
#[allow(clippy::result_large_err)]
fn session(stream: TcpStream, on_open: impl Fn(Url)) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let origin = req
            .headers()
            .get(http::header::ORIGIN)
            .and_then(|o| o.to_str().ok())
            .unwrap_or("");
        let query = req.uri().query().unwrap_or("");
        let json_encoding = !query.contains("encoding=") || query.contains("encoding=json");
        if origin_allowed(origin) && json_encoding {
            Ok(resp)
        } else {
            let mut deny = ErrorResponse::new(Some("Forbidden".into()));
            *deny.status_mut() = http::StatusCode::FORBIDDEN;
            Err(deny)
        }
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(64 << 10))
        .max_frame_size(Some(64 << 10));
    let Ok(mut ws) = tungstenite::accept_hdr_with_config(stream, check, Some(config)) else {
        return;
    };
    if ws.send(Message::text(ready_payload().to_string())).is_err() {
        return;
    }
    while let Ok(msg) = ws.read() {
        match msg {
            Message::Text(text) => {
                let (reply, url) = handle(text.as_str());
                if let Some(url) = url {
                    on_open(url);
                }
                if ws.send(Message::text(reply.to_string())).is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
}

fn start(app: AppHandle) {
    let Some(listener) = bind() else {
        applog!("invite server: ports 6463-6472 are all in use; not started");
        return;
    };
    if let Ok(addr) = listener.local_addr() {
        applog!("invite server: listening on {addr}");
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if CONNECTIONS.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let app = app.clone();
            std::thread::spawn(move || {
                session(stream, |url| {
                    applog!("invite server: opening {url}");
                    open(&app, url);
                });
                CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
}

/// The plugin. Register it before the main window is built so the guard
/// script reaches that window.
pub fn init() -> TauriPlugin<Wry> {
    Builder::new("litecord-invite-server")
        .js_init_script(GUARD_SCRIPT.to_string())
        .setup(|app, _api| {
            start(app.clone());
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(msg: Value) -> Option<String> {
        handle(&msg.to_string()).1.map(|u| u.to_string())
    }

    #[test]
    fn invite_and_template() {
        let (reply, url) =
            handle(r#"{"cmd":"INVITE_BROWSER","args":{"code":"abc-D9"},"nonce":"n1"}"#);
        assert_eq!(url.unwrap().as_str(), "https://discord.com/invite/abc-D9");
        assert_eq!(reply["nonce"], "n1");
        assert_eq!(reply["data"]["code"], "abc-D9");
        assert!(reply["evt"].is_null());
        assert_eq!(
            opened(json!({"cmd":"GUILD_TEMPLATE_BROWSER","args":{"code":"T1"}})),
            Some("https://discord.com/template/T1".into())
        );
    }

    #[test]
    fn deep_links() {
        assert_eq!(
            opened(
                json!({"cmd":"DEEP_LINK","args":{"type":"CHANNEL","params":{"guildId":"1","channelId":"2","messageId":"3"}}})
            ),
            Some("https://discord.com/channels/1/2/3".into())
        );
        assert_eq!(
            opened(json!({"cmd":"DEEP_LINK","args":{"type":"CHANNEL","params":{"channelId":"2"}}})),
            Some("https://discord.com/channels/@me/2".into())
        );
        assert_eq!(
            opened(json!({"cmd":"DEEP_LINK","args":{"type":"USER_SETTINGS"}})),
            None
        );
    }

    #[test]
    fn rejects_bad_input() {
        for code in ["", "../x", "a/b", "a?b", "%2e%2e", &"a".repeat(65)] {
            let (reply, url) =
                handle(&json!({"cmd":"INVITE_BROWSER","args":{"code":code}}).to_string());
            assert!(url.is_none(), "{code}");
            assert_eq!(reply["evt"], "ERROR");
        }
        assert_eq!(
            opened(
                json!({"cmd":"DEEP_LINK","args":{"type":"CHANNEL","params":{"guildId":"1","channelId":"../x"}}})
            ),
            None
        );
        let (reply, url) = handle(r#"{"cmd":"SET_ACTIVITY","args":{},"nonce":"z"}"#);
        assert!(url.is_none());
        assert_eq!(reply["evt"], "ERROR");
        assert_eq!(reply["nonce"], "z");
        assert_eq!(handle("not json").0["evt"], "ERROR");
    }

    fn run_session(origin: &str) -> Result<(Value, Value, Option<Url>), String> {
        use std::sync::mpsc;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            session(stream, move |u| tx.send(u).unwrap());
        });
        let req = http::Request::builder()
            .uri(format!("ws://127.0.0.1:{port}/?v=1&encoding=json"))
            .header("Host", format!("127.0.0.1:{port}"))
            .header("Origin", origin)
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header(
                "Sec-WebSocket-Key",
                tungstenite::handshake::client::generate_key(),
            )
            .body(())
            .unwrap();
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut ws, _) = tungstenite::client(req, stream).map_err(|e| e.to_string())?;
        let ready: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        ws.send(Message::text(
            r#"{"cmd":"INVITE_BROWSER","args":{"code":"xyz"},"nonce":"7"}"#,
        ))
        .unwrap();
        let reply: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        Ok((ready, reply, rx.recv_timeout(Duration::from_secs(5)).ok()))
    }

    #[test]
    fn websocket_session() {
        let (ready, reply, url) = run_session("https://discord.com").unwrap();
        assert_eq!(ready["evt"], "READY");
        assert_eq!(reply["nonce"], "7");
        assert_eq!(url.unwrap().as_str(), "https://discord.com/invite/xyz");
        assert!(run_session("https://evil.example").is_err());
    }

    #[test]
    fn origins() {
        assert!(origin_allowed("https://discord.com"));
        assert!(origin_allowed("https://canary.discord.com"));
        for o in [
            "",
            "null",
            "http://discord.com",
            "https://evil.example",
            "https://discord.com.evil.example",
        ] {
            assert!(!origin_allowed(o), "{o}");
        }
    }
}
