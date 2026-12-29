/*!
 * Oxide Browser — floating popup UI
 * Renders toolbar popovers and tab context menus above the live page.
 * Talks to Rust through window.ipc; never loads remote content.
 */
(function () {
  "use strict";

  // Oxide's own UI never shows the engine's stock right-click menu (Edge's on
  // Windows). Text fields keep it so Cut/Copy/Paste stay available there.
  document.addEventListener("contextmenu", (e) => {
    const t = e.target;
    const editable = t && t.closest && t.closest("input, textarea, [contenteditable=''], [contenteditable='true']");
    if (!editable) e.preventDefault();
  }, true);


  const root = document.getElementById("popup-root");
  let hideSubTimer = null;

  function send(msg) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(msg));
    }
  }

  function applyTheme(theme) {
    if (!theme || !theme.colors) return;
    const tokens = [
      ["bg", "--bg"], ["surface", "--surface"], ["surface_2", "--surface-2"],
      ["deep", "--deep"], ["border", "--border"], ["text", "--text"],
      ["muted", "--muted"], ["accent", "--accent"], ["accent_2", "--accent-2"],
      ["olive", "--olive"]
    ];
    tokens.forEach(([key, cssVar]) => {
      const hex = theme.colors[key];
      if (typeof hex === "string" && /^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(hex)) {
        document.documentElement.style.setProperty(cssVar, hex);
      }
    });
  }

  function findInRoot(id) {
    if (!id) return null;
    if (root.id === id) return root;
    return root.querySelector("#" + (window.CSS && CSS.escape ? CSS.escape(id) : id));
  }

  function isPasswordInput(inp) {
    return !!(inp && String(inp.type || "").toLowerCase() === "password");
  }

  function clearSecrets() {
    root.querySelectorAll("input").forEach((inp) => {
      if ("value" in inp) inp.value = "";
    });
    root.innerHTML = "";
  }

  function render(payload) {
    if (!payload) return;
    applyTheme(payload.theme);
    const keep = {};
    root.querySelectorAll("input").forEach((inp) => {
      if (inp.id && !isPasswordInput(inp)) keep[inp.id] = inp.value;
    });
    root.innerHTML = "";
    (payload.panels || []).forEach((panel) => {
      const el = document.createElement("div");
      el.className = panel.className || "popover";
      el.dataset.panel = panel.id || "";
      el.setAttribute("role", panel.role || "menu");
      el.innerHTML = panel.html || "";
      el.style.left = (Number(panel.left) || 0) + "px";
      el.style.top = (Number(panel.top) || 0) + "px";
      if (panel.width) el.style.width = panel.width + "px";
      if (panel.minWidth) el.style.minWidth = panel.minWidth + "px";
      root.appendChild(el);
    });
    const authoritative = {};
    (payload.inputs || []).forEach((item) => {
      const inp = item && item.id ? findInRoot(item.id) : null;
      if (inp && "value" in inp) {
        inp.value = item.value || "";
        authoritative[item.id] = true;
      }
    });
    Object.keys(keep).forEach((id) => {
      if (authoritative[id]) return;
      const inp = findInRoot(id);
      if (inp && "value" in inp && !isPasswordInput(inp) && keep[id] && !inp.value) inp.value = keep[id];
    });
    const focusId = payload.focus;
    if (focusId) {
      const focusEl = findInRoot(focusId);
      if (focusEl && focusEl.focus) setTimeout(() => focusEl.focus(), 0);
    }
  }

  function describeClick(target) {
    const el = target.closest("button, .switch, .color-dot, [data-fill], [data-ctx], [data-bm], [data-action], input, label");
    if (!el) return null;
    const clickable = el.closest("button, .switch, .color-dot, [data-fill]") || el;
    return {
      cmd: "PopupClick",
      id: clickable.id || "",
      data_ctx: clickable.dataset.ctx || "",
      data_bm: clickable.dataset.bm || "",
      data_action: clickable.dataset.action || "",
      data_id: clickable.dataset.id || "",
      data_group: clickable.dataset.group || "",
      data_fill: clickable.dataset.fill || "",
      data_color: clickable.dataset.color || ""
    };
  }

  root.addEventListener("click", (e) => {
    if (!e.target.closest(".popover")) {
      send({ cmd: "PopupDismiss" });
      return;
    }
    const msg = describeClick(e.target);
    if (!msg) return;
    if (e.target.closest("input")) return;
    e.preventDefault();
    send(msg);
  });

  root.addEventListener("input", (e) => {
    if (!e.target || !e.target.id) return;
    send({ cmd: "PopupInput", id: e.target.id, value: e.target.value || "" });
  });

  document.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    if (mod) {
      const k = String(e.key || "").toLowerCase();
      if (k === "tab" || k === "l" || k === "t" || k === "w" || k === "k" || k === "f" || /^[1-9]$/.test(e.key)) {
        e.preventDefault();
        send({ cmd: "PopupDismiss" });
        return;
      }
    }
    if (e.key === "Escape" || e.key === "Enter" || e.key === "ArrowRight" || e.key === "ArrowLeft") {
      const active = document.activeElement;
      if (e.key === "Enter" && active && active.closest && active.closest("button")) {
        const msg = describeClick(active);
        if (msg) send(msg);
        e.preventDefault();
        return;
      }
      send({
        cmd: "PopupKey",
        key: e.key,
        id: active && active.id ? active.id : ""
      });
      if (e.key === "Escape" || e.key === "Enter") e.preventDefault();
    }
  });

  root.addEventListener("mouseover", (e) => {
    const parent = e.target.closest("[data-ctx='tab-delete-multiple']");
    if (parent) {
      clearTimeout(hideSubTimer);
      send({ cmd: "PopupHover", target: "delete-multiple" });
      return;
    }
    if (e.target.closest("#popup-root [data-panel='ctx-submenu']")) {
      clearTimeout(hideSubTimer);
      send({ cmd: "PopupHover", target: "submenu" });
      return;
    }
    if (e.target.closest("[data-panel='ctx-menu'] .menu-item, [data-panel='ctx-menu'] .menu-sep, [data-panel='ctx-menu'] .menu-label")) {
      clearTimeout(hideSubTimer);
      hideSubTimer = setTimeout(() => send({ cmd: "PopupHover", target: "hide-submenu" }), 180);
    }
  });

  root.addEventListener("mouseleave", () => {
    clearTimeout(hideSubTimer);
    hideSubTimer = setTimeout(() => send({ cmd: "PopupHover", target: "hide-submenu" }), 180);
  });

  window.__OXIDE_POPUP__ = function (ev) {
    if (!ev || typeof ev !== "object") return;
    if (ev.event === "PopupRender") render(ev.payload || ev);
    else if (ev.event === "PopupTheme") applyTheme(ev.theme || ev);
    else if (ev.event === "PopupClear") clearSecrets();
  };

  send({ cmd: "PopupReady" });
})();
