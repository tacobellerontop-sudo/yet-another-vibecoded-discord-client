//! Global push-to-talk.
//!
//! In browser mode Discord only sees your push-to-talk key while its window
//! is focused. Litecord registers the key as a global shortcut and forwards
//! presses and releases to the page as keyboard events, so the keybind you
//! set in Discord (User Settings → Voice & Video → Push to Talk) works from
//! any app. Only that one key is forwarded, and only when you press it.

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutEvent, ShortcutState,
};

use crate::{applog, MAIN_LABEL};

/// DOM `key` value and legacy `keyCode` for a physical key.
fn dom_key(code: Code) -> (String, u32) {
    let name = code.to_string();
    if let Some(letter) = name.strip_prefix("Key") {
        let c = letter.chars().next().unwrap_or('a');
        return (
            c.to_ascii_lowercase().to_string(),
            c.to_ascii_uppercase() as u32,
        );
    }
    if let Some(d) = name.strip_prefix("Digit") {
        let c = d.chars().next().unwrap_or('0');
        return (c.to_string(), c as u32);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return (name.clone(), 111 + n);
        }
    }
    let (key, kc) = match code {
        Code::Space => (" ", 32),
        Code::Backquote => ("`", 192),
        Code::Minus => ("-", 189),
        Code::Equal => ("=", 187),
        Code::BracketLeft => ("[", 219),
        Code::BracketRight => ("]", 221),
        Code::Backslash => ("\\", 220),
        Code::Semicolon => (";", 186),
        Code::Quote => ("'", 222),
        Code::Comma => (",", 188),
        Code::Period => (".", 190),
        Code::Slash => ("/", 191),
        Code::CapsLock => ("CapsLock", 20),
        Code::Pause => ("Pause", 19),
        Code::ScrollLock => ("ScrollLock", 145),
        Code::Insert => ("Insert", 45),
        Code::Home => ("Home", 36),
        Code::End => ("End", 35),
        Code::PageUp => ("PageUp", 33),
        Code::PageDown => ("PageDown", 34),
        Code::Tab => ("Tab", 9),
        Code::Escape => ("Escape", 27),
        _ => return (name, 0),
    };
    (key.to_string(), kc)
}

const MODS: [(Modifiers, &str, &str, u32); 4] = [
    (Modifiers::CONTROL, "Control", "ControlLeft", 17),
    (Modifiers::SHIFT, "Shift", "ShiftLeft", 16),
    (Modifiers::ALT, "Alt", "AltLeft", 18),
    (Modifiers::SUPER, "Meta", "MetaLeft", 91),
];

fn event_js(kind: &str, key: &str, code: &str, key_code: u32, mods: Modifiers) -> String {
    let init = serde_json::json!({
        "key": key,
        "code": code,
        "ctrlKey": mods.contains(Modifiers::CONTROL),
        "shiftKey": mods.contains(Modifiers::SHIFT),
        "altKey": mods.contains(Modifiers::ALT),
        "metaKey": mods.contains(Modifiers::SUPER),
        "bubbles": true,
        "cancelable": true,
        "composed": true,
    });
    format!(
        "(()=>{{const e=new KeyboardEvent({kind:?},{init});\
Object.defineProperty(e,'keyCode',{{get:()=>{key_code}}});\
Object.defineProperty(e,'which',{{get:()=>{key_code}}});\
(document.activeElement||document.body||document).dispatchEvent(e);}})();"
    )
}

/// JavaScript that replays the shortcut as keydown (press) or keyup (release).
pub fn script_for(shortcut: &Shortcut, pressed: bool) -> String {
    let (key, key_code) = dom_key(shortcut.key);
    let code = shortcut.key.to_string();
    let mods = shortcut.mods;
    let mut parts = Vec::new();
    if pressed {
        let mut held = Modifiers::empty();
        for (m, k, c, kc) in MODS {
            if mods.contains(m) {
                held |= m;
                parts.push(event_js("keydown", k, c, kc, held));
            }
        }
        parts.push(event_js("keydown", &key, &code, key_code, mods));
    } else {
        parts.push(event_js("keyup", &key, &code, key_code, mods));
        let mut held = mods;
        for (m, k, c, kc) in MODS.iter().rev() {
            if mods.contains(*m) {
                held.remove(*m);
                parts.push(event_js("keyup", k, c, *kc, held));
            }
        }
    }
    parts.join("")
}

/// Register the global push-to-talk shortcut. Errors are logged, not fatal.
pub fn register<R: Runtime>(app: &AppHandle<R>, accelerator: &str) {
    let shortcut: Shortcut = match accelerator.parse() {
        Ok(s) => s,
        Err(e) => {
            applog!("push-to-talk: invalid shortcut {accelerator:?}: {e}");
            return;
        }
    };
    let result =
        app.global_shortcut()
            .on_shortcut(shortcut, move |app, sc, event: ShortcutEvent| {
                let pressed = event.state == ShortcutState::Pressed;
                if let Some(w) = app.get_webview_window(MAIN_LABEL) {
                    let _ = w.eval(script_for(sc, pressed));
                }
            });
    match result {
        Ok(()) => applog!("push-to-talk: listening on {accelerator}"),
        Err(e) => applog!("push-to-talk: could not register {accelerator}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_keys() {
        assert_eq!(dom_key(Code::F13), ("F13".into(), 124));
        assert_eq!(dom_key(Code::KeyV), ("v".into(), 86));
        assert_eq!(dom_key(Code::Digit5), ("5".into(), 53));
        assert_eq!(dom_key(Code::Backquote), ("`".into(), 192));
    }

    #[test]
    fn combo_presses_modifiers_first_and_releases_them_last() {
        let sc: Shortcut = "Ctrl+Shift+KeyM".parse().unwrap();
        let down = script_for(&sc, true);
        assert!(down.find("ControlLeft").unwrap() < down.find("KeyM").unwrap());
        let up = script_for(&sc, false);
        assert!(up.find("KeyM").unwrap() < up.find("ControlLeft").unwrap());
        assert!(up.starts_with("(()=>{const e=new KeyboardEvent(\"keyup\""));
    }
}
