// Run with: node --test tests/extensions-popover.test.cjs
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "..", "ui", "chrome.js"), "utf8");

function extract(name) {
  const start = source.indexOf("  function " + name + "(");
  assert.notEqual(start, -1, "missing function " + name);
  const end = source.indexOf("\n  }\n", start);
  assert.notEqual(end, -1);
  return source.slice(start, end + 4);
}

const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({
  "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"
}[c]));

function classes() {
  const set = new Set();
  return {
    add: (x) => set.add(x),
    remove: (x) => set.delete(x),
    contains: (x) => set.has(x),
  };
}

function element() {
  const listeners = {};
  return {
    hidden: false,
    innerHTML: "",
    scrollTop: 0,
    style: {},
    classList: classes(),
    attributes: {},
    getAttribute(k) { return k === "id" ? null : (this.attributes[k] ?? null); },
    setAttribute(k, v) { this.attributes[k] = v; },
    appendChild() {},
    addEventListener(type, fn) { (listeners[type] ||= []).push(fn); },
    fire(type, event = {}) { for (const fn of listeners[type] || []) fn(event); },
    querySelector(sel) {
      return sel === ".ext-pop-row" && this.innerHTML.includes('class="ext-pop-row"') ? {} : null;
    },
  };
}

function environment(extensions) {
  const els = new Map();
  const $ = (sel) => {
    if (!els.has(sel)) els.set(sel, element());
    return els.get(sel);
  };
  const commands = [];
  const ctx = {
    $, esc, commands,
    TextEncoder,
    state: { extensions, private: false, extensionsCanInstall: true, pinned: false },
    ui: {},
    sendCmd(cmd, fields) { commands.push({ cmd, fields }); },
    sendIpc(cmd, fields) { commands.push({ cmd, fields }); },
    renderPinnedExtensions() {},
    renderSettings() {},
    renderShield() {},
    renderPasswordPopover() {},
    hideCtxSubmenu() {},
    clearPasswordPopoverSecrets() {},
    placePopover(pop) { pop.hidden = false; },
    syncOverlay() { commands.push({ cmd: "sync", open: !$("#extensions-pop").hidden }); },
    toggleWasOpen: { shield: false, menu: false, password: false, extensions: false, update: false },
    openPop: null,
    lastPopupUiKey: "",
    permissionEnglish: (p) => p,
    row: () => "",
    extCardIcon: null,
  };
  vm.createContext(ctx);
  const names = [
    "extIconHtml", "renderExtensionsPopover", "extensionVisibleInWindow",
    "renderExtensionsSettings", "closePopovers", "togglePopover", "bindToolbarToggle",
  ];
  vm.runInContext(names.map(extract).join("\n"), ctx);
  return { ctx, $, commands };
}

function extensions(n, icon = "") {
  return Array.from({ length: n }, (_, i) => ({
    id: String(i + 1).padStart(32, "0"),
    name: "Extension " + (i + 1),
    version: "1.0",
    manifest_version: 3,
    enabled: true,
    pinned: false,
    allow_private: i === 0,
    icon,
  }));
}

test("popover and settings list every extension as the installed list grows", () => {
  const { ctx, $, commands } = environment([]);
  for (let n = 1; n <= 12; n++) {
    ctx.state.extensions = extensions(n);
    ctx.renderExtensionsPopover();
    const html = $("#extensions-pop-body").innerHTML;
    assert.equal((html.match(/class="ext-pop-row"/g) || []).length, n);
    const settings = ctx.renderExtensionsSettings();
    assert.equal((settings.match(/class="card ext-card"/g) || []).length, n);
    for (const ext of ctx.state.extensions) {
      assert.ok(html.includes(ext.name + "</button>"));
      assert.ok(settings.includes(ext.name));
    }
  }
  $("#extensions-pop-body").scrollTop = 120;
  ctx.renderExtensionsPopover();
  assert.equal($("#extensions-pop-body").scrollTop, 120);

  ctx.state.private = true;
  ctx.renderExtensionsPopover();
  assert.equal(($("#extensions-pop-body").innerHTML.match(/class="ext-pop-row"/g) || []).length, 1);
  ctx.state.private = false;
  ctx.state.extensions[0].enabled = false;
  ctx.state.extensions[1].name = '<img src=x onerror="bad">';
  ctx.renderExtensionsPopover();
  const html = $("#extensions-pop-body").innerHTML;
  assert.equal((html.match(/class="ext-pop-row"/g) || []).length, 11);
  assert.ok(!html.includes("<img src=x"));
  assert.ok(html.includes("&lt;img"));
  assert.equal((ctx.renderExtensionsSettings().match(/class="card ext-card"/g) || []).length, 12);

  ctx.state.extensions = [];
  ctx.renderExtensionsPopover();
  assert.ok($("#extensions-pop-body").innerHTML.includes("No enabled extensions"));
  assert.equal(commands.length, 0);
});

test("extensions button opens directly and toggles with mouse and keyboard", () => {
  const { ctx, $, commands } = environment(extensions(3));
  const btn = $("#extensions-btn");
  const pop = $("#extensions-pop");
  pop.hidden = true;
  for (const id of ["#shield-pop", "#menu-pop", "#ctx-menu", "#password-pop", "#update-pop", "#ctx-submenu"]) $(id).hidden = true;
  ctx.bindToolbarToggle(btn, pop, "extensions");
  const mouseClick = () => {
    btn.fire("pointerdown", { button: 0 });
    btn.fire("click", { detail: 1, preventDefault() {}, stopPropagation() {} });
  };

  for (let i = 0; i < 6; i++) {
    commands.length = 0;
    mouseClick();
    assert.equal(pop.hidden, false);
    assert.deepEqual(commands.filter((c) => c.cmd === "sync"), [{ cmd: "sync", open: true }]);
    assert.ok(commands.some((c) => c.cmd === "GetExtensions"));
    mouseClick();
    assert.equal(pop.hidden, true);
  }

  // The floating popup may dismiss itself between pointerdown and click.
  mouseClick();
  btn.fire("pointerdown", { button: 0 });
  ctx.closePopovers();
  btn.fire("click", { detail: 1, preventDefault() {}, stopPropagation() {} });
  assert.equal(pop.hidden, true);
  mouseClick();
  assert.equal(pop.hidden, false);

  // An abandoned press must not affect a later keyboard activation.
  btn.fire("pointerdown", { button: 0 });
  btn.fire("pointerleave");
  ctx.closePopovers();
  btn.fire("click", { detail: 0, preventDefault() {}, stopPropagation() {} });
  assert.equal(pop.hidden, false);
  btn.fire("click", { detail: 0, preventDefault() {}, stopPropagation() {} });
  assert.equal(pop.hidden, true);
});

function iconEnvironment({ loaded = true, thumbnailLength = 100 } = {}) {
  const env = environment([]);
  const { ctx, $ } = env;
  const timers = [];
  const loaders = [];
  let refreshes = 0;

  class Copy {
    constructor() { this.items = []; }
    set innerHTML(html) {
      this.items = [];
      const re = /<(img|i)\b([^>]*)>/g;
      let m;
      this.rows = [...html.matchAll(/data-row="(\d+)"/g)].map((x) => x[1]);
      while ((m = re.exec(html))) {
        const src = /src="([^"]*)"/.exec(m[2]);
        if (m[1] === "img" && src) this.items.push(makeImage(this, src[1], m[2]));
        else this.items.push({ fallback: true });
      }
    }
    get innerHTML() {
      return this.rows.map((r, i) => {
        const img = this.items[i];
        return '<div data-row="' + r + '">' +
          (img.fallback ? "<i></i>" : '<img class="extension-icon-img" src="' + img.getAttribute("src") + '">') +
          "</div>";
      }).join("");
    }
    querySelectorAll() { return this.items.filter((x) => !x.fallback); }
  }
  function makeImage(parent, src, attrs) {
    return {
      complete: loaded,
      naturalWidth: loaded ? 128 : 0,
      naturalHeight: loaded ? 128 : 0,
      getAttribute(k) { return k === "src" ? src : null; },
      setAttribute(k, v) { if (k === "src") src = v; },
      replaceWith(node) { parent.items[parent.items.indexOf(this)] = { fallback: true }; },
    };
  }

  const list = extensions(8);
  const html = list.map((e, i) =>
    '<div data-row="' + i + '"><img class="extension-icon-img" src="data:image/png;base64,' +
    String(i) + "A".repeat(40000) + '"></div>'
  ).join("");
  const pop = new Copy();
  pop.innerHTML = html;
  pop.hidden = false;
  ctx.$ = (sel) => sel === "#extensions-pop" ? pop : $(sel);
  ctx.document = {
    createElement(tag) {
      if (tag === "canvas") {
        return {
          getContext() { return { drawImage() {} }; },
          toDataURL() { return "data:image/png;base64," + "T".repeat(thumbnailLength); },
        };
      }
      return new Copy();
    },
    createElementNS() { return element(); },
  };
  ctx.Image = class {
    constructor() {
      this.complete = false;
      this.naturalWidth = 0;
      this.naturalHeight = 0;
      loaders.push(this);
    }
  };
  ctx.setTimeout = (fn) => { timers.push(fn); return timers.length; };
  ctx.presentFloatingPopup = () => { refreshes++; };
  const start = source.indexOf("  const POPUP_PAYLOAD_BUDGET");
  const end = source.indexOf("  function floatingPopupSnapshot()");
  assert.ok(start >= 0 && end > start);
  vm.runInContext(source.slice(start, end), ctx);

  // Querying the source returns the same image objects.
  return {
    ctx, pop, html, timers, loaders,
    refreshes: () => refreshes,
    snapshot() {
      return ctx.compactExtensionsPopup({
        theme: { colors: {} },
        panels: [{ id: "extensions-pop", html: pop.innerHTML }],
      });
    },
  };
}

test("large extension icons are compacted without dropping popup rows", () => {
  const e = iconEnvironment();
  assert.ok(Buffer.byteLength(e.html) > 256 * 1024);
  const payload = e.snapshot();
  assert.ok(Buffer.byteLength(payload) < 96 * 1024);
  const panel = JSON.parse(payload).panels[0];
  assert.equal((panel.html.match(/data-row=/g) || []).length, 8);
  assert.equal((panel.html.match(/data:image\/png;base64,T+/g) || []).length, 8);
  assert.equal(e.pop.innerHTML, e.html, "the original icons remain unchanged");

  const small = { panels: [{ id: "extensions-pop", html: "<p>small</p>" }] };
  assert.equal(e.ctx.compactExtensionsPopup(small), JSON.stringify(small));
  const menu = { page_menu_token: 7, panels: [{ id: "ctx-menu", html: "menu" }] };
  assert.equal(e.ctx.compactExtensionsPopup(menu), JSON.stringify(menu));
});

test("unloaded icons refresh the popup and excessive icons fall back without losing rows", () => {
  const e = iconEnvironment({ loaded: false });
  const first = JSON.parse(e.snapshot()).panels[0].html;
  assert.equal((first.match(/data-row=/g) || []).length, 8);
  assert.equal(e.loaders.length, 8);
  for (const loader of e.loaders) {
    loader.complete = true;
    loader.naturalWidth = 64;
    loader.naturalHeight = 64;
    loader.onload();
  }
  assert.equal(e.timers.length, 1);
  e.timers[0]();
  assert.equal(e.refreshes(), 1);
  assert.equal((JSON.parse(e.snapshot()).panels[0].html.match(/base64,T+/g) || []).length, 8);

  const large = iconEnvironment({ thumbnailLength: 20000 });
  const payload = large.snapshot();
  assert.ok(Buffer.byteLength(payload) < 96 * 1024);
  const html = JSON.parse(payload).panels[0].html;
  assert.equal((html.match(/data-row=/g) || []).length, 8);
  assert.ok(html.includes("<i></i>"));
});
