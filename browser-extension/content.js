// Open in Litecord: hands Discord invite pages (and Discord links you follow
// from other sites) to the Litecord app through its discord:// link handler.
//
// It only reads the page address and document.referrer. It never reads the
// page, your messages or your login, and it sends nothing anywhere.
(() => {
  "use strict";

  const path = location.pathname;
  const isInvite = /^\/invite\/[^/]+/.test(path);

  // Channel and event links: only when you came from another site. If you
  // use Discord in this browser, moving around inside it stays here.
  let fromOtherSite = false;
  try {
    const ref = document.referrer ? new URL(document.referrer).hostname : "";
    fromOtherSite = ref !== "" && !/(^|\.)discord(app)?\.(com|gg)$/.test(ref);
  } catch (_) {
    fromOtherSite = false;
  }
  if (!isInvite && !fromOtherSite) return;

  const target = "discord://-" + path + location.search;
  const triedKey = "litecord-tried:" + path;
  // chrome.* with callbacks works in Chromium browsers and Firefox.
  const storage = chrome.storage.local;

  function open() {
    try {
      sessionStorage.setItem(triedKey, "1");
    } catch (_) {}
    location.href = target;
  }

  function banner(auto) {
    const host = document.createElement("div");
    host.style.cssText =
      "position:fixed;z-index:2147483647;left:50%;bottom:24px;transform:translateX(-50%);";
    const root = host.attachShadow({ mode: "closed" });
    root.innerHTML = `
      <style>
        .b{font:14px/1.4 system-ui,sans-serif;color:#f2f3f5;background:#1e1f22;
           border:1px solid #3f4147;border-radius:10px;padding:12px 14px;
           box-shadow:0 8px 24px rgba(0,0,0,.4);display:flex;gap:10px;
           align-items:center;flex-wrap:wrap;max-width:min(92vw,560px)}
        button{font:inherit;border:0;border-radius:6px;padding:6px 12px;cursor:pointer}
        .go{background:#5865f2;color:#fff}.stay{background:#4e5058;color:#fff}
        label{display:flex;gap:6px;align-items:center;color:#b5bac1;font-size:12px}
      </style>
      <div class="b">
        <span>${auto ? "Opening in Litecord…" : "Open this in Litecord?"}</span>
        <button class="go">Open in Litecord</button>
        <button class="stay">Stay in browser</button>
        <label><input type="checkbox" class="auto"> Open automatically</label>
      </div>`;
    root.querySelector(".auto").checked = auto;
    root.querySelector(".go").addEventListener("click", open);
    root.querySelector(".stay").addEventListener("click", () => host.remove());
    root.querySelector(".auto").addEventListener("change", (e) => {
      storage.set({ auto: e.target.checked });
    });
    (document.body || document.documentElement).appendChild(host);
  }

  storage.get({ auto: true }, (prefs) => {
    let tried = false;
    try {
      tried = sessionStorage.getItem(triedKey) === "1";
    } catch (_) {}
    // Try once per page per tab, so "Stay in browser" and reloads don't loop.
    const auto = prefs.auto && !tried;
    if (auto) open();
    const show = () => banner(auto);
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", show, { once: true });
    } else {
      show();
    }
  });
})();
