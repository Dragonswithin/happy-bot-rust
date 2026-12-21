// SPDX-License-Identifier: MIT
// Checks how search results are grouped under headings (Look.qml: hitGroup, groupHits, hitWhere, chipFolder),
// as the panel bar's list and the popup's "Find a file" show them: each kind together, applications
// first and files last (after any instant command, answer and characters), the daemon's order kept
// within a kind, a quick result's detail shown without the kind its heading already names, and recent
// chips with the same name told apart by their folder.
// Run with the Qt 6 runner:
//   /usr/lib/qt6/bin/qmltestrunner -input tests/tst_ResultGroups.qml
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui"

TestCase {
    name: "ResultGroups"

    // Plasma supplies i18n in the applet's context.
    function i18n(message) { return message; }

    function quick(title, type, subtitle) {
        return { kind: "quick", title: title, subtitle: subtitle || "", icon: "", action: { type: type, target: title } };
    }

    function test_applicationsComeFirstAndFilesLast() {
        const hits = [quick("Sound", "settings", "System Settings · Audio devices"), { kind: "file", title: "a.txt", location: "/a.txt" },
                      quick("Prism Launcher", "launch", "Application · Minecraft launcher"),
                      quick("minecraft", "conversation", "Earlier conversation"), quick("Steam", "launch", "Application"),
                      quick("2+2 = 4", "copy", "Press Enter to copy"),
                      quick("KDE", "visited", "Visited · kde.org · Firefox"), quick("Arch Wiki", "bookmark", "Bookmark · wiki.archlinux.org · Firefox")];
        compare(Look.groupHits(hits).map(hit => hit.title),
                ["2+2 = 4", "Prism Launcher", "Steam", "Sound", "Arch Wiki", "KDE", "minecraft", "a.txt"]);
        compare(Look.groupHits(hits).map(hit => Look.hitGroup(hit)),
                ["answer", "applications", "applications", "settings", "bookmarks", "websites", "chats", "files"]);
    }

    function test_commandsThenAnswersThenCharactersBeforeApplications() {
        const hits = [quick("Lockscreen app", "launch", "Application"), quick("€", "character", "Character · U+20AC · Enter copies it"),
                      quick("Lock the screen", "command", "Command · Press Enter to do it"), quick("= 4", "copy", "2+2")];
        compare(Look.groupHits(hits).map(hit => Look.hitGroup(hit)), ["command", "answer", "characters", "applications"]);
        compare(Look.hitWhere(hits[2]), "Press Enter to do it");
        compare(Look.hitWhere(hits[1]), "U+20AC · Enter copies it");
    }

    function test_theOfflineLibraryComesBeforeTheWeb() {
        const hits = [{ kind: "link", title: "Eiffel Tower - Paris", location: "https://example.org", snippet: "", source: "web" },
                      { kind: "article", title: "Eiffel Tower", location: "Eiffel_Tower", snippet: "A tower", source: "library",
                        archive: "wikipedia_en_all_nopic", shelf: "Wikipedia" },
                      quick("Paris trip", "bookmark", "Bookmark · example.org · Firefox")];
        compare(Look.groupHits(hits).map(hit => Look.hitGroup(hit)), ["bookmarks", "library", "web"]);
        compare(Look.hitWhere(hits[1]), "Wikipedia · A tower");  // which archive, then what the page says
    }

    function test_detailWithoutTheKind() {
        compare(Look.hitWhere(quick("Prism Launcher", "launch", "Application · Minecraft launcher")), "Minecraft launcher");
        compare(Look.hitWhere(quick("minecraft", "conversation", "Earlier conversation")), "");
        compare(Look.hitWhere(quick("KDE", "visited", "Visited · kde.org · Firefox")), "kde.org · Firefox");
        compare(Look.hitWhere(quick("2+2 = 4", "copy", "Press Enter to copy")), "Press Enter to copy");
    }

    function test_sameNamedChipsShowTheirFolder() {
        const home = { kind: "folder", title: "ken", location: "/home/ken" };
        const data = { kind: "folder", title: "ken", location: "/srv/nextcloud/data/ken" };
        const notes = { kind: "file", title: "notes.md", location: "/home/ken/notes.md" };
        const items = [home, notes, data];
        compare(Look.chipFolder(home, items), "home");
        compare(Look.chipFolder(data, items), "data");
        compare(Look.chipFolder(notes, items), "");
        compare(Look.chipFolder(Object.assign({}, data), items), "data");  // a model's copy of the item
        compare(Look.chipFolder(Object.assign({}, notes), items), "");
        compare(Look.chipFolder(quick("Dolphin", "launch"), [quick("Dolphin", "launch"), quick("Dolphin", "launch")]), "");  // no location
    }
}
