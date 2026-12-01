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
