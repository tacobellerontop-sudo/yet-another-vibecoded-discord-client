/*
 * Litecord: window buttons inside Discord's own top bar.
 *
 * The native title bar is switched off (src-tauri/src/titlebar.rs), and this
 * script puts minimize / maximize / close at the right end of Discord's top
 * bar and makes the bar's empty space drag the window.
 *
 * The buttons live in their own shadow root next to Discord's app, not inside
 * it, so Discord re-rendering the bar can't remove them. Discord's bar only
 * gets a marker attribute, which reserves space for the buttons.
 *
 * Modes, reported to Rust whenever they change:
 *   bar     Discord's top bar was found; the buttons sit in it.
 *   strip   No top bar on this page (login, loading screen); the buttons
 *           float in the top right corner next to a small drag area.
 *   native  Discord is open but its top bar can't be found, e.g. after a
 *           redesign; the normal title bar comes back and ours is removed.
 */
(() => {
  const host = location.hostname;
  if (host !== "discord.com" && !host.endsWith(".discord.com")) return;
  if (window.top !== window) return;

  const config = /*LITECORD_CONFIG*/ null || { nativeDrag: false };
  const BUTTON_WIDTH = 40;
  const DEFAULT_HEIGHT = 32;
  /** How long Discord may go without a top bar before `native`. */
  const MISSING_MS = 20000;
  const BAR = "data-litecord-bar";
  const TRAILING = "data-litecord-bar-trailing";
  const NOT_DRAGGABLE =
    'a, button, input, textarea, select, [role="button"], [tabindex], [contenteditable="true"]';

  const invoke = (action) => {
    const ipc = window.__TAURI_INTERNALS__;
    if (!ipc || typeof ipc.invoke !== "function") return Promise.resolve(false);
    return ipc.invoke("titlebar", { action }).catch((e) => {
      console.warn("[litecord] title bar:", e);
      return false;
    });
  };

  // ---- Our buttons ----

  const root = document.createElement("div");
  root.id = "litecord-titlebar";
  const shadow = root.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = `
    :host {
      all: initial;
      position: fixed; top: 0; right: 0; z-index: 2147483647;
      display: flex; height: ${DEFAULT_HEIGHT}px;
      -webkit-app-region: no-drag; app-region: no-drag;
    }
    .grip { display: none; width: 160px; -webkit-app-region: drag; app-region: drag; }
    :host([data-mode="strip"]) .grip { display: block; }
    button {
      all: unset;
      display: flex; align-items: center; justify-content: center;
      width: ${BUTTON_WIDTH}px; height: 100%;
      color: var(--interactive-normal, #949ba4);
      -webkit-app-region: no-drag; app-region: no-drag;
    }
    button:hover { background: rgba(128, 132, 142, 0.25); color: var(--interactive-hover, #80848e); }
    button:active { background: rgba(128, 132, 142, 0.4); }
    button.close:hover { background: #da373c; color: #fff; }
    button.close:active { background: #a12829; color: #fff; }
    svg { width: 10px; height: 10px; fill: none; stroke: currentColor; pointer-events: none; }
    .restore { display: none; }
    :host([data-maximized]) svg.restore { display: block; }
    :host([data-maximized]) svg.maximize { display: none; }
  `;

  // Built with DOM calls, not innerHTML, which Trusted Types can forbid.
  const icon = (d, className = "") => {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 10 10");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("class", className);
    const path = document.createElementNS(ns, "path");
    path.setAttribute("d", d);
    svg.append(path);
    return svg;
  };
  const button = (action, label, ...icons) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = action;
    b.tabIndex = -1; // like native title bar buttons
    b.setAttribute("aria-label", label);
    b.append(...icons);
    b.addEventListener("click", () => invoke(action).then(showMaximized));
    return b;
  };
  const grip = document.createElement("div");
  grip.className = "grip";
  const maximizeButton = button(
    "maximize",
    "Maximize",
    icon("M.5.5h9v9h-9z", "maximize"),
    icon("M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2", "restore"),
  );
  shadow.append(
    style,
    grip,
    button("minimize", "Minimize", icon("M0 5h10")),
    maximizeButton,
    button("close", "Close", icon("M0 0l10 10M10 0L0 10")),
  );

  function showMaximized(maximized) {
    root.toggleAttribute("data-maximized", maximized === true);
    maximizeButton.setAttribute("aria-label", maximized === true ? "Restore" : "Maximize");
  }

  // The window can also be maximized with the keyboard or by snapping it.
  let resizeTimer = 0;
  window.addEventListener("resize", () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => invoke("state").then(showMaximized), 100);
  });

  // ---- Discord's top bar ----

  const pageStyle = document.createElement("style");
  pageStyle.id = "litecord-titlebar-style";
  pageStyle.textContent = `
    [${BAR}] { -webkit-app-region: drag; app-region: drag; }
    [${BAR}] :is(${NOT_DRAGGABLE}) { -webkit-app-region: no-drag; app-region: no-drag; }
    [${TRAILING}] { margin-right: ${BUTTON_WIDTH * 3}px !important; }
    [${BAR}] [class*="winButtons_"] { display: none !important; }
  `;

  /**
   * Discord's class names end in a generated hash, e.g. `bar_c38106` with
   * `trailing_c38106` inside. The hash changes, so match on the pair sharing
   * one, in a thin full-width element at the top of the window.
   */
  function findBar() {
    for (const trailing of document.querySelectorAll('[class*="trailing_"]')) {
      const hash = /(?:^|\s)trailing(_[\w-]+)/.exec(trailing.getAttribute("class"))?.[1];
      const bar = hash && trailing.closest(`.${CSS.escape("bar" + hash)}`);
      if (!bar) continue;
      const r = bar.getBoundingClientRect();
      const thin = r.height >= 16 && r.height <= 80;
      if (thin && r.top < 8 && r.width > window.innerWidth * 0.6) return { bar, trailing };
    }
    return null;
  }

  let current = null;
  let mode = "";
  let missingSince = performance.now();

  function setMode(next) {
    if (mode === next) return;
    mode = next;
    root.dataset.mode = next;
    invoke(next).then(showMaximized);
  }

  function unmark() {
    current?.bar.removeAttribute(BAR);
    current?.trailing.removeAttribute(TRAILING);
    current = null;
  }

  function update() {
    // A full-screen video covers everything; keep things as they are.
    if (document.fullscreenElement) return;

    const found = findBar();
    if (found?.trailing !== current?.trailing || found?.bar !== current?.bar) {
      unmark();
      current = found;
      current?.bar.setAttribute(BAR, "");
      current?.trailing.setAttribute(TRAILING, "");
    }
    const inApp = /^\/(app|channels)(\/|$)/.test(location.pathname);
    if (found || !inApp) missingSince = performance.now();

    if (found) setMode("bar");
    else if (performance.now() - missingSince > MISSING_MS) setMode("native");
    else if (mode !== "native" || !inApp) setMode("strip");

    if (mode === "native") {
      root.remove();
      return;
    }
    const height = found ? found.bar.getBoundingClientRect().bottom : DEFAULT_HEIGHT;
    root.style.height = `${height}px`;
    if (!pageStyle.isConnected) document.documentElement.append(pageStyle);
    if (!root.isConnected) document.documentElement.append(root);
  }

  // WebView2 drags natively through `app-region`. Elsewhere, ask Rust.
  if (!config.nativeDrag) {
    let press = null;
    window.addEventListener(
      "mousedown",
      (e) => {
        if (e.button !== 0) return;
        const path = e.composedPath();
        const target = path[0];
        const onGrip = path.includes(root) && mode === "strip" && e.clientX < window.innerWidth - BUTTON_WIDTH * 3;
        const onBar =
          current?.bar.contains(target) && target instanceof Element && !target.closest(NOT_DRAGGABLE);
        if (!onGrip && !onBar) return;
        e.preventDefault();
        press = e.detail === 1 ? { x: e.screenX, y: e.screenY } : null;
        if (e.detail === 2) invoke("maximize").then(showMaximized);
      },
      true,
    );
    // Drag only once the pointer moves. The window manager takes over the
    // pointer, which would swallow double clicks, and after a quick click it
    // would leave the window stuck to a released pointer.
    window.addEventListener(
      "mousemove",
      (e) => {
        if (!press) return;
        if (!(e.buttons & 1)) press = null;
        else if (Math.hypot(e.screenX - press.x, e.screenY - press.y) > 3) {
          press = null;
          invoke("drag");
        }
      },
      true,
    );
  }

  const start = () => {
    const loop = () => {
      try {
        update();
      } finally {
        setTimeout(loop, mode === "bar" ? 1000 : 300);
      }
    };
    loop();
  };
  if (document.documentElement) start();
  else document.addEventListener("DOMContentLoaded", start, { once: true });
})();
