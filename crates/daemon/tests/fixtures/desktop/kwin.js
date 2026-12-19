// Mock KWin and Plasma script hosts for the desktop tool contract tests.
//
// Usage: node kwin.js kwin|plasma STATE_JSON SCRIPT_FILE
// Runs a real KWin or Plasma shell script in a sandbox whose `workspace`,
// `KWin`, `callDBus`, `panels()`, `print` and friends are backed by the
// synthetic desktop in STATE_JSON (owned by services.py), then writes the
// changed state back and prints {"calls": [...], "printed": "..."} on stdout.
// No real compositor or shell is touched. Geometry changes apply at once, so
// tests read back the resulting state independently of the tool's reply.
"use strict";
const fs = require("fs");
const vm = require("vm");
const [mode, statePath, scriptPath] = process.argv.slice(2);
const state = JSON.parse(fs.readFileSync(statePath, "utf8"));
const source = fs.readFileSync(scriptPath, "utf8");
const calls = [];
let printed = "";

function kwinContext() {
  const k = state.kwin;
  const screens = k.screens.map((s) => ({ name: s.name, geometry: s }));
  const desktops = state.desktops.map((d) => ({ id: d.id, name: d.name }));
  const desktopById = (id) => desktops.find((d) => d.id === id);
  const wrap = (w) => {
    const o = {
      get internalId() { return w.id; },
      get caption() { return w.caption; },
      get resourceClass() { return w.resourceClass; },
      get pid() { return w.pid; },
      get normalWindow() { return !!w.normalWindow; },
      get dialog() { return !!w.dialog; },
      get deleted() { return !!w.closed; },
      get output() { return screens.find((s) => s.name === w.output) || null; },
      get onAllDesktops() { return !w.desktops.length; },
      get desktops() { return w.desktops.map(desktopById).filter(Boolean); },
      set desktops(list) { w.desktops = list.map((d) => d.id); },
      get frameGeometry() { return { x: w.x, y: w.y, width: w.width, height: w.height }; },
      set frameGeometry(g) { Object.assign(w, { x: g.x, y: g.y, width: g.width, height: g.height }); },
      get minimized() { return !!w.minimized; },
      set minimized(v) { w.minimized = !!v; },
      get fullScreen() { return !!w.fullScreen; },
      set fullScreen(v) { w.fullScreen = !!v; },
      get keepAbove() { return !!w.keepAbove; },
      set keepAbove(v) { w.keepAbove = !!v; },
      setMaximize(h, v) { w.maximized = !!(h && v); },
      closeWindow() { if (w.prompt) { w.prompted = true; } else { w.closed = true; } },
    };
    return o;
  };
  const cache = new Map();
  const handle = (w) => { if (!cache.has(w.id)) cache.set(w.id, wrap(w)); return cache.get(w.id); };
  const live = () => k.windows.filter((w) => !w.closed);
  const workspace = {
    windowList: () => live().map(handle),
    get stackingOrder() { return k.stacking.map((id) => live().find((w) => w.id === id)).filter(Boolean).map(handle); },
    get activeWindow() { const w = live().find((x) => x.id === k.active); return w ? handle(w) : null; },
    set activeWindow(o) { k.active = o.internalId; k.stacking = k.stacking.filter((id) => id !== o.internalId).concat([o.internalId]); },
    get screens() { return screens; },
    get desktops() { return desktops; },
    get currentDesktop() { return desktopById(state.current); },
    get showingDesktop() { return !!k.showingDesktop; },
    set showingDesktop(v) { k.showingDesktop = !!v; },
    clientArea(_kind, output, _desktop) {
      const g = output.geometry;
      return { x: g.x, y: g.y, width: g.width, height: g.height - k.panel };
    },
  };
  return {
    workspace,
    KWin: { MaximizeArea: 2 },
    callDBus: (bus, path, iface, method, ...args) => calls.push({ bus, path, iface, method, args }),
    JSON, Math, String, Number, Object, Array,
  };
}

function plasmaContext() {
  const p = state.plasma;
  const wrapWidget = (w, holder) => {
    const o = {
      get id() { return w.id; },
      get type() { return w.type; },
      currentConfigGroup: ["General"],
      get globalShortcut() { return w.shortcut || ""; },
      set globalShortcut(v) { w.shortcut = v; },
      readConfig(key, fallback) {
        const g = (w.config[o.currentConfigGroup.join("/")] || {});
        return key in g ? g[key] : (fallback === undefined ? "" : fallback);
      },
      writeConfig(key, value) {
        const name = o.currentConfigGroup.join("/");
        w.config[name] = w.config[name] || {};
        if (!(w.rejects || []).includes(name + "/" + key)) w.config[name][key] = value;
      },
      reloadConfig() {},
      remove() { holder.widgets = holder.widgets.filter((x) => x !== w); },
      showConfigurationInterface() { w.settingsOpened = true; },
    };
    return o;
  };
  const containment = (c, where) => ({
    get id() { return c.id; },
    get screen() { return c.screen; },
    get location() { return where || c.location; },
    set location(v) { if ((p.stuck || []).includes("location")) return; c.location = v; },
    get alignment() { return c.alignment; }, set alignment(v) { c.alignment = v; },
    get height() { return c.height; }, set height(v) { c.height = v; },
    get floating() { return c.floating; }, set floating(v) { c.floating = v; },
    get hiding() { return c.hiding; }, set hiding(v) { c.hiding = v; },
    get lengthMode() { return c.lengthMode; }, set lengthMode(v) { c.lengthMode = v; },
    get formFactor() { return c.location === "left" || c.location === "right" ? "vertical" : "horizontal"; },
    widgets: () => c.widgets.map((w) => wrapWidget(w, c)),
    addWidget(type) {
      if (!p.known.includes(type)) return null;
      const w = { id: p.nextWidget++, type, config: {} };
      c.widgets.push(w);
      return wrapWidget(w, c);
    },
  });
  return {
    panels: () => p.panels.map((c) => containment(c)),
    desktopsForActivity: () => p.desktops.map((d) => containment(d, "desktop")),
    desktopForScreen: (n) => { const d = p.desktops.find((x) => x.screen === n); return d ? containment(d, "desktop") : null; },
    currentActivity: () => "activity-1",
    knownWidgetTypes: p.known,
    print: (text) => { printed += String(text) + "\n"; },
    JSON, Math, String, Number, Object, Array,
  };
}

const context = vm.createContext(mode === "kwin" ? kwinContext() : plasmaContext());
let error = "";
try {
  vm.runInContext(source, context, { timeout: 2000 });
} catch (e) {
  error = String(e);
}
(state.log = state.log || []).push({ mode, error, script: source.slice(0, 4000) });
fs.writeFileSync(statePath, JSON.stringify(state, null, 1));
process.stdout.write(JSON.stringify({ calls, printed: printed.replace(/\n$/, ""), error }));
