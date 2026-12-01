# Litecord

A lightweight desktop shell for the Discord web app, built with
[Tauri v2](https://v2.tauri.app/). It opens the official
`https://discord.com/app` in your operating system's own webview instead of
shipping a copy of Chromium, so the download and memory footprint are much
smaller than the official Electron client.

> **Not affiliated with Discord.** Litecord loads the unmodified official web
> app. It does not modify, inject into or automate Discord's messages, tokens
> or account behaviour, and it does not pretend to be the official client.
> Using it is the same, from Discord's point of view, as using discord.com in
> a browser. You are responsible for following
> [Discord's Terms of Service](https://discord.com/terms).

## What it is and isn't

| It is | It isn't |
| --- | --- |
| A native window around discord.com/app | A modded client (no themes, plugins or message hooks) |
| Browser mode: voice/video/screen share use the webview's WebRTC | A reimplementation of Discord's native voice engine |
| Small: Rust + OS webview | A drop-in replacement for every desktop-only feature |

### Status

Development happens in phases:

1. **Core shell + CI** (done): window, persistent login, link handling,
   media permissions, lighter webview settings, size-tuned builds for
   Windows and Linux.
2. **Browser-mode extras** (done): hide "Download app" prompts, tray icon,
   native notifications, unread badge, global push-to-talk.
3. Discover-mode `DiscordNative` shim (`LITECORD_SHIM=discover`) that only
   logs what the web app asks for.
4. Real `DiscordNative` handlers, only where discovery shows they're needed.

## Platform webviews

| OS | Webview | Notes |
| --- | --- | --- |
| Windows 10/11 | Microsoft Edge WebView2 | Preinstalled on Windows 11; the installer downloads it if missing. |
| Linux | WebKitGTK 4.1 | Needs `libwebkit2gtk-4.1`. Screen share needs WebKitGTK 2.42+ and `xdg-desktop-portal`. |

macOS is paused for now: CI doesn't build it and it isn't tested. The macOS
bits in the code (`Info.plist`, `Entitlements.plist`) are kept so it can come
back later.

## Download

Every push builds installers in GitHub Actions. Open the latest run under
**Actions → build** and download an artifact:

- `litecord-release-<OS>`: everyday build.
  - Windows: `.msi`, NSIS `-setup.exe`, or the portable `litecord.exe`
    (needs WebView2, which Windows 11 already has)
  - Linux: `.deb`, `.rpm`, `.AppImage`
- `litecord-devtools-<OS>`: the same app with the web inspector enabled,
  installed as **Litecord Devtools** with its own app id and its own login,
  so it can sit next to the release build.

## Using the devtools build

Right-click anywhere and choose **Inspect** (Windows) or
**Inspect Element** (Linux). To open the inspector at start-up, launch with
`LITECORD_DEVTOOLS=1`, for example:

```sh
# Linux
LITECORD_DEVTOOLS=1 litecord-devtools
```

```powershell
# Windows (PowerShell)
$env:LITECORD_DEVTOOLS = "1"; & "$env:LOCALAPPDATA\Litecord Devtools\litecord-devtools.exe"
```

## Desktop extras (browser mode)

All of these are done on the Tauri side. `window.DiscordNative` is **not**
defined, so Discord stays in browser mode and voice/video/screen share use the
webview's WebRTC.

| Feature | How |
| --- | --- |
| Hide "Download apps" prompts | `shim/hide-download-prompts.css`, injected on discord.com pages only |
| Tray icon | Left click (Windows) shows/hides the window; menu: *Show / Hide*, *Edit settings…*, *Quit Litecord*. Closing the window hides it to the tray. |
| Native notifications | The page's normal web notifications are intercepted by the webview engine (WebKitGTK `show-notification`, WebView2 `NotificationReceived`) and shown as OS notifications. Clicking one brings the window back and opens the conversation. |
| Unread badge | Parsed from the page title (`(3) Discord …` = 3 mentions, `• Discord …` = unread). Linux: launcher badge (KDE, Ubuntu dock and other Unity-API docks). Windows: taskbar overlay icon. Both: tray icon dot and tooltip. |
| Global push-to-talk | A global shortcut whose presses and releases are forwarded to the page as key events. Off by default. |
| Single instance | Launching Litecord again brings the running window back. |

### Settings

`settings.json` is created on first start (tray → *Edit settings…*):

- Windows: `%APPDATA%\io.github.litecord.desktop\settings.json`
- Linux: `~/.config/io.github.litecord.desktop/settings.json`

(The devtools build uses `io.github.litecord.desktop.devtools`.) Restart
Litecord after editing.

```json
{
  "closeToTray": true,
  "hideDownloadPrompts": true,
  "nativeNotifications": true,
  "unreadBadge": true,
  "pushToTalk": { "enabled": false, "shortcut": "F13" }
}
```

### Push-to-talk

1. In Discord: *User Settings → Voice & Video → Input Mode → Push to Talk*,
   and record your keybind (e.g. `F13`) while Litecord is focused.
2. In `settings.json`, set `"pushToTalk": { "enabled": true, "shortcut": "F13" }`
   with the same key, and restart. For a one-off test you can instead start
   Litecord with `LITECORD_PTT=F13`.

Shortcut syntax is Tauri's: modifiers `Ctrl`, `Shift`, `Alt`, `Super` joined
with `+`, and a key such as `F13`, `KeyV`, `Digit5`, `Backquote`, `Pause`,
`ScrollLock`. A single spare key (F13–F24, Pause, ScrollLock) works best: the
OS reserves a registered shortcut for Litecord, so other apps stop seeing it.
On Linux, global shortcuts need X11; under Wayland they are not available.

### Updating the CSS

Discord generates its class names and changes them often, so
`shim/hide-download-prompts.css` only uses stable-looking attributes and
class-name prefixes. When a prompt comes back, inspect it in the devtools
build, adjust the selector, and rebuild. The CSS only hides elements.

## Building from source

Prerequisites: the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/)
for your OS (Rust stable; WebView2 on Windows; WebKitGTK on Linux) and Node.js 18+ (only used to run the Tauri CLI through `npx`).

On Ubuntu/Debian:

```sh
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev build-essential file
```

Then, from the repository root:

```sh
# Run a debug build (devtools enabled)
cd src-tauri && cargo run

# Build installers for the current OS
npx @tauri-apps/cli@2.13.0 build

# Release build with the web inspector, like the CI "devtools" artifact
npx @tauri-apps/cli@2.13.0 build --features devtools --config src-tauri/tauri.devtools.conf.json

# Unit tests (URL allow-list)
cd src-tauri && cargo test
```

There is no frontend bundler. `dist/index.html` is a placeholder that Tauri
requires; the window loads discord.com directly.

To regenerate icons after changing `assets/icon-source.png`:

```sh
cd src-tauri && npx @tauri-apps/cli@2.13.0 icon ../assets/icon-source.png -o icons
rm -rf icons/android icons/ios
```

## How it works

- **Window**: created in Rust `setup()` with `WebviewWindowBuilder` and
  `WebviewUrl::External("https://discord.com/app")`.
- **Login persistence**: the webview uses a persistent profile. On Windows and
  Linux it lives in the app's local data folder under `webview/`. Litecord
  never reads it.
- **Links**: `src-tauri/src/nav.rs` holds the allow-list. Pages on
  `discord.com`, `discordapp.com`, `discord.gg` (and subdomains) and the
  captcha providers (`hcaptcha.com`, `challenges.cloudflare.com`) stay in the
  app. Other `http(s)` and `mailto:` links open in your default browser.
  Other URL schemes (`steam://`, `file:` …) are ignored, so a link can't
  launch arbitrary local programs. Embedded iframes (YouTube, Spotify,
  captchas) are still allowed to load inside the page.
- **Camera / microphone / screen share**: Windows shows WebView2's normal
  permission prompts. On Linux, WebKitGTK has no prompt of its own, so
  Litecord allows these requests (the desktop portal still asks before screen
  sharing) and switches on WebKitGTK's media-stream and WebRTC settings, which
  are off by default.
- **Lighter webview** (`src-tauri/src/lite.rs`), documented engine settings only:
  - Linux (WebKitGTK): cache model set to *document browser* (a moderate
    cache instead of WebKit's default, largest *web browser* model), and the
    back/forward page cache is off, since Discord is a single-page app.
  - Windows (WebView2): while the window is minimized, the webview's
    [memory usage target](https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2_19)
    is set to *low* so it trims memory; it goes back to *normal* when
    restored. Scripts keep running, so voice and notifications still work.
  - Neither touches media, WebRTC or login. The page handles drag and drop
    itself, so dropping files into a channel uploads them.
- **IPC and security**: the remote discord.com page cannot call any Tauri
  command. No capability grants a remote origin IPC access, and the features
  above don't need it:
  - Notifications use the engines' native interception, so no JavaScript
    replaces `window.Notification`.
  - The badge reads the window title the engine already reports.
  - Push-to-talk goes one way only, from Rust to the page (`eval` of a
    keyboard event).
  - The opener plugin's link-click script is switched off; links are routed
    natively.

  Letting a remote origin use IPC would mean any script running on
  discord.com (including a compromised third-party script) could call those
  commands, so it is avoided on purpose. If a future phase needs it, the
  capability will list only the specific commands and only
  `https://discord.com`.
- **Diagnostics**: set `LITECORD_LOG=1` (always on in the devtools build) to
  log link decisions and feature start-up to `litecord.log` in the app's log
  folder (`%LOCALAPPDATA%\io.github.litecord.desktop\logs` on Windows,
  `~/.local/share/io.github.litecord.desktop/logs` on Linux). It never logs
  message content or tokens.
- **User agent**: the webview's default user agent is used. Litecord does not
  pretend to be the official client or another browser.

## Known limitations

- No in-game overlay, no Krisp noise suppression, no game activity detection,
  no system-audio capture when screen sharing. These need Discord's native
  modules, which Litecord does not have.
- Voice, video and screen share use the webview's WebRTC, like discord.com in
  a browser. Quality and features match what Discord offers to that browser
  engine (WebKit on Linux, Edge on Windows).
- Linux screen sharing depends on your WebKitGTK version and on
  `xdg-desktop-portal` being installed.
- Discord may change its web app at any time; anything Litecord adds on top
  (the download-prompt CSS, title-based badge, for example) can break without
  notice.
- Linux tray icons need a StatusNotifier/AppIndicator host (KDE, most docks;
  GNOME needs the AppIndicator extension). Without one, closing the window
  still hides it; launch Litecord again to bring it back.
- Windows toasts appear as "Litecord" only for the installed app (MSI/NSIS);
  the portable exe shows them under Windows PowerShell.
- Global push-to-talk does not work under Wayland.

## License

[MIT](LICENSE)
