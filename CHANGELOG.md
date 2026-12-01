# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Changed
- Windows: while Litecord is minimized or hidden in the tray, the WebView2
  page is now marked hidden (as Microsoft recommends), so it throttles
  animations and purges caches, on top of the "low" memory target it already
  used. Voice and notifications keep running. `performance.pauseWhenHidden`
  turns this off.

### Added
- `performance` settings: `trimWhenUnfocused` (Windows, off by default) trims
  memory after the window has been unfocused for 2 minutes;
  `hardwareAcceleration` (on by default) can turn the GPU off on Windows and
  Linux; `extraBrowserArgs` (Windows) passes extra Chromium switches for
  experiments. See "Memory use" in the README.

## [1.0.0] - 2026-12-01

First release. Litecord opens the official Discord web app in your
operating system's webview (WebView2 on Windows, WebKitGTK on Linux), with a
tray icon, native notifications, unread badge, push-to-talk, an optional
`DiscordNative` shim, an opt-in client mod loader and opt-in ways to open
Discord links from your browser.

### Added (Discord links)
- Opt-in `discord://` link handler: tray → *Open Discord links in Litecord*
  (or `"openDiscordLinks": true`) makes browser "Open in app" and other
  `discord://` links open in the Litecord window. The previous handler (for
  example the official client) is remembered and put back when turned off.
- A `discord.com` / `discord.gg` URL passed on the command line opens that
  page, in the running window if Litecord is already open.
- `browser-extension/` (Chromium and Firefox): hands Discord invite pages,
  and Discord links followed from other sites, to Litecord. A bookmarklet in
  the README does the same on demand. CI uploads the extension as
  `litecord-browser-extension`.
- Optional plugins (tray *Plugins* menu, `"plugins"` in settings.json, all
  off by default). First plugin: the invite server, which answers Discord's
  local RPC ports (highest free of 6463-6472, so the official app keeps
  priority) for discord.com pages only, so browser invite pages open in
  Litecord without an extension.

### Added (client mod loader, opt-in)
- Mods folder next to `settings.json`: `.js` and `.css` files are injected
  at document start on discord.com, in name order, only when
  `"mods": { "enabled": true }` or `LITECORD_MODS=1`. `LITECORD_MODS=0`,
  `--no-mods` and `Litecord (no mods).bat` start without them.
- Tray *Mods* menu: load mods, open the folder, install or update Corrode
  (SHA-256 checked against its release manifest) and Vencord's userscript
  build, restart.
- `window.CorrodeNative` (injector API 1: storage, fetchText, relaunch) and a
  Greasemonkey layer for userscripts (`GM_xmlhttpRequest`, `GM_addStyle`,
  `GM_info`, `unsafeWindow`), backed by four IPC commands that exist only
  while mods are on. The fetch command refuses Discord's own servers.
- BetterDiscord plugins are skipped (they need Electron); BetterDiscord
  themes load as CSS.

### Added (phase 4: DiscordNative handlers)
- Windows artifacts include `.bat` launchers for normal, shim and discover
  mode.
- Handler mode (`LITECORD_SHIM=1` / `--shim`), based on discovery run 3:
  real `discord_zstd` gateway decompression (vendored fzstd 0.1.1, MIT),
  erlpack reported missing so the gateway uses JSON, and
  `features.supports(…)` returns `false` (no desktop-only features, no
  native token cache). Other paths stay logged stubs.
- Handler mode reports `discord_voice` and `discord_krisp` missing, so voice
  uses the browser's WebRTC (runs 4 and 5), and answers the OS
  arch/release and an empty argv (fixes the settings crash).
- Handler mode hides the "corrupt installation" notice bar caused by the
  missing voice module.
- `LITECORD_SHIM_ABSENT` adds to handler mode's defaults instead of
  replacing them.

### Added (phase 3: discover-mode shim)
- Shim safety net: if Discord's UI hasn't rendered 30 s after start, reload
  once in browser mode instead of staying blank.
- Shim call results are awaitable; call paths include a short first argument
  (e.g. the module name); absent call paths throw.
- `docs/discovery.md`: findings from real discover runs.
- `shim/discordnative.js`: opt-in Proxy-based `window.DiscordNative`
  (`LITECORD_SHIM=discover|1`, `--shim[=discover]`). Logs every property
  read/write/call with summarised arguments (no long strings) to the console
  and `discordnative-<time>.log`, and returns no-op stubs.
- `LITECORD_SHIM_ABSENT` marks logged paths as missing, to check whether the
  app falls back to browser WebRTC; WebRTC availability and
  `getUserMedia`/`getDisplayMedia` calls are recorded.
- `shim_log` command, granted at runtime to discord.com only while the shim
  is on.
- TODO stubs (comments only) for overlay, Krisp, game detection and
  system-audio capture.

### Added (phase 2: browser-mode extras)
- `shim/hide-download-prompts.css` hides the "Download Apps" server-list button
  and desktop-app notice bars (discord.com pages only).
- Tray icon with Show / Hide, Edit settings… and Quit; closing the window
  hides it to the tray.
- Native notifications: web notifications are intercepted by WebKitGTK /
  WebView2 and shown as OS notifications; clicking one focuses the window and
  the conversation. No JavaScript or IPC involved.
- Unread badge from the page title: launcher badge on Linux, taskbar overlay
  on Windows, dot + tooltip on the tray icon.
- Configurable global push-to-talk (`settings.json` or `LITECORD_PTT`),
  forwarded to the page as key events.
- `settings.json` in the app config folder, created with defaults.
- Single instance: a second launch shows the running window.

### Added
- Phase 1, core shell: Tauri v2 app that opens `https://discord.com/app` in
  the OS webview (WebView2 / WebKitGTK), titled "Discord (Lite)",
  1280x800, resizable.
- Persistent webview profile (cookies, localStorage) so the login survives
  restarts.
- Link handling: Discord, discordapp.com, discord.gg and the captcha providers
  stay in-app; other `http(s)`/`mailto` links open in the system browser;
  other custom URL schemes are ignored.
- Camera, microphone and screen-share permission requests are passed through
  (native prompt on Windows, allowed on Linux where WebKitGTK has no
  prompt). WebRTC and media streams are switched on for WebKitGTK.
- Size-tuned release profile (`opt-level = "s"`, LTO, strip, `panic = "abort"`).
- Placeholder icon and generated icon set.
- GitHub Actions workflow: lint/tests, then Windows and Linux builds in
  `release` and `devtools` variants, uploaded as artifacts.
- Lighter webview: WebKitGTK uses the "document browser" cache model with the
  back/forward page cache off; WebView2 drops to a low memory-usage target
  while minimized.
- HTML5 drag and drop is handled by the page, so files can be dropped into
  Discord to upload them.

### Fixed
- Links to outside sites did nothing. The opener plugin's default click script
  intercepted them and tried an IPC call the remote page can't make; it is now
  off, so links go through the native new-window path to the system browser.
- `window.open()` popups that start blank and set their address afterwards
  are now caught and sent to the browser too.

### Added (diagnostics)
- `LITECORD_LOG=1` (always on in the devtools build) writes link decisions to
  `litecord.log` in the app's log folder.

### Changed
- macOS is paused for now: removed from the CI matrix and the docs.

[Unreleased]: https://github.com/tacobellerontop-sudo/yet-another-vibecoded-discord-client/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/tacobellerontop-sudo/yet-another-vibecoded-discord-client/releases/tag/v1.0.0
