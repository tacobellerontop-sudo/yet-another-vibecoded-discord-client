/*
 * Litecord: optional stand-in for the desktop client's `window.DiscordNative`.
 *
 * OFF BY DEFAULT. Litecord only injects this file when started with
 * `LITECORD_SHIM=discover`, `LITECORD_SHIM=1` or `--shim`, and the Rust side
 * fills in CONFIG below. With CONFIG left as null the script does nothing.
 *
 * Why it is off: defining `window.DiscordNative` makes the web app switch to
 * desktop mode, which expects native modules (voice engine, overlay, …) that
 * Litecord does not have. It can break voice or the whole app.
 *
 * Discover mode
 * -------------
 * `window.DiscordNative` becomes a Proxy that:
 *   - records every property the app reads, writes, checks or calls, with a
 *     *summary* of the arguments (types, lengths, object keys, short
 *     identifier-like strings only, never long strings, so message text and
 *     tokens are not logged);
 *   - returns a harmless stub for everything (another Proxy), so the app can
 *     keep going and reveal more of the API it expects. Call results are
 *     also awaitable and resolve to a stub;
 *   - stores values the app assigns, and returns them on later reads.
 * Records go to the devtools console (prefix "[litecord-shim]") and, through
 * one IPC command scoped to discord.com, to a log file.
 *
 * No method names are invented here: the Proxy answers whatever is asked.
 * Real implementations (phase 4) must be based only on what discovery logs
 * show, or on Vesktop's open-source shim.
 *
 * Handler mode (LITECORD_SHIM=1, phase 4)
 * ----------------------------------------
 * Same Proxy and log, plus a few real answers, each one based on a call seen
 * in discovery logs (see docs/discovery.md):
 *   - erlpack is reported missing (both names), so the gateway uses JSON;
 *   - discord_voice and discord_krisp are reported missing, so voice uses
 *     the browser's WebRTC;
 *   - a few plain facts about the OS (arch, release) and an
 *     empty argv, because the app splits and iterates them;
 *   - discord_zstd.createContext().decompress() really decompresses, using
 *     the vendored fzstd decoder (MIT, shim/vendor/);
 *   - features.supports(…) returns false;
 *   - the "corrupt installation" notice bar that a missing discord_voice
 *     causes is hidden.
 * Everything else is still a logged stub.
 *
 * Simulating a missing native module: LITECORD_SHIM_ABSENT is a
 * comma-separated list of paths as they appear in the log. A property path
 * reads as `undefined`; a call path (ending in `(…)`) throws, like a missing
 * native module does. `….requireModule("x")` matches that one request,
 * `….requireModule()` matches every call. Use it to see whether the app falls back to the
 * browser's WebRTC when a module is missing. WebRTC use is recorded too.
 *
 * Safety net: if Discord hasn't rendered its UI (#app-mount) 30 s after
 * start, the shim logs "boot failed" and reloads the page once without
 * itself, so the window falls back to browser mode until Litecord restarts.
 *
 * TODO (not attempted, by design; would need real native code):
 *   - TODO(overlay): in-game overlay.
 *   - TODO(krisp): Krisp noise suppression.
 *   - TODO(game-detection): running-game detection / activity status.
 *   - TODO(system-audio): system-audio capture while screen sharing.
 * Any DiscordNative paths discovery shows for these stay as no-op stubs.
 */
(() => {
  "use strict";

  /* Replaced by Litecord with {"mode": "...", "absent": [...]} */
  const CONFIG = /*LITECORD_CONFIG*/ null;
  if (!CONFIG || !CONFIG.mode || CONFIG.mode === "off") return;
  /* Mode "on" only: replaced by the vendored fzstd decoder (shim/vendor). */
  const FZSTD = /*LITECORD_FZSTD*/ null;

  const host = location.hostname;
  if (host !== "discord.com" && !host.endsWith(".discord.com")) return;
  if (window.top !== window) return; // main frame only
  if ("DiscordNative" in window) return; // never replace a real one

  const PREFIX = "[litecord-shim]";
  const HANDLING = CONFIG.mode === "on";
  const ABSENT = Array.isArray(CONFIG.absent) ? CONFIG.absent.slice() : [];
  // Mode "on": report these native modules as missing.
  //   erlpack (both names): run 3, the gateway then uses JSON.
  //   discord_voice, discord_krisp: run 4, voice then uses the browser's
  //   WebRTC and connects; with stubs it never got past "Authenticating".
  if (HANDLING) {
    for (const name of ["discord_erlpack", "erlpack", "discord_voice", "discord_krisp"]) {
      const p = 'DiscordNative.nativeModules.requireModule("' + name + '")';
      if (!ABSENT.includes(p)) ABSENT.push(p);
    }
  }

  // ---------------------------------------------------------------- logging
  const counts = new Map();
  let queue = [];
  let timer = null;
  let ipcWarned = false;

  function send(entries) {
    const ipc = window.__TAURI_INTERNALS__;
    if (!ipc || typeof ipc.invoke !== "function") return;
    ipc.invoke("shim_log", { entries }).catch((e) => {
      if (!ipcWarned) {
        ipcWarned = true;
        console.warn(PREFIX, "could not write log file:", e);
      }
    });
  }

  function flush() {
    timer = null;
    if (!queue.length) return;
    const batch = queue;
    queue = [];
    send(batch);
  }

  function record(kind, path, detail) {
    const key = kind + " " + path + (detail ? " " + detail : "");
    const n = (counts.get(key) || 0) + 1;
    counts.set(key, n);
    if (n !== 1) return; // first occurrence only; totals are sent periodically
    console.debug(PREFIX, key);
    queue.push(key);
    if (!timer) timer = setTimeout(flush, 500);
  }

  // Periodic totals for repeated accesses (only entries that changed).
  const reported = new Map();
  setInterval(() => {
    const lines = [];
    for (const [key, n] of counts) {
      if (n > 1 && reported.get(key) !== n) {
        reported.set(key, n);
        lines.push("count x" + n + " " + key);
      }
    }
    if (lines.length) send(lines);
  }, 15000);

  // ------------------------------------------------- safe argument summaries
  const SAFE_STRING = /^[A-Za-z0-9_.:\/\-]{0,48}$/;
  const LOOKS_SECRET = /[A-Za-z0-9_\-]{24,}/;

  function describe(v, depth) {
    if (v === null) return "null";
    const t = typeof v;
    if (t === "undefined") return "undefined";
    if (t === "string") {
      return SAFE_STRING.test(v) && !LOOKS_SECRET.test(v)
        ? JSON.stringify(v)
        : "<string len=" + v.length + ">";
    }
    if (t === "number" || t === "boolean") return String(v);
    if (t === "function") return "<function>";
    if (Array.isArray(v)) return "<array len=" + v.length + ">";
    // Binary data: type and size only, never the bytes.
    if (v instanceof ArrayBuffer) return "<ArrayBuffer len=" + v.byteLength + ">";
    if (ArrayBuffer.isView(v)) {
      const name = (v.constructor && v.constructor.name) || "TypedArray";
      return "<" + name + " len=" + v.byteLength + ">";
    }
    if (typeof Blob !== "undefined" && v instanceof Blob) return "<Blob len=" + v.size + ">";
    if (t === "object") {
      if (depth) return "<object>";
      let keys = [];
      try {
        keys = Object.keys(v);
      } catch (_) {}
      return "{" + keys.slice(0, 12).join(",") + (keys.length > 12 ? ",…" : "") + "}";
    }
    return "<" + t + ">";
  }

  const argList = (args) =>
    "(" + Array.prototype.map.call(args, (a) => describe(a, 0)).join(", ") + ")";

  // ------------------------------------------------- phase 4: real handlers
  // Only in mode "on". Each one is based on a call seen in discovery logs
  // (docs/discovery.md), not on guessed method names. Anything a handler
  // object doesn't define falls back to a logged stub.
  function withFallback(obj, path) {
    return new Proxy(obj, {
      get(t, prop) {
        if (typeof prop === "symbol" || prop in t) return t[prop];
        if (prop === "then" || prop === "toJSON") return undefined;
        return node(path)[prop];
      },
    });
  }

  // discord_zstd. Seen: requireModule("discord_zstd").createContext(), then
  // ctx.decompress(<ArrayBuffer>) per gateway message, with the result passed
  // to TextDecoder.decode, so it returns the bytes synchronously. Gateway
  // zstd is one long stream, so a context keeps its decoder between calls.
  let zstdModule = null;
  function zstd(path) {
    if (zstdModule) return zstdModule;
    zstdModule = withFallback(
      {
        createContext() {
          let out = [];
          const dec = new FZSTD.Decompress((chunk) => out.push(chunk));
          const ctxPath = path + ".createContext()";
          record("call", ctxPath, "-> handled (fzstd)");
          return withFallback(
            {
              decompress(buf) {
                out = [];
                const input = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
                dec.push(input);
                if (out.length === 1) return out[0];
                let len = 0;
                for (const c of out) len += c.length;
                const all = new Uint8Array(len);
                let at = 0;
                for (const c of out) {
                  all.set(c, at);
                  at += c.length;
                }
                return all;
              },
            },
            ctxPath,
          );
        },
      },
      path,
    );
    return zstdModule;
  }

  // Keyed by the call's label (with its first argument) or its plain path.
  const HANDLERS = new Map();
  if (HANDLING) {
    // Seen: supports("user_data_cache"), ("notifications"), ("vaapi"), …
    // A stub is truthy, which turned on desktop-only features; one of them
    // reads a cached token from the native side. Litecord supports none.
    HANDLERS.set("DiscordNative.features.supports", () => false);
    // Run 5: settings crashed after these returned stubs. They describe the
    // OS Litecord runs on (filled in by Litecord), not Discord's client.
    // getMainArgvSync is iterated ("is not iterable"): Litecord passes none.
    const sys = CONFIG.system || {};
    HANDLERS.set("DiscordNative.processUtils.getMainArgvSync", () => []);
    if (sys.arch) HANDLERS.set("DiscordNative.app.getAppArch", () => sys.arch);
    if (FZSTD && typeof FZSTD.Decompress === "function") {
      const p = 'DiscordNative.nativeModules.requireModule("discord_zstd")';
      HANDLERS.set(p, () => zstd(p));
    }
  }

  // ------------------------------------------------------------ the Proxy
  const assigned = new Map(); // path -> value the app stored
  const nodes = new Map(); // path -> Proxy (stable identity per path)

  const isAbsent = (path) => ABSENT.some((p) => path === p || path.startsWith(p + "."));

  // Label for a call result: the first argument when it is a short,
  // identifier-like string (e.g. a module name), so different requests get
  // different paths: `….requireModule("x")` vs `….requireModule("y")`.
  function callLabel(path, args) {
    const a = args[0];
    const safe =
      typeof a === "string" && SAFE_STRING.test(a) && !LOOKS_SECRET.test(a) && a.length > 0;
    return path + "(" + (safe ? JSON.stringify(a) : "") + ")";
  }

  // `isCallResult`: the node stands for what a stubbed call returned. Those
  // are awaitable (many native APIs return promises, and the app calls
  // `.then` on them directly) and resolve to a plain stub. Property stubs are
  // not thenable, so `await DiscordNative.x` doesn't loop.
  function node(path, isCallResult) {
    let p = nodes.get(path);
    if (p) return p;
    const target = function () {};
    p = new Proxy(target, {
      get(t, prop) {
        if (typeof prop === "symbol") {
          if (prop === Symbol.toPrimitive) return () => "";
          return undefined;
        }
        if (prop === "then") {
          if (!isCallResult) return undefined;
          return (onFulfilled, onRejected) => {
            record("await", path);
            return Promise.resolve(node(path + ".<resolved>")).then(onFulfilled, onRejected);
          };
        }
        // Not JSON-able, prints as "".
        if (prop === "toJSON") return undefined;
        if (prop === "toString" || prop === "valueOf") return () => "";
        const sub = path + "." + prop;
        if (assigned.has(sub)) {
          record("get", sub, "(stored value)");
          return assigned.get(sub);
        }
        if (isAbsent(sub)) {
          record("get", sub, "-> undefined (absent)");
          return undefined;
        }
        record("get", sub);
        return node(sub, false);
      },
      set(t, prop, value) {
        const sub = path + "." + String(prop);
        assigned.set(sub, value);
        record("set", sub, describe(value, 0));
        return true;
      },
      has(t, prop) {
        const sub = path + "." + String(prop);
        const present = !isAbsent(sub);
        record("has", sub, present ? "-> true" : "-> false (absent)");
        return present;
      },
      deleteProperty(t, prop) {
        const sub = path + "." + String(prop);
        assigned.delete(sub);
        record("delete", sub);
        return true;
      },
      ownKeys(t) {
        record("keys", path);
        return Reflect.ownKeys(t);
      },
      apply(t, thisArg, args) {
        const sub = callLabel(path, args);
        if (isAbsent(sub) || isAbsent(path + "()")) {
          // Like a real missing native module: the call throws.
          record("call", path, argList(args) + " -> throws (absent)");
          throw new Error("Litecord shim: " + sub + " is not available");
        }
        const handler = HANDLERS.get(sub) || HANDLERS.get(path);
        if (handler) {
          record("call", sub, "-> handled");
          return handler(args);
        }
        record("call", path, argList(args));
        return node(sub, true);
      },
      construct(t, args) {
        record("new", path, argList(args));
        return node("new " + path, false);
      },
    });
    nodes.set(path, p);
    return p;
  }

  // --------------------------------------------------- WebRTC fallback probe
  // Records (counts only, no SDP, no device names) whether the app uses the
  // browser's WebRTC, so voice with the shim on can be compared with off.
  record(
    "webrtc",
    "RTCPeerConnection",
    typeof window.RTCPeerConnection === "function" ? "available" : "MISSING in this webview",
  );
  try {
    if (typeof window.RTCPeerConnection === "function") {
      const Orig = window.RTCPeerConnection;
      window.RTCPeerConnection = new Proxy(Orig, {
        construct(t, args, nt) {
          record("webrtc", "RTCPeerConnection", "created");
          return Reflect.construct(t, args, nt);
        },
      });
    }
    const md = navigator.mediaDevices;
    for (const name of ["getUserMedia", "getDisplayMedia"]) {
      if (md && typeof md[name] === "function") {
        const orig = md[name].bind(md);
        md[name] = (c) => {
          const kinds = c ? "{audio:" + !!c.audio + ",video:" + !!c.video + "}" : "()";
          record("webrtc", "navigator.mediaDevices." + name, kinds);
          return orig(c);
        };
      }
    }
  } catch (e) {
    console.warn(PREFIX, "WebRTC probe not installed:", e);
  }

  // Uncaught errors after the shim is on are usually the app tripping over a
  // stub; keep only the first line of the message.
  const firstLine = (s) => String(s || "").split("\n")[0].slice(0, 160);
  window.addEventListener("error", (e) => record("error", firstLine(e.message)));
  window.addEventListener("unhandledrejection", (e) =>
    record("rejection", firstLine(e.reason && (e.reason.message || e.reason))),
  );

  // ------------------------------------------------------------- install
  // Safety net: with DiscordNative defined, Discord runs in desktop mode and
  // may never finish starting (it needs real native modules). If that
  // happened on the previous load in this window, stay in browser mode until
  // Litecord is restarted, so the window isn't left blank.
  const SKIP_KEY = "litecord-shim-skip";
  const BOOT_TIMEOUT_MS = 30000;
  const MIN_ELEMENTS = 50;
  let skip = false;
  try {
    skip = sessionStorage.getItem(SKIP_KEY) === "1";
  } catch (_) {}
  if (skip) {
    record("shim", "skipped", "Discord did not start with the shim; browser mode until restart");
    return;
  }

  if (HANDLING && CONFIG.system) {
    const sys = CONFIG.system;
    // Plain values the app reads (seen: os.release, os.arch, os.appArch);
    // served like values the app stored itself. process.platform stays a
    // stub on purpose: run 6 showed a real "win32" switches on Windows-only
    // native paths (discord_media, discord_game_utils) and Discord no
    // longer starts.
    if (sys.release) assigned.set("DiscordNative.os.release", sys.release);
    if (sys.arch) {
      assigned.set("DiscordNative.os.arch", sys.arch);
      assigned.set("DiscordNative.os.appArch", sys.arch);
    }
  }
  window.DiscordNative = node("DiscordNative", false);

  // Handler mode reports discord_voice missing on purpose, so Discord shows
  // a red notice bar saying the installation is corrupt (runs 4-5). Hide
  // only that bar: elements whose class names it a notice and whose own
  // text mentions a corrupt installation. Nothing else on the page is read.
  if (HANDLING) {
    const CORRUPT = /corrupt/i;
    let pending = false;
    const sweep = () => {
      pending = false;
      for (const el of document.querySelectorAll('[class*="notice_"]')) {
        if (el.dataset.litecordHidden) continue;
        if (CORRUPT.test(el.textContent || "")) {
          el.dataset.litecordHidden = "1";
          el.style.setProperty("display", "none", "important");
          record("shim", "hid notice", "corrupt-installation bar");
        }
      }
    };
    new MutationObserver(() => {
      if (!pending) {
        pending = true;
        requestAnimationFrame(sweep);
      }
    }).observe(document, { childList: true, subtree: true }); // no <html> yet at injection
  }
  record(
    "shim",
    "installed",
    "mode=" + CONFIG.mode + (ABSENT.length ? " absent=" + ABSENT.join("|") : ""),
  );

  setTimeout(() => {
    const root = document.getElementById("app-mount");
    const count = root ? root.getElementsByTagName("*").length : 0;
    if (count >= MIN_ELEMENTS) {
      record("shim", "boot ok", "elements=" + count);
      return;
    }
    record("shim", "boot failed", "elements=" + count + "; reloading without the shim");
    flush();
    try {
      sessionStorage.setItem(SKIP_KEY, "1");
    } catch (_) {
      return;
    }
    setTimeout(() => location.reload(), 1000);
  }, BOOT_TIMEOUT_MS);
})();
