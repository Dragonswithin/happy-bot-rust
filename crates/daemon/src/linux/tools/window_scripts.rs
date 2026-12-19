//! KWin script snippets for the window tools (`windows.rs`), run by
//! `kwin::run` after `kwin::WINDOW_FIELDS_JS` and `kwin::CURRENT_WINDOW_JS`.
//!
//! `FIND_JS` expects `var args` with `window` (id, text, `current` or "") and
//! `inspect`, and binds `w` to the one matching window; with none or several it
//! returns `{matched, candidates}` instead, so a vague or stale reference never
//! acts. The other snippets follow it and use `w` and `args`. KWin applies
//! geometry after the script returns, so `placed` reports the requested
//! rectangle. The bodies match Happy Bot KDE's `tools/windows.py`.
pub(super) const FIND_JS: &str = r#"
function find(query) {
    var all = workspace.windowList().filter(selectable);
    var bare = String(query).replace(/[{}]/g, "").toLowerCase();
    var byId = all.filter(function (w) { return String(w.internalId).replace(/[{}]/g, "").toLowerCase() === bare; });
    if (byId.length) { return byId; }
    var text = String(query).toLowerCase();
    if (args.inspect) {
        var exactTitle = all.filter(function (w) { return String(w.caption).toLowerCase() === text; });
        if (exactTitle.length) { return exactTitle; }
    }
    var exactApp = all.filter(function (w) { return String(w.resourceClass).toLowerCase() === text; });
    if (exactApp.length === 1) { return exactApp; }
    return all.filter(function (w) {
        return String(w.resourceClass).toLowerCase().indexOf(text) >= 0
            || String(w.caption).toLowerCase().indexOf(text) >= 0;
    });
}
function selectable(w) {
    return !w.deleted && (w.normalWindow || (args.inspect && w.dialog));
}
function findAny(query) {
    var bare = String(query).replace(/[{}]/g, "").toLowerCase();
    var byId = workspace.windowList().filter(function (w) {
        return String(w.internalId).replace(/[{}]/g, "").toLowerCase() === bare;
    });
    return byId.length ? byId : find(query);
}
function placed(w, g) {
    var info = describe(w);
    info.x = Math.round(g.x); info.y = Math.round(g.y);
    info.width = Math.round(g.width); info.height = Math.round(g.height);
    return { window: info };
}
var found = (args.window === "" || args.window === "current")
    ? (currentWindow() ? [currentWindow()] : []) : findAny(args.window);
if (found.length !== 1) {
    var candidates = !found.length && !args.inspect ? workspace.windowList().filter(selectable) : found;
    return { matched: found.length, candidates: candidates.map(describe) };
}
var w = found[0];
"#;
pub(super) const ARRANGE_JS: &str = r#"
var output = w.output;
if (args.screen) {
    var screens = workspace.screens.filter(function (s) { return s.name === args.screen; });
    if (!screens.length) { return { error: "no screen named " + args.screen, screens: workspace.screens.map(
        function (s) { return s.name; }) }; }
    output = screens[0];
}
var area = workspace.clientArea(KWin.MaximizeArea, output, workspace.currentDesktop);
if (w.fullScreen) { w.fullScreen = false; }
if (args.layout === "maximize") { w.setMaximize(true, true); return placed(w, area); }
w.setMaximize(false, false);
if (args.layout === "restore") { return { window: describe(w) }; }
var halfW = Math.floor(area.width / 2), halfH = Math.floor(area.height / 2);
var g = { x: area.x, y: area.y, width: area.width, height: area.height };
if (args.layout.indexOf("left") >= 0) { g.width = halfW; }
if (args.layout.indexOf("right") >= 0) { g.x = area.x + halfW; g.width = area.width - halfW; }
if (args.layout.indexOf("top") >= 0) { g.height = halfH; }
if (args.layout.indexOf("bottom") >= 0) { g.y = area.y + halfH; g.height = area.height - halfH; }
if (args.layout === "center") {
    g.width = Math.floor(area.width * 0.6); g.height = Math.floor(area.height * 0.7);
    g.x = area.x + Math.floor((area.width - g.width) / 2); g.y = area.y + Math.floor((area.height - g.height) / 2);
}
w.minimized = false;
w.frameGeometry = g;
return placed(w, g);
"#;
pub(super) const GEOMETRY_JS: &str = r#"
if (w.fullScreen) { w.fullScreen = false; }
w.setMaximize(false, false);
var g = w.frameGeometry;
var target = {
    x: args.x === null ? g.x : args.x, y: args.y === null ? g.y : args.y,
    width: args.width === null ? g.width : args.width, height: args.height === null ? g.height : args.height
};
w.frameGeometry = target;
return placed(w, target);
"#;
pub(super) const STATE_JS: &str = r#"
if (args.minimized !== null) { w.minimized = args.minimized; }
if (args.fullscreen !== null) { w.fullScreen = args.fullscreen; }
if (args.keep_above !== null) { w.keepAbove = args.keep_above; }
if (args.desktop !== null) {
    var desktops = workspace.desktops;
    if (args.desktop < 1 || args.desktop > desktops.length) {
        return { error: "there are " + desktops.length + " virtual desktops" };
    }
    w.desktops = [desktops[args.desktop - 1]];
}
return { window: describe(w) };
"#;
pub(super) const UNDO_JS: &str = "w.minimized = false; w.fullScreen = false; w.setMaximize(false, false);w.frameGeometry = {x: args.x, y: args.y, width: args.width, height: args.height};w.fullScreen = args.fullscreen; w.minimized = args.minimized; return { window: describe(w) };";
pub(super) const LIST_WINDOWS_JS: &str =
    "return workspace.windowList().filter(function (w) { return w.normalWindow; }).map(describe);";
pub(super) const LIST_INSPECTABLE_JS: &str = "return workspace.windowList().filter(function (w) { return !w.deleted && (w.normalWindow || w.dialog); }).map(describe);";
