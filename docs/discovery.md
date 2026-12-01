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

## Plan for run 3

LX chose to try real gateway modules. Before implementing anything, run 3
finds out what the app calls on the zstd context (run 1 only showed
`createContext()`, because the connection never got data):

- `discord_erlpack` and `erlpack` both absent, to see whether the app falls
  back to JSON encoding;
- `discord_zstd` left as a stub, so its later calls (and the type and size
  of their binary arguments) are logged.
