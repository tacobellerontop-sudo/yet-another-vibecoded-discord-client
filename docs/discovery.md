# DiscordNative discovery notes

Findings from discover-mode runs against the real Discord web app. Only what
the logs showed is written here. Paths are as logged; argument values are the
shim's summaries.

## Run 1: 2026-12-01, Windows, WebView2 158, no paths absent

**Result:** blank white window. Discord switched to desktop mode and its boot
crashed.

**Cause found in the log:** the app calls `.then` directly on results of
native calls, and the shim's stubs weren't thenable:

```
error Uncaught TypeError: eF.Ay.ensureModule(...).then is not a function
rejection s.A.app.getPreferredSystemLanguages(...).then is not a function
```

Fixed in the shim: call results are now awaitable and resolve to a stub.

**Native modules requested at boot** (`DiscordNative.nativeModules`):

| Request | Seen use |
| --- | --- |
| `requireModule("discord_erlpack")` | `.pack({op,d}).buffer`: encodes outgoing gateway messages |
| `requireModule("discord_zstd")` | `.createContext()`: gateway compression |
| `requireModule("discord_voice")` | many `set…Callback`, `setInputDevice`, `getInputDevices`, `setTransportOptions`, … |
| `requireModule("discord_utils")` | `setGameCandidateOverrides`, `getDiscordMemoryUsage…` |
| `ensureModule("discord_rpc")` | awaited with `.then` |

Because erlpack and zstd sit on the gateway connection, a stubbed version of
them most likely breaks the connection even when boot gets past the `.then`
crash. To test that, mark them as missing:

```powershell
$env:LITECORD_SHIM_ABSENT = 'DiscordNative.nativeModules.requireModule("discord_erlpack"),DiscordNative.nativeModules.requireModule("discord_zstd")'
```

**Other top-level areas the app touched:** `process` (`platform`, `env`),
`app` (`getVersion`, `getReleaseChannel`, `getBuildNumber`,
`getModuleVersions`, `getPath`, `getPreferredSystemLanguages`), `os`
(`release`, `arch`, `appArch`, `systemVersion`), `safeStorage`,
`processUtils`, `powerMonitor`, `window` (`setDevtoolsCallbacks`),
`features.supports(...)`, `ipc` (`send`, `on`, `invoke`), `spellCheck`,
`gpuSettings`, `activityCapture`.

**WebRTC:** `RTCPeerConnection` was available. No `getUserMedia` call was
logged, because the app didn't get as far as voice.

## Run 2: 2026-12-01, Windows, `discord_erlpack` and `discord_zstd` absent

**Result:** blank white window again (tried twice). The `.then` crash from
run 1 is gone (calls are now logged as `await`).

**What the log showed:**

```
call DiscordNative.nativeModules.requireModule ("discord_erlpack") -> throws (absent)
call DiscordNative.nativeModules.requireModule ("erlpack")
call DiscordNative.nativeModules.requireModule ("discord_zstd") -> throws (absent)
error Uncaught Error: Litecord shim: DiscordNative.nativeModules.requireModule("discord_zstd") is not available
call DiscordNative.nativeModules.requireModule("erlpack").pack ({op,d})
```

- A missing `discord_erlpack` is caught: the app retries with
  `requireModule("erlpack")`, which the shim stubbed, so outgoing gateway
  messages are still encoded by a stub.
- A missing `discord_zstd` is **not** caught: the app throws and doesn't
  start.

**Conclusion:** in desktop mode the gateway connection itself depends on
working native modules (`erlpack` for encoding, `discord_zstd` for
decompression). Generic stubs or "absent" modules can't get past that. The
app never reached voice, so with the shim on, voice doesn't work; with the
shim off (browser mode) voice works through WebRTC (tested by LX in
phase 1).

The shim now has a safety net: if Discord's UI hasn't rendered 30 s after
start, it logs `boot failed` and reloads once in browser mode.

## Run 3: erlpack absent under both names, zstd stubbed

LX chose to try real gateway modules. Run 3 checked whether the app falls
back to JSON without erlpack, and what it calls on the zstd context.

**Result:** dark window instead of white: Discord's own page loaded
(`boot ok elements=91`), but stayed empty.

**What the log showed:**

```
call DiscordNative.nativeModules.requireModule ("discord_erlpack") -> throws (absent)
call DiscordNative.nativeModules.requireModule ("erlpack") -> throws (absent)
call DiscordNative.nativeModules.requireModule ("discord_zstd")
call DiscordNative.nativeModules.requireModule("discord_zstd").createContext ()
call DiscordNative.features.supports ("user_data_cache")
get DiscordNative.userDataCache.getCached().<resolved>.token
call DiscordNative.nativeModules.requireModule("discord_zstd").createContext().decompress (<ArrayBuffer len=119>)
```

- With both erlpack names missing, the app no longer crashes: it uses JSON
  on the gateway.
- Gateway data arrives zstd-compressed: `createContext()` once, then
  `ctx.decompress(<ArrayBuffer>)` per message, and the result goes straight
  into `TextDecoder.decode`, so it must return the bytes synchronously. The
  stub result made that throw, so no gateway message was ever read.
- `features.supports(…)` returned a (truthy) stub, which turned on
  desktop-only features. One of them (`user_data_cache`) reads a cached
  token from the native side. Litecord never provides tokens.
- The voice engine is requested as the native `discord_voice` module
  (`VoiceConnection`, `setInputDevice`, …), which a web shell can't
  provide.

## Phase 4: handler mode (`LITECORD_SHIM=1`)

Based only on the calls above:

- erlpack is reported missing under both names (JSON gateway);
- `discord_zstd.createContext().decompress(buf)` really decompresses, with a
  decoder per context kept across calls (the gateway sends one long zstd
  stream, flushed per message). The decoder is
  [fzstd](https://github.com/101arrowz/fzstd) 0.1.1 (MIT), vendored in
  `shim/vendor/`;
- `features.supports(…)` returns `false`.

Everything else stays a logged stub, including `discord_voice`.

## Run 4: handler mode (LX, Windows, 2026-12-01)

| Setup | Discord loads | Voice |
| --- | --- | --- |
| Shim off (browser mode, default) | yes | **works** (mic, camera, screen share; phase 1) |
| `LITECORD_SHIM=1` | **yes** | fails: stuck on "Authenticating", then retries |
| `LITECORD_SHIM=1` + `discord_voice` absent | no: Discord says the installation is corrupt | n/a |

**Follow-up (same day):** the logs of the `discord_voice`-absent runs show
more than the warning: Discord switched to the browser engine
(`getUserMedia`, `RTCPeerConnection created`, then `CONNECTED` and
`SPEAKING`), and LX confirmed it connects. The warning still appears, also
with `discord_krisp` (asked for right after connecting) marked absent and
noise suppression set to Standard.

## Run 5: settings crash

Opening User Settings in handler mode showed Discord's crash screen. The
last calls before it were `app.getAppArch()` and
`os.release.split(".").map(…)` on stubs; every run also logged
`getMainArgvSync is not iterable`.

Handler mode now:
- reports `discord_voice` and `discord_krisp` missing by default (browser
  voice);
- answers `process.platform`, `os.release`, `os.arch`, `os.appArch` and
  `app.getAppArch()` with the real OS values, in Node's format (`win32`,
  `x64`, `10.0.<build>`); these describe the OS, not Discord's client;
- returns `[]` from `processUtils.getMainArgvSync()`.

## Run 6: real `process.platform` stopped Discord loading

With `process.platform` answered as `win32`, Discord took Windows-only
native paths (`ensureModule("discord_media")`, `discord_game_utils`, …) and
failed with `(O ?? [0,0,0]) is not iterable`. `process.platform` is a stub
again; `os.release`, `os.arch` and `app.getAppArch()` keep their real
values. (The notice-bar observer also failed because the page had no
`<html>` element yet; it now observes the document.)

**Earlier conclusion (before the follow-up):** the zstd handler is enough for Discord to start in desktop
mode. Voice in desktop mode is driven by the native `discord_voice` engine
and Discord does not fall back to browser WebRTC when it is missing.
Providing that engine would mean re-implementing Discord's proprietary
native module, which is out of scope (and would need reverse engineering,
which this project doesn't do). So **browser mode stays the default**, and
the shim stays an opt-in experiment.

## Run 7: handler mode works (LX, Windows, 2026-12-01)

Started with `Litecord (shim).bat` (`LITECORD_SHIM=1`): Discord loads,
User Settings opens, voice connects (browser WebRTC), and the red
"corrupt installation" bar is hidden.
