// Litecord mod bridge. Injected before any mod, only when mods are on, and
// only on https://discord.com pages (see src-tauri/src/mods.rs).
//
// It gives mods what their usual injectors give them:
// - userscripts: GM_xmlhttpRequest, GM_addStyle, GM_info, unsafeWindow
//   (enough for Vencord's Vencord.user.js build);
// - Corrode: window.CorrodeNative (injector API 1: name, version, storage,
//   fetchText, relaunch).
// It never reads or sends Discord messages or tokens. mods_fetch refuses
// Discord's own servers.
(() => {
  const config = /*LITECORD_MODS_CONFIG*/ null;
  if (!config || window.__litecordMods) return;

  const ipc = window.__TAURI_INTERNALS__;
  const invoke = (cmd, args) =>
    ipc && typeof ipc.invoke === "function"
      ? ipc.invoke(cmd, args)
      : Promise.reject(new Error("Litecord IPC is unavailable"));

  const log = (...a) => console.log("%c[Litecord mods]", "color:#e8743b", ...a);

  // ---- bytes <-> base64 --------------------------------------------------
  const toBase64 = (bytes) => {
    let s = "";
    for (let i = 0; i < bytes.length; i += 0x8000) {
      s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return btoa(s);
  };
  const fromBase64 = (b64) => {
    const s = atob(b64 || "");
    const out = new Uint8Array(s.length);
    for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
    return out;
  };

  // Any fetch-style body (string, Blob, FormData, URLSearchParams, buffers)
  // to bytes plus the Content-Type the browser would send with it.
  const encodeBody = async (data, method) => {
    if (data == null || method === "GET" || method === "HEAD") return {};
    const req = new Request("https://litecord.invalid/", { method: "POST", body: data });
    const bytes = new Uint8Array(await req.arrayBuffer());
    return { body: toBase64(bytes), contentType: req.headers.get("content-type") };
  };

  const fetchRaw = async ({ url, method = "GET", headers = {}, data, timeout }) => {
    const abs = new URL(url, location.href).href;
    const m = String(method).toUpperCase();
    const hdrs = {};
    for (const [k, v] of Object.entries(headers || {})) hdrs[k] = String(v);
    const { body, contentType } = await encodeBody(data, m);
    if (contentType && !Object.keys(hdrs).some((k) => k.toLowerCase() === "content-type")) {
      hdrs["Content-Type"] = contentType;
    }
    const r = await invoke("mods_fetch", {
      request: { url: abs, method: m, headers: hdrs, body: body || null, timeoutMs: timeout || null },
    });
    return { ...r, bytes: fromBase64(r.body) };
  };

  // ---- Greasemonkey layer ------------------------------------------------
  const addStyle = (css, id) => {
    const style = document.createElement("style");
    if (id) style.id = id;
    style.textContent = css;
    const put = () => (document.head || document.documentElement).appendChild(style);
    if (document.head || document.documentElement) put();
    else document.addEventListener("DOMContentLoaded", put, { once: true });
    return style;
  };

  function GM_xmlhttpRequest(d) {
    let done = false;
    const call = (name, resp) => {
      try {
        if (typeof d[name] === "function") d[name].call(d, resp);
      } catch (e) {
        console.error(e);
      }
    };
    fetchRaw(d).then(
      (r) => {
        if (done) return;
        done = true;
        const type = r.headers.find(([k]) => k.toLowerCase() === "content-type")?.[1] || "";
        const text = () => new TextDecoder().decode(r.bytes);
        let response;
        switch ((d.responseType || "").toLowerCase()) {
          case "blob":
            response = new Blob([r.bytes], { type });
            break;
          case "arraybuffer":
            response = r.bytes.buffer;
            break;
          case "json":
            try {
              response = JSON.parse(text());
            } catch {
              response = null;
            }
            break;
          default:
            response = text();
        }
        const resp = {
          readyState: 4,
          status: r.status,
          statusText: r.statusText,
          responseHeaders: r.headers.map(([k, v]) => `${k}: ${v}`).join("\r\n"),
          response,
          get responseText() {
            return text();
          },
          finalUrl: r.finalUrl,
          context: d.context,
        };
        call("onreadystatechange", resp);
        call("onload", resp);
        call("onloadend", resp);
      },
      (err) => {
        if (done) return;
        done = true;
        const msg = String(err && err.message ? err.message : err);
        const resp = { readyState: 4, status: 0, statusText: msg, error: msg, responseHeaders: "", response: null, responseText: "", finalUrl: d.url, context: d.context };
        call(/timed? ?out/i.test(msg) ? "ontimeout" : "onerror", resp);
        call("onloadend", resp);
      },
    );
    return {
      abort() {
        if (done) return;
        done = true;
        call("onabort", { readyState: 4, status: 0 });
      },
    };
  }

  const gm = (info) => {
    const GM_info = {
      script: { name: info.name, version: info.version },
      scriptHandler: "Litecord",
      version: config.version,
    };
    const GM_addStyle = (css) => addStyle(css);
    const GM = {
      info: GM_info,
      addStyle: async (css) => GM_addStyle(css),
      xmlHttpRequest: (d) =>
        new Promise((resolve, reject) => {
          GM_xmlhttpRequest({ ...d, onload: (r) => (d.onload?.(r), resolve(r)), onerror: (r) => (d.onerror?.(r), reject(r)) });
        }),
    };
    return { GM_xmlhttpRequest, GM_addStyle, GM_info, GM };
  };

  // ---- CorrodeNative -----------------------------------------------------
  // Storage reads must be synchronous, so they come from a snapshot taken at
  // start-up; writes go to the file and to an overlay in sessionStorage, so a
  // page reload sees them before the next restart.
  const OVERLAY = "litecord-mods-storage-overlay";
  const store = new Map(Object.entries(config.storage || {}));
  try {
    const overlay = JSON.parse(sessionStorage.getItem(OVERLAY) || "{}");
    for (const [k, v] of Object.entries(overlay)) {
      if (v === null) store.delete(k);
      else store.set(k, v);
    }
  } catch {}
  const remember = (key, value) => {
    try {
      const overlay = JSON.parse(sessionStorage.getItem(OVERLAY) || "{}");
      overlay[key] = value;
      sessionStorage.setItem(OVERLAY, JSON.stringify(overlay));
    } catch {}
  };

  if (!("CorrodeNative" in window)) {
    Object.defineProperty(window, "CorrodeNative", {
      configurable: true,
      value: Object.freeze({
        name: "Litecord",
        version: config.version,
        storage: Object.freeze({
          get: (key) => (store.has(String(key)) ? store.get(String(key)) : null),
          set: (key, value) => {
            key = String(key);
            value = String(value);
            store.set(key, value);
            remember(key, value);
            invoke("mods_storage_set", { key, value }).catch((e) => log("storage set failed", e));
          },
          delete: (key) => {
            key = String(key);
            store.delete(key);
            remember(key, null);
            invoke("mods_storage_delete", { key }).catch((e) => log("storage delete failed", e));
          },
          keys: () => [...store.keys()],
        }),
        fetchText: async (url) => {
          const r = await fetchRaw({ url });
          if (r.status < 200 || r.status >= 300) throw new Error(`HTTP ${r.status} for ${url}`);
          return new TextDecoder().decode(r.bytes);
        },
        relaunch: () => {
          invoke("mods_relaunch", {}).catch(() => location.reload());
        },
      }),
    });
  }

  // ---- shared helpers for the per-mod scripts ----------------------------
  const started = [];
  Object.defineProperty(window, "__litecordMods", {
    configurable: false,
    enumerable: false,
    value: Object.freeze({
      version: config.version,
      mods: Object.freeze([...(config.mods || [])]),
      started: (name) => started.push(name),
      loaded: () => [...started],
      gm,
      addStyle: (name, css) => {
        const add = () => {
          const id = "litecord-mod-" + name.replace(/[^\w.-]/g, "_");
          if (!document.getElementById(id)) addStyle(css, id);
        };
        if (document.readyState === "loading") {
          document.addEventListener("DOMContentLoaded", add, { once: true });
        } else {
          add();
        }
        started.push(name);
      },
    }),
  });

  log(`mods folder: ${config.mods.length ? config.mods.join(", ") : "(empty)"}`);
})();
