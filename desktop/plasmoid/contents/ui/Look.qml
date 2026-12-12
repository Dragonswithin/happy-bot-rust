/*
    SPDX-License-Identifier: MIT
*/

pragma Singleton

import QtCore as QtCore
import QtQuick
import "messages.js" as Messages
import org.kde.kirigami as Kirigami

/**
 * Shared presentation helpers for the applet: which icon stands for the
 * assistant (`assistantIcon`: the wand, or the robot mascot `robotIcon`
 * when the `useRobotMascot` setting is on), which icon stands for a search
 * hit, which kind of result it is and its heading (`hitGroup`,
 * `hitGroupTitle`, `groupHits`), whether a search asks for photos (`asksForPhotos`), which folder tells two same-named recent
 * chips apart (`chipFolder`), how to show a path compactly, the tint
 * used for cards, and `touchTarget`: the smallest size anything that can be
 * pressed has, so one layout suits a finger and a mouse alike (roadmap
 * Phase 27; ThemedControls.qml applies it, `tests/tst_TouchTargets.qml`
 * walks the pages for it). Pure
 * functions and constants only; no state and no requests. Registered as a
 * singleton in qmldir so every view formats things the same way.
 */
QtObject {
    readonly property color onMascotAccent: "#142126"
    // Two grid units (36 px at the default font): about a fingertip, and what Kirigami gives touch delegates.
    readonly property int touchTarget: Kirigami.Units.gridUnit * 2
    readonly property string homePath: String(QtCore.StandardPaths.writableLocation(
        QtCore.StandardPaths.HomeLocation)).replace(/^file:\/\//, "")

    readonly property url robotIcon: Qt.resolvedUrl("../images/happy-bot.svg")
    // Each pivot is in the same 48-unit drawing as its SVG beacon. Motion
    // values describe one short gesture before the robot settles and blinks.
    readonly property var robotStyles: [
        { id: "pip", name: "Pip", accent: "#72c8bf", pivot: Qt.point(25, 15), turn: 16, ms: 450 },
        { id: "rivet", name: "Rivet", accent: "#df926e", pivot: Qt.point(36, 13), turn: 48, ms: 570 },
        { id: "orbit", name: "Orbit", accent: "#829de7", pivot: Qt.point(24, 10), turn: 24, rise: 1.3, ms: 670 },
        { id: "watt", name: "Watt", accent: "#efbc51", pivot: Qt.point(24, 9), zoom: 0.20, rise: -1.2, ms: 320 },
        { id: "pixel", name: "Pixel", accent: "#b19ae8", pivot: Qt.point(24, 8), rise: 1.5, slide: 2, ms: 360 },
        { id: "sprig", name: "Sprig", accent: "#86bf77", pivot: Qt.point(24, 15), turn: 16, ms: 640 },
        { id: "nixie", name: "Nixie", accent: "#ec8b9a", pivot: Qt.point(24, 8), dim: 0.72, ms: 330 },
        { id: "sprocket", name: "Sprocket", accent: "#9aafc4", pivot: Qt.point(37, 12), turn: 90, ms: 720 },
        { id: "sonar", name: "Sonar", accent: "#64bacc", pivot: Qt.point(24, 12), turn: -84, ms: 740 },
        { id: "dotty", name: "Dotty", accent: "#ca8cc0", pivot: Qt.point(24, 9), turn: 110, ms: 580 }
    ]

    // Most controls live in a wizard, settings card or popup. Walk visual
    // parents so loaded editors and delegates keep the same live bindings.
    function controlTheme(parentItem, desktopAccent) {
        for (let item = parentItem; item; item = item.parent) {
            if (item.nativeLook !== undefined && item.accent !== undefined)
                return {nativeLook: item.nativeLook, accent: item.accent};
            if (item.controlAppearance)
                return themeFromPreferences(item.controlAppearance, desktopAccent);
        }
        return themeFromPreferences(SharedUiPreferences.ui, desktopAccent);
    }

    function themeFromPreferences(ui, desktopAccent) {
        const mascot = ui?.robot_mascot ?? true;
        return {nativeLook: !mascot, accent: assistantAccent(mascot, ui?.robot_style || "pip", desktopAccent)};
    }

    function appearanceThemes(nativeName: string): var {
        return robotStyles.concat([{id: "wand", name: nativeName}]);
    }

    function robotDesign(style: string): var {
        return robotStyles.find(design => design.id === style) || robotStyles[0];
    }

    function assistantAccent(useRobotMascot: bool, style: string, desktopAccent: color): color {
        return useRobotMascot ? robotDesign(style).accent : desktopAccent;
    }

    function relativeLuminance(value: color): real {
        function linear(v) { return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * linear(value.r) + 0.7152 * linear(value.g) + 0.0722 * linear(value.b)
    }
    function contrast(a: color, b: color): real {
        const x = relativeLuminance(a), y = relativeLuminance(b)
        return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
    }
    function statusInk(hint: color, background: color, text: color): color {
        for (let i = 0; i < 10; ++i) {
            const value = Qt.tint(background, Qt.tint(hint, Qt.alpha(text, i / 10)))
            if (contrast(value, background) >= 4.5) return value
        }
        return text
    }

    function iconInk(foreground: color, accent: color): color {
        return Qt.tint(foreground, Qt.alpha(accent, 0.40));
    }

    // Home and the page opened from it share the same action symbol.
    function actionIcon(id: string, nativeLook: bool): string {
        const desktopIcons = {
            files: "folder-open-symbolic", web: "globe-symbolic", calculate: "formula-symbolic",
            help: "help-contents-symbolic", calendar: "view-calendar-symbolic", quick: "configure-symbolic", tasks: "view-task-symbolic",
            system: "speedometer-symbolic", pictures: "draw-brush-symbolic", fix: "document-edit-symbolic",
            "conversations-show": "sidebar-collapse-left-symbolic",
            "conversations-hide": "sidebar-expand-left-symbolic"
        };
        return nativeLook ? desktopIcons[id] : Qt.resolvedUrl("../images/actions/" + id + ".svg").toString();
    }

    function robotImage(style: string): url {
        const id = robotDesign(style).id;
        return id === "pip" ? robotIcon : Qt.resolvedUrl("../images/robots/" + id + ".svg");
    }

    function robotThemeIcon(pluginName: string, style: string, pose: string): string {
        const id = robotDesign(style).id;
        return pluginName + (id === "pip" ? "" : "-" + id) + (pose ? "-" + pose : "");
    }

    readonly property url activeMicrophoneIcon: Qt.resolvedUrl("../images/microphone-active.svg")

    function nudgeTitle(kind: string): string {
        switch (kind) {
        case "battery": return Messages.i18n("Your battery is running low");
        case "disk": return Messages.i18n("Disk space is running low");
        case "restart": return Messages.i18n("Your system needs a restart");
        case "updates": return Messages.i18n("Software updates are available");
        default: return "";
        }
    }

    function assistantIcon(useRobotMascot: bool, style: string): string {
        return useRobotMascot ? robotImage(style).toString() : "tools-wizard";
    }

    readonly property var extensionIcons: ({
        pdf: "application-pdf", md: "text-x-markdown", txt: "text-plain", log: "text-x-log",
        py: "text-x-python", js: "text-x-javascript", ts: "text-x-typescript", qml: "text-x-qml",
        java: "text-x-java", c: "text-x-csrc", h: "text-x-chdr", cpp: "text-x-c++src", rs: "text-x-rust",
        sh: "application-x-shellscript", json: "application-json", xml: "application-xml",
        yml: "application-x-yaml", yaml: "application-x-yaml", toml: "text-x-generic", ini: "text-x-generic",
        conf: "text-x-generic", csv: "text-csv", html: "text-html", css: "text-css",
        png: "image-png", jpg: "image-jpeg", jpeg: "image-jpeg", gif: "image-gif", svg: "image-svg+xml",
        webp: "image-webp", mp3: "audio-mpeg", flac: "audio-flac", opus: "audio-x-generic", ogg: "audio-ogg",
        mp4: "video-mp4", mkv: "video-x-matroska", webm: "video-webm", zip: "application-zip",
        gz: "application-x-gzip", tar: "application-x-tar", jar: "application-x-java-archive",
        doc: "application-msword", docx: "application-vnd.openxmlformats-officedocument.wordprocessingml.document",
        xls: "application-vnd.ms-excel", xlsx: "application-vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        odt: "application-vnd.oasis.opendocument.text", ods: "application-vnd.oasis.opendocument.spreadsheet",
        desktop: "application-x-desktop"
    })

    function hitIcon(hit) {
        if (hit.kind === "quick") {
            return hit.icon || "system-run";
        }
        if (hit.kind === "folder") {
            return "folder";
        }
        if (hit.kind === "link") {
            return "internet-web-browser";
        }
        if (hit.kind === "photo") {
            return hit.video ? "video-x-generic" : "image-x-generic";
        }
        if (hit.kind === "article") {
            return "documentation";
        }
        const dot = hit.location.lastIndexOf(".");
        const extension = dot > hit.location.lastIndexOf("/") ? hit.location.substring(dot + 1).toLowerCase() : "";
        return extensionIcons[extension] || "text-x-generic";
    }

    // The kinds of search result, in the order they are listed under their headings (FileResults.qml).
    readonly property var hitGroups: ["command", "answer", "characters", "applications", "settings", "bookmarks",
                                      "websites", "library", "web", "chats", "files", "photos"]

    /** Which kind of result a hit is: a quick result by its action, anything from the file search "files". */
    function hitGroup(hit) {
        if (!hit) {
            return "";
        }
        if (hit.source === "web" || hit.source === "library") {
            return hit.source;
        }
        if (hit.kind === "photo") {
            return "photos";
        }
        if (hit.kind !== "quick") {
            return "files";
        }
        const groups = { command: "command", copy: "answer", character: "characters", launch: "applications",
                         settings: "settings", bookmark: "bookmarks", visited: "websites", conversation: "chats" };
        return groups[hit.action ? hit.action.type : ""] || "applications";
    }

    /** Whether a "Find a file" search asks for photos ("photos of the dog", "pictures from 2019", "videos last summer"):
     *  only then are photos searched, since photo search always returns its nearest matches. English words, as
     *  the photo search itself reads. */
    function asksForPhotos(text) {
        return /\b(photo|photos|picture|pictures|pic|pics|image|images|selfie|selfies|snapshot|snapshots|video|videos)\b/i.test(String(text || ""));
    }

    /** The heading over a kind of result; `recent` for the empty bar's suggestions (`session.showingRecent`). */
    function hitGroupTitle(group, recent) {
        if (recent) {
            switch (group) {
            case "applications": return Messages.i18n("Recent applications");
            case "settings": return Messages.i18n("Recent settings");
            case "websites": return Messages.i18n("Recent websites");
            case "chats": return Messages.i18n("Recent chats");
            case "answer": return Messages.i18n("Recent answers");
            case "characters": return Messages.i18n("Recent characters");
            default: return Messages.i18n("Recent files");
            }
        }
        switch (group) {
        case "command": return Messages.i18n("Do it now");
        case "answer": return Messages.i18n("Answer");
        case "characters": return Messages.i18n("Characters");
        case "web": return Messages.i18n("On the web");
        case "library": return Messages.i18n("Offline library");
        case "applications": return Messages.i18n("Applications");
        case "settings": return Messages.i18n("Settings");
        case "bookmarks": return Messages.i18n("Bookmarks");
        case "websites": return Messages.i18n("Recent websites");
        case "chats": return Messages.i18n("Saved chats");
        case "photos": return Messages.i18n("Photos");
        default: return Messages.i18n("Files");
        }
    }

    /** `hits` with each kind together, in `hitGroups` order (applications first); the order within a kind is kept. */
    function groupHits(hits) {
        const order = hitGroups;
        return hits.map((hit, position) => ({ hit: hit, position: position }))
            .sort((a, b) => (order.indexOf(hitGroup(a.hit)) - order.indexOf(hitGroup(b.hit))) || (a.position - b.position))
            .map(item => item.hit);
    }

    /** The folder a hit is in, with the home folder shown as ~. Links show their host. Quick results show
     *  their detail without the kind ("Application · Minecraft launcher" shows "Minecraft launcher"), which
     *  their heading already says; an answer keeps its whole line. */
    function hitWhere(hit) {
        if (hit.kind === "quick") {
            const subtitle = hit.subtitle || "";
            if (hitGroup(hit) === "answer") {
                return subtitle;
            }
            const parts = subtitle.split(" · ");
            return parts.length > 1 ? parts.slice(1).join(" · ") : "";
        }
        if (hit.source === "library") {  // which archive it is from, then what the page says
            return [hit.shelf, hit.snippet].filter(part => !!part).join(" · ");
        }
        if (hit.kind === "photo") {  // when, where and who, from Immich
            const taken = hit.taken ? new Date(hit.taken.substring(0, 10) + "T12:00:00").toLocaleDateString(Qt.locale(), Locale.ShortFormat) : "";
            return [taken, hit.place, (hit.people || []).join(", ")].filter(part => !!part).join(" · ");
        }
        if (hit.kind === "link") {
            const match = hit.location.match(/^https?:\/\/([^\/]+)/);
            const host = match ? match[1] : hit.location;
            return hit.source === "web" && hit.snippet ? host + " · " + hit.snippet : host;
        }
        const folder = hit.location.substring(0, hit.location.lastIndexOf("/")) || "/";
        return shortPath(folder);
    }

    /** The folder name that tells a recent chip apart: "" unless another of `items` has the same title, else
     *  the name of the folder it is in, so two folders called "ken" can be told apart without hovering. */
    function chipFolder(hit, items) {
        // Counted, not compared by identity: a model hands out a fresh copy of each item, so `hit` is never in `items`.
        if (!hit.location || items.filter(other => other.title === hit.title).length < 2) {
            return "";
        }
        const folder = hit.location.substring(0, hit.location.lastIndexOf("/"));
        return folder.substring(folder.lastIndexOf("/") + 1);
    }

    /** "14:05" today, "Yesterday", the weekday within a week, else the date. */
    function when(seconds) {
        const then = new Date(seconds * 1000);
        const now = new Date();
        const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate());
        const days = Math.floor((startOfToday - new Date(then.getFullYear(), then.getMonth(), then.getDate())) / 86400000);
        if (days <= 0) {
            return then.toLocaleTimeString(Qt.locale(), Locale.ShortFormat);
        }
        if (days === 1) {
            return Messages.i18n("Yesterday");
        }
        if (days < 7) {
            return Qt.locale().dayName(then.getDay(), Locale.LongFormat);
        }
        return then.toLocaleDateString(Qt.locale(), Locale.ShortFormat);
    }

    function shortPath(path) {
        if (homePath && (path === homePath || path.startsWith(homePath + "/"))) {
            return "~" + path.substring(homePath.length);
        }
        return path;
    }
}
