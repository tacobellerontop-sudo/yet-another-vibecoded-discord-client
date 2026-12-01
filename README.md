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
>
> The one exception is opt-in: if you switch on [client mods](#client-mods-opt-in),
> Litecord loads mods you chose (Vencord, Corrode, userscripts, themes) into
> the page. Client mods are against Discord's Terms of Service. They are off
> by default.

## What it is and isn't

| It is | It isn't |
| --- | --- |
| A native window around discord.com/app | A modded client out of the box (mods are your opt-in choice, see [Client mods](#client-mods-opt-in)) |
| Browser mode: voice/video/screen share use the webview's WebRTC | A reimplementation of Discord's native voice engine |
| Small: Rust + OS webview | A drop-in replacement for every desktop-only feature |

### Status

Development happens in phases:

1. **Core shell + CI** (done): window, persistent login, link handling,
   media permissions, lighter webview settings, size-tuned builds for
   Windows and Linux.
2. **Browser-mode extras** (done): hide "Download app" prompts, tray icon,
   native notifications, unread badge, global push-to-talk.
3. **Discover-mode `DiscordNative` shim** (done): `LITECORD_SHIM=discover`
   logs what the web app asks for.
4. **Real `DiscordNative` handlers** (done, experimental): `LITECORD_SHIM=1`
   runs Discord in desktop mode with settings and voice working (voice
   through the browser engine; tested on Windows). Browser mode stays the
   default.
5. **Client mod loader** (done, opt-in): loads mods from a folder, with
   one-click install of Corrode and Vencord from the tray.
6. **Discord links** (done, opt-in): open `discord://` links, invite pages
   and "Open in app" from your browser in Litecord.

**Current release: v1.0.0.**

## Platform webviews

| OS | Webview | Notes |
| --- | --- | --- |
| Windows 10/11 | Microsoft Edge WebView2 | Preinstalled on Windows 11; the installer downloads it if missing. |
| Linux | WebKitGTK 4.1 | Needs `libwebkit2gtk-4.1`. Screen share needs WebKitGTK 2.42+ and `xdg-desktop-portal`. |

macOS is paused for now: CI doesn't build it and it isn't tested. The macOS
bits in the code (`Info.plist`, `Entitlements.plist`) are kept so it can come
back later.

## Download

Installers for each version are on the
[Releases page](https://github.com/tacobellerontop-sudo/yet-another-vibecoded-discord-client/releases)
(Windows `.msi` / `-setup.exe` / portable `.exe`, Linux `.deb` / `.rpm` /
`.AppImage`, and the browser extension).

Every push also builds installers in GitHub Actions. Open the latest run under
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
| Tray icon | Left click (Windows) shows/hides the window; menu: *Show / Hide*, *Open Discord links in Litecord*, *Edit settings…*, *Mods* (see [Client mods](#client-mods-opt-in)), *Plugins*, *Quit Litecord*. Closing the window hides it to the tray. |
| Native notifications | The page's normal web notifications are intercepted by the webview engine (WebKitGTK `show-notification`, WebView2 `NotificationReceived`) and shown as OS notifications. Clicking one brings the window back and opens the conversation. |
| Unread badge | Parsed from the page title (`(3) Discord …` = 3 mentions, `• Discord …` = unread). Linux: launcher badge (KDE, Ubuntu dock and other Unity-API docks). Windows: taskbar overlay icon. Both: tray icon dot and tooltip. |
| Global push-to-talk | A global shortcut whose presses and releases are forwarded to the page as key events. Off by default. |
| Single instance | Launching Litecord again brings the running window back. |
| Discord links | Opt-in: `discord://` links (the browser's "Open in app") open in the Litecord window. See [Opening Discord links](#opening-discord-links). |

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
  "openDiscordLinks": false,
  "pushToTalk": { "enabled": false, "shortcut": "F13" },
  "mods": { "enabled": false },
  "plugins": { "inviteServer": false },
  "performance": {
    "pauseWhenHidden": true,
    "trimWhenUnfocused": false,
    "hardwareAcceleration": true,
    "extraBrowserArgs": ""
  }
}
```

See [Memory use](#memory-use) for what the `performance` keys do.

### Memory use

Most of Litecord's memory is Discord's own web app: on Windows the WebView2
renderer that runs discord.com is typically 300-450 MB, the same as a
discord.com tab in Edge. Litecord itself is a few MB. A shell can't shrink
Discord's JavaScript, so the levers here mostly help while Litecord is in the
background.

| Setting | Default | What it does | Cost |
| --- | --- | --- | --- |
| `pauseWhenHidden` | on | While minimized or in the tray, tells WebView2 the page is hidden ([Microsoft's recommendation](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/winrt/microsoft_web_webview2_core/corewebview2controller)), so it throttles animations and purges caches. The memory target is also set to "low" then. | None expected: voice, notifications and the badge keep working, like a background browser tab. |
| `trimWhenUnfocused` | off | Windows: memory target "low" after the window has been unfocused for 2 minutes, even if it's still on screen. | The first click or scroll after that can stutter while memory is paged back in. |
| `hardwareAcceleration` | on | `false` turns the GPU off (`--disable-gpu` on Windows, WebKit's "never" policy on Linux). The GPU process shrinks. | More CPU; video, Go Live and screen share get noticeably heavier. Microsoft advises against it except for troubleshooting. |
| `extraBrowserArgs` | `""` | Windows: extra Chromium switches for experiments, e.g. `"--js-flags=--optimize-for-size"`. `--disable-features=` lists are merged with Litecord's own. | Unsupported switches can break things; empty it to go back. |

The memory target "low" works partly by paging memory out to disk, so Task
Manager's default *Memory* column (private working set) drops more than the
memory actually committed. To compare fairly, add the *Commit size* column
(right-click a column header → *Select columns*, on the *Details* tab).

Discord's own settings also matter, since they change what the page keeps in
memory: *Accessibility → Reduced motion*, turning off GIF autoplay, animated
emoji and stickers, and *Chat → link previews*. Reloading the page (Ctrl+R)
gives back memory Discord has piled up over a long session.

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

### Opening Discord links

Turn on tray → *Open Discord links in Litecord* (Windows and Linux). Litecord
then registers itself as the handler for `discord://` links for your user
account, so a browser's "Open in app" / "Open Discord" button, or any other
`discord://` link, opens that page in the Litecord window (and starts
Litecord if it isn't running). The tick shows whether links currently go to
this copy of Litecord. The same switch is `"openDiscordLinks"` in
`settings.json`.

Supported link forms: `discord://-/channels/…`, `discord:///invite/CODE`,
`discord://invite/CODE`. You can also start Litecord with a web link, e.g.
`litecord https://discord.gg/CODE` or `litecord https://discord.com/channels/…`
(handy for an "Open with" entry or a browser extension that launches
programs). Whatever the link, Litecord only ever opens a page on
`https://discord.com`.

Things to know:

- **It's off by default because the official Discord app uses the same
  scheme.** Only one program can own `discord://`. When you turn it on,
  Litecord saves the current handler (e.g. the official client) and puts it
  back when you turn it off. The official client re-registers itself every
  time it starts, so if you run both, links go to whichever started last;
  Litecord takes them back on its next start while the option is on.
- **Plain `https://discord.com/…` and `discord.gg` links clicked in a browser
  stay in the browser** unless you add the extension or bookmarklet below.
  Operating systems only hand custom schemes like `discord://` to apps; a web
  link always opens in your browser. Discord's invite page only offers "Open
  in app" when it detects the official client, so it shows *Accept Invite*
  and *Download App* instead.
- Opening a link reloads the Discord page in the window, so it takes a
  moment like a normal page load.
- On Windows the registration points at the `.exe` you ran when you switched
  it on, so links start that copy directly, in normal browser mode (the
  `.bat` launcher settings don't apply). If you move or update Litecord,
  start it once and it fixes the path.
- On Linux this writes `~/.local/share/applications/<app id>.discord-links.desktop`
  and sets it as the default with `xdg-mime`. AppImages are registered with
  the AppImage's own path.

#### From the browser: invite server plugin (no extension needed)

Tray → *Plugins* → *Browser "Open in app" server* (Litecord restarts), or
`"plugins": { "inviteServer": true }` in `settings.json`. Off by default.

Discord's web pages look for a desktop app by connecting to
`ws://127.0.0.1:6463`–`6472` (Discord's local RPC). With the plugin on,
Litecord answers there, so a discord.com invite page in any browser hands the
invite to the Litecord window instead of offering *Download App*. "Open in
app" on channel links works the same way. Litecord has to be running (it can
sit in the tray); this doesn't need *Open Discord links in Litecord*.

- **Next to the official app**: Litecord takes the highest free port (6472
  downwards) and the official app the lowest, and browsers try 6463 first.
  With both running the official app keeps getting the invites, whichever
  started first, and neither fails to start. Quit the official app if you
  want invites in Litecord.
- **What it answers**: only *open this invite / template / channel*
  (`INVITE_BROWSER`, `GUILD_TEMPLATE_BROWSER`, `DEEP_LINK` to a channel).
  Everything else, such as game activity, gets an error. It's the same
  protocol the open-source [arRPC](https://github.com/OpenAsar/arrpc) project
  answers for Vesktop.
- **Safety**: it listens on 127.0.0.1 only, accepts connections only from
  `https://discord.com` (and ptb/canary) pages, never sees your Discord login,
  and only opens `https://discord.com` pages. Litecord's own window is kept
  from connecting to it, so invites opened inside Litecord behave as before.
- Newer Chrome and Edge versions may ask once whether discord.com may "access
  other apps and services on this device" (local network access). Allow it,
  as you would for the official app.

#### From the browser: extension or bookmarklet

Both need *Open Discord links in Litecord* turned on first.

**Extension (recommended)**: `browser-extension/` in this repo, also in the
CI artifact `litecord-browser-extension`. It works in Chrome, Edge, Brave,
Opera and other Chromium browsers, and in Firefox 128+.

- Chromium browsers: open `chrome://extensions` (Opera: `opera://extensions`),
  turn on *Developer mode*, click *Load unpacked* and pick the
  `browser-extension` folder.
- Firefox: `about:debugging` → *This Firefox* → *Load Temporary Add-on…* →
  pick `browser-extension/manifest.json` (temporary add-ons are removed when
  Firefox closes; a permanent install needs the add-on signed by Mozilla).

What it does: on a Discord invite page (`discord.gg/CODE` links land on
`discord.com/invite/CODE`) it opens `discord://-/invite/CODE`, and shows a
small bar with *Open in Litecord*, *Stay in browser* and an *Open
automatically* switch. Channel and event links are handed over only when you
followed them from another site, so using Discord in the browser itself is not
affected. The first time, the browser asks whether to open Litecord; tick
"Always allow" so it stops asking. The extension only looks at the page
address and where you came from, and sends nothing anywhere.

**Bookmarklet (no install)**: add a bookmark with this as its address, then
click it on any Discord page to open that page in Litecord:

```text
javascript:(()=>{const u=new URL(location.href),h=u.hostname;if(!/(^|\.)discord(app)?\.(com|gg)$/.test(h))return;location.href='discord://-'+(/discord\.gg$/.test(h)?'/invite':'')+u.pathname+u.search})()
```

### Updating the CSS

Discord generates its class names and changes them often, so
`shim/hide-download-prompts.css` only uses stable-looking attributes and
class-name prefixes. When a prompt comes back, inspect it in the devtools
build, adjust the selector, and rebuild. The CSS only hides elements.

## Client mods (opt-in)

> **Read this first.** Client mods are against
> [Discord's Terms of Service](https://discord.com/terms) and Discord can
> suspend accounts that use them. A mod runs inside the Discord page with
> full access to your account, messages and token, exactly like the page's
> own code. Only load mods you trust, from their official sources. Mods are
> **off** until you turn them on, and Litecord itself still never reads your
> messages or token.

Litecord can load client mods of your choosing into the Discord page. It is
a loader only: you pick the mods, Litecord injects them before Discord's own
scripts run (the "early" load mods expect) and gives them the few helpers a
browser can't.

### Turning mods on

Tray icon → **Mods**:

| Menu item | What it does |
| --- | --- |
| *Load mods (restarts)* | Switches `"mods": { "enabled": … }` in `settings.json` and restarts. |
| *Open mods folder* | Opens the folder. Every `.js` and `.css` file at its top level is loaded, in file-name order. |
| *Install or update Corrode (restarts)* | Downloads `corrode.min.js` from Corrode's `latest-main` release, checks its SHA-256 against the release's `manifest.json`, switches mods on and restarts. |
| *Install or update Vencord (restarts)* | Downloads Vencord's web userscript build (`Vencord.user.js`, from Vencord's `devbuild` release), switches mods on and restarts. |
| *Restart Litecord* | Restart after changing files in the folder. |

The mods folder sits next to `settings.json`:

- Windows: `%APPDATA%\io.github.litecord.desktop\mods`
- Linux: `~/.config/io.github.litecord.desktop/mods`

To switch one mod off, rename it (for example add `.off`). To start once
without any mods (if a mod breaks Discord), use **`Litecord (no mods).bat`**
on Windows, or set `LITECORD_MODS=0` or pass `--no-mods`. `LITECORD_MODS=1`
turns them on for one run without touching the settings.

### Which mods work

What a mod needs decides whether a webview can run it. Checked against each
mod's own loader:

| Mod | Works? | How |
| --- | --- | --- |
| **Corrode** | Yes | `corrode.min.js` is a self-contained script that wants to run early in the page. Litecord provides `window.CorrodeNative` (injector API 1): `name`, `version`, file-backed `storage`, `fetchText` (no CORS) and `relaunch`. Not provided yet: `themes` (the themes folder), `updates`, `eject` and `openDevTools`, so Corrode features that depend on them aren't available; update Corrode from the tray. |
| **Vencord** | Yes, web build | Use `Vencord.user.js` (the tray item fetches it). It's Vencord's userscript build: it needs `GM_xmlhttpRequest` and `unsafeWindow`, which Litecord provides, and carries its own CSS. Vencord's desktop installer patches the official app and does nothing for Litecord. Web-build limits apply (no QuickCSS editor window, no themes folder; settings live in the page's storage). |
| **Other userscripts** | Mostly | `*.user.js` files (or files with a `// ==UserScript==` header) get `GM_xmlhttpRequest`, `GM.xmlHttpRequest`, `GM_addStyle`, `GM_info` and `unsafeWindow`. Other `GM_*` functions and `@require`/`@resource` are not supported; `@match` is ignored (everything runs on discord.com only). |
| **Plain scripts** | Yes | Any other `.js` runs unchanged at document start, top level, on discord.com only. |
| **CSS themes** | Yes | Any `.css` file, including BetterDiscord `.theme.css` themes, is added as a stylesheet. Remote `@import`s can be blocked by Discord's Content Security Policy. |
| **BetterDiscord plugins** | No | BetterDiscord only runs inside the Electron desktop app: its preload hands the page Node's `fs`, `vm`, `net` and Electron APIs, which a webview doesn't have. `.plugin.js` files are skipped (logged). Its themes work as CSS. |

### What Litecord adds for mods

Only when mods are on, a bridge script (`mods/bridge.js`) runs first, and a
runtime capability grants four commands to `https://discord.com` and
`https://*.discord.com` in the main window:

- `mods_fetch`: an HTTP request from Rust, so mods can reach other sites
  without CORS (what `GM_xmlhttpRequest` and `fetchText` use). It refuses
  Discord's own servers (`discord.com`, `discordapp.com`, `discord.gg`,
  `discord.media` and their subdomains, except `cdn.discordapp.com`),
  including after redirects, so no account request ever passes through
  Litecord. No cookies are sent; responses are capped at 50 MB.
- `mods_storage_set` / `mods_storage_delete`: `CorrodeNative.storage`,
  saved to `mod-storage.json` in the app's data folder. Reads come from a
  copy taken at start-up, so they stay synchronous as Corrode requires.
- `mods_relaunch`: restarts Litecord (Corrode's "Restart Discord").

With mods off, none of this exists and those calls are rejected. The
devtools build logs which files were loaded or skipped to `litecord.log`.

## Optional `DiscordNative` shim (discover mode)

The official desktop client gives the web app a `window.DiscordNative` object.
Litecord does **not** define it by default: as soon as it exists, Discord
switches to desktop mode and expects native modules (its own voice engine,
overlay, …) that Litecord doesn't have, which can break voice or the whole app.

`shim/discordnative.js` is a stand-in that is only injected when you ask for
it. Its first job is **discovery**: find out what the web app actually asks
`DiscordNative` for, so real handlers are based on evidence rather than
guessed method names. Handler mode then answers the few calls that
discovery showed Discord can't start without.

| Start Litecord with | Effect |
| --- | --- |
| nothing (default) | No shim. Browser mode. |
| `LITECORD_SHIM=discover` or `--shim=discover` | Proxy `DiscordNative` that logs every access and returns harmless stubs. |
| `LITECORD_SHIM=1` or `--shim` | Handler mode: discover mode plus real answers for gateway decompression (`discord_zstd`), erlpack, `discord_voice` and `discord_krisp` reported missing (JSON gateway, browser voice), `features.supports` → `false`, and the OS arch/release. Everything else is still a logged stub. |
| `LITECORD_SHIM_ABSENT=<path>[,<path>…]` | Paths from the log that should be *missing*: a property reads as `undefined`, a call throws (like a missing native module). |

Quit Litecord from the tray first: a second launch only brings the running
window back and ignores the new options.

On Windows, the CI artifacts include launchers next to the exe, so no
PowerShell is needed: `Litecord.bat` (no shim), `Litecord (shim).bat`
(`LITECORD_SHIM=1`), `Litecord (discover).bat` and `Litecord (no mods).bat`
(safe mode, see [Client mods](#client-mods-opt-in)). They start the exe in
their own folder, or else the installed copy (sources in
`launchers/windows/`).

```sh
# Linux
LITECORD_SHIM=discover litecord-devtools
```

```powershell
# Windows (PowerShell)
$env:LITECORD_SHIM = "discover"; & "$env:LOCALAPPDATA\Litecord Devtools\litecord-devtools.exe"
```

### Reading the log

Every record goes to the devtools console with the prefix `[litecord-shim]`
and to `discordnative-<unix time>.log` in the app's log folder:

- Windows: `%LOCALAPPDATA%\io.github.litecord.desktop.devtools\logs\`
- Linux: `~/.local/share/io.github.litecord.desktop.devtools/logs/`

(without `.devtools` for the release build). Each line is
`<time> <kind> <path> [details]`:

```
1796097364 get DiscordNative.nativeModules.requireModule
1796097364 call DiscordNative.nativeModules.requireModule ("discord_voice")
1796097364 set DiscordNative.window.onFocus <function>
1796097364 call DiscordNative.remoteAuth.getToken (<string len=68>)
1796097364 webrtc navigator.mediaDevices.getUserMedia {audio:true,video:false}
1796097379 count x12 get DiscordNative.process.platform
```

(The names above are from a local test page, not from Discord.)

- `get` / `set` / `has` / `call` / `new` / `keys`: what the app did with
  `DiscordNative`. Calls return another stub, so the path continues; when
  the first argument is a short name it becomes part of the path
  (`…requireModule("discord_voice").setOnVoiceCallback`).
- `await`: the app waited on (or called `.then` on) a call result. Call
  results are awaitable and resolve to another stub (`….<resolved>`).
- `webrtc`: whether the page has `RTCPeerConnection`, and its
  `getUserMedia`/`getDisplayMedia` calls. This is how to tell whether voice
  fell back to the browser's WebRTC.
- `error` / `rejection`: the first line of uncaught errors, usually the app
  tripping over a stub.
- `count xN`: totals for repeated accesses, every 15 s.

Arguments are summarised, never logged in full: numbers, booleans, object
**keys** and short identifier-like strings are shown; any other string shows
only its length (`<string len=68>`), so message text and tokens don't end up
in the file.

### Checking voice with a missing native module

1. Run discover mode and note how the app requests its native modules.
2. Restart with some of them marked as missing. A call path throws, like a
   module that isn't installed. `….requireModule("x")` matches only that
   module; `….requireModule()` matches every call. For example (PowerShell):

   ```powershell
   $env:LITECORD_SHIM = "discover"
   $env:LITECORD_SHIM_ABSENT = 'DiscordNative.nativeModules.requireModule("discord_voice")'
   ```

3. Join voice again and compare: do `webrtc` lines appear, and does voice
   work?

`docs/discovery.md` keeps the findings from real runs. So far: in desktop
mode Discord's gateway falls back to JSON without `erlpack`, but needs a
working `discord_zstd`, and the voice engine is the native `discord_voice`
module. Handler mode reports that module missing, so Discord uses the
browser's WebRTC for voice. Discord then shows a red "corrupt installation"
notice bar, which handler mode hides (it matches the English wording). Browser mode (no shim) remains the safest choice
for voice. Handler mode provides zstd through the vendored, MIT-licensed
[fzstd](https://github.com/101arrowz/fzstd) decoder (`shim/vendor/`); it is
only injected in handler mode.

If Discord's UI hasn't appeared 30 s after start with the shim on, the shim
logs `boot failed` and reloads the page once without itself (browser mode
until Litecord restarts), so the window isn't left blank.

Not attempted, by design (would need native code; left as TODO stubs in the
shim): in-game overlay, Krisp noise suppression, game detection, system-audio
capture.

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
  - Windows (WebView2): while the window is minimized or in the tray, the
    webview's [memory usage target](https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2_19)
    is set to *low* and the controller's `IsVisible` to false, so the page
    is throttled like a background tab; both go back when restored. Scripts
    keep running, so voice and notifications still work. Optional settings
    are under [Memory use](#memory-use).
  - Neither touches media, WebRTC or login. The page handles drag and drop
    itself, so dropping files into a channel uploads them.
- **IPC and security**: by default the remote discord.com page cannot call any
  Tauri command. No capability grants a remote origin IPC access, and the
  desktop extras don't need it:
  - Notifications use the engines' native interception, so no JavaScript
    replaces `window.Notification`.
  - The badge reads the window title the engine already reports.
  - Push-to-talk goes one way only, from Rust to the page (`eval` of a
    keyboard event).
  - The opener plugin's link-click script is switched off; links are routed
    natively.

  Letting a remote origin use IPC means any script running on discord.com
  (including a compromised third-party script) can call those commands, so
  it is avoided on purpose. The one exception is the opt-in shim: only when
  `LITECORD_SHIM` / `--shim` is set, a runtime capability grants **one**
  command, `shim_log`, to `https://discord.com` and `https://*.discord.com`
  in the main window. It can only append bounded, control-character-free
  lines to the shim log file (500 lines per call, 400 characters per line,
  10 MB per file). Without the flag the capability doesn't exist and the call
  is rejected. The other exception is opt-in client mods, which get four
  commands (see [What Litecord adds for mods](#what-litecord-adds-for-mods)).
- **Discord links** (`src-tauri/src/links.rs`): `discord://` is registered
  only when the user turns it on, per user (`HKCU\Software\Classes\discord`
  on Windows, an `xdg-mime` default on Linux); the old handler is saved in
  `discord-link-handler-backup.json` in the config folder and restored when
  it's turned off. Installers never register it. Links reach Litecord as a
  command-line argument (single-instance forwards it to the running window),
  are mapped to a `https://discord.com` path, and anything else is ignored.
  Tauri's deep-link plugin isn't used: its unregister deletes the whole key,
  which would leave the official client without a handler.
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
- Client mods can break when Discord updates, and a broken mod can stop
  Discord from loading: start with `Litecord (no mods).bat` /
  `LITECORD_MODS=0` and remove or update it.
- Discord may change its web app at any time; anything Litecord adds on top
  (the download-prompt CSS, title-based badge, for example) can break without
  notice.
- Linux tray icons need a StatusNotifier/AppIndicator host (KDE, most docks;
  GNOME needs the AppIndicator extension). Without one, closing the window
  still hides it; launch Litecord again to bring it back.
- Windows toasts appear as "Litecord" only for the installed app (MSI/NSIS);
  the portable exe shows them under Windows PowerShell.
- Global push-to-talk does not work under Wayland.
- **Linux voice needs a WebKitGTK built with WebRTC.** Ubuntu's
  `libwebkit2gtk-4.1` (checked on 24.04, WebKitGTK 2.52) has no
  `RTCPeerConnection`, so Discord voice/video can't connect there; the
  discover-mode log shows `webrtc RTCPeerConnection MISSING` in that case.
  Whether your distro's package has it depends on its build options.

## License

[MIT](LICENSE)
