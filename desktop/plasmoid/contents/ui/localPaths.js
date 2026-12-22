/*
    SPDX-License-Identifier: MIT
*/

/**
 * The paths of files on this computer, as the daemon writes them, and the
 * `file:` links Qt uses for them.
 *
 * A Windows path starts with a drive (`C:\Users\…`) and may use either
 * separator. On Linux a backslash is an ordinary character of a name. Every
 * page that takes a path apart, shows a local picture or reads a chosen file
 * goes through here. Pure functions, no Qt. Tests: tst_LocalPaths.qml.
 */
.pragma library

const DRIVE = /^[A-Za-z]:(?:[\\/]|$)/;

function text(value) {
    return String(value || "");
}

/** Whether `path` belongs to Windows. */
function onDrive(path) {
    return DRIVE.test(text(path));
}

/** Where the name begins: after the last separator. */
function nameStart(path) {
    return Math.max(path.lastIndexOf("/"), onDrive(path) ? path.lastIndexOf("\\") : -1) + 1;
}

/** The last part: "tax.pdf". */
function name(path) {
    path = text(path);
    return path.substring(nameStart(path));
}

/** The folder something is in: "/home/ken", "C:\Users\ken", and "/" or "C:\" at the top. */
function folder(path) {
    path = text(path);
    const end = nameStart(path) - 1;
    const parent = path.substring(0, Math.max(end, 0));
    return parent === "" || /^[A-Za-z]:$/.test(parent) ? path.substring(0, end + 1) : parent;
}

/** What follows the last dot of the name, in lower case, or "". */
function extension(path) {
    const last = name(path);
    const dot = last.lastIndexOf(".");
    return dot === -1 ? "" : last.substring(dot + 1).toLowerCase();
}

/** The link to a path, with every character of a name that means something in a link escaped. */
function url(path) {
    path = text(path);
    if (!path) return "";
    if (!onDrive(path)) return "file://" + path.split("/").map(encodeURIComponent).join("/");
    const [drive, ...rest] = path.split(/[\\/]/);
    return "file:///" + [drive, ...rest.map(encodeURIComponent)].join("/");
}

/** The path a `file:` link leads to, or "" for any other link or another computer. */
function path(url) {
    const found = /^file:\/\/(\/.*)$/.exec(text(url));
    if (!found) return "";
    let decoded;
    try {
        decoded = decodeURIComponent(found[1]);
    } catch (error) {
        return "";
    }
    return onDrive(decoded.substring(1)) ? decoded.substring(1).replace(/\//g, "\\") : decoded;
}

/** `path` with the home folder written as "~". */
function short(path, home) {
    path = text(path);
    home = text(home);
    const next = path.charAt(home.length);
    const inside = home && path.startsWith(home) && (next === "" || next === "/" || next === "\\" && onDrive(home));
    return inside ? "~" + path.substring(home.length) : path;
}
