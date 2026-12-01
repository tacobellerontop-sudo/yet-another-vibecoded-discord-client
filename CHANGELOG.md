# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added
- Phase 1, core shell: Tauri v2 app that opens `https://discord.com/app` in
  the OS webview (WebView2 / WKWebView / WebKitGTK), titled "Discord (Lite)",
  1280x800, resizable.
- Persistent webview profile (cookies, localStorage) so the login survives
  restarts.
- Link handling: Discord, discordapp.com, discord.gg and the captcha providers
  stay in-app; other `http(s)`/`mailto` links open in the system browser;
  other custom URL schemes are ignored.
- Camera, microphone and screen-share permission requests are passed through
  (native prompt on Windows/macOS, allowed on Linux where WebKitGTK has no
  prompt). WebRTC and media streams are switched on for WebKitGTK.
- Size-tuned release profile (`opt-level = "s"`, LTO, strip, `panic = "abort"`).
- Placeholder icon and generated icon set.
- GitHub Actions workflow: lint/tests, then Windows, Linux and macOS
  (universal) builds in `release` and `devtools` variants, uploaded as
  artifacts.
