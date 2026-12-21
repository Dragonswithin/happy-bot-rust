// SPDX-License-Identifier: MIT
// FileResults.qml's web and recent rows in a ResultsView: a recent file chip or a visited page is removed from
// recent, and a bookmark is pinned, from its menu, opened by a right-click, a held press (a finger), the row's
// "More actions" button or the Menu key; a finger's swipe on a file's row does not drag it out; a web snippet wraps and an offline page names its archive; a bookmark
// found by "Find a file" keeps its usual row. The session is a fake that records what was asked.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    id: root
    width: 520
    height: 610

    function i18n(text, first, second) {
        return String(text).replace("%1", first).replace("%2", second);
    }

    HappyBot.FileResults {
        id: view
        anchors.fill: parent
        query: "plasma"
        session: QtObject {
            property string finder: "web"
            property bool showingRecent: false
            property string searchError: ""
            property string searchErrorCode: ""
            property bool finding: true
            property bool searching: false
            property string searchedText: "plasma"
            property var webStartData: ({ sites: [{host: "kde.org", pinned: true}] })
            property var hits: [
                {kind: "quick", title: "Plasma handbook", subtitle: "Bookmark · docs.kde.org · Firefox",
                 icon: "bookmarks", site_host: "docs.kde.org", action: {type: "bookmark", target: "https://docs.kde.org/plasma"}},
                {kind: "quick", title: "Plasma", subtitle: "Visited · kde.org · Chromium", icon: "internet-web-browser",
                 site_host: "kde.org", action: {type: "visited", target: "https://www.kde.org/plasma-desktop/"}},
                {kind: "link", title: "Plasma news", location: "https://www.kde.org/news/", source: "web", site_host: "kde.org",
                 snippet: "News about the Plasma desktop. ".repeat(12)},
                {kind: "article", source: "library", archive: "wikipedia_en_all_nopic", shelf: "Wikipedia", title: "Plasma",
                 location: "Plasma", snippet: "An article in Wikipedia."}
            ]
            property var lastChange: null
            property var removed: null
            function removeRecent(hit) { removed = hit; }
            function changeWebSite(url, action) { lastChange = {url, action}; }
        }
    }
    SignalSpy { id: links; target: view; signalName: "fileActionRequested" }
    SignalSpy { id: opens; target: view; signalName: "resultActivated" }

    TestCase {
        name: "WebResultSites"
        when: windowShown
        // A finger held still past the press-and-hold time, then lifted (roadmap Phase 27).
        function hold(item, x, y) {
            const touch = touchEvent(item);
            touch.press(0, item, x, y).commit();
            wait(Qt.styleHints.mousePressAndHoldInterval + 200);
            touch.release(0, item, x, y).commit();
            wait(50);
        }
        function row(index) { return findChild(view, "resultRow-" + index); }
        function menu() { return findChild(view, "webResultMenu"); }
        function childWithText(item, text) {
            if (item.text === text && item.visible) return item;
            for (const child of item.children) {
                const match = childWithText(child, text);
                if (match) return match;
            }
            return null;
        }
        function init() {
            view.session.finder = "web";
            view.session.lastChange = null;
            view.session.removed = null;
            view.selectedIndex = -1;
            links.clear();
            opens.clear();
            waitForRendering(view);
        }

        function test_removeRecentFileChip() {
            const hits = view.session.hits;
            const file = {kind: "file", title: "Report", location: "/home/user/Report.txt"};
            view.session.hits = [file, hits[1]];
            view.session.showingRecent = true;
            const chip = findChild(view, "recentChip-0");
            tryVerify(() => chip && chip.width > 0);
            mouseClick(chip, 12, 12, Qt.RightButton);
            const recentMenu = findChild(view, "recentEntryMenu");
            tryCompare(recentMenu, "opened", true);
            compare(recentMenu.itemAt(0).text, "In " + HappyBot.Look.hitWhere(file));  // where it is, as a mouse sees in the tooltip
            verify(!recentMenu.itemAt(0).enabled);
            mouseClick(recentMenu.itemAt(1));
            compare(view.session.removed, file);
            compare(opens.count, 0);
            hold(chip, 12, 12);  // a finger opens the same menu, and does not also open the file
            tryCompare(recentMenu, "opened", true);
            compare(opens.count, 0);
            recentMenu.close();
            tryCompare(recentMenu, "visible", false);
            view.session.showingRecent = false;
            view.session.hits = hits;
        }

        function test_removeVisitedWebsite() {
            mouseClick(row(1), 14, 14, Qt.RightButton);
            tryCompare(menu(), "opened", true);
            const remove = childWithText(menu().contentItem, "Remove from recent");
            verify(!!remove);
            waitForRendering(view);
            mouseClick(remove);
            tryVerify(() => view.session.removed !== null);
            compare(view.session.removed.action.target, view.session.hits[1].action.target);
            compare(opens.count, 0);
        }

        // The same menus without a right button: a held press, or the row's "More actions" button.
        function test_pressAndHoldOrMoreActionsOpensTheMenu() {
            hold(row(0), 14, 14);
            tryCompare(menu(), "opened", true);
            compare(menu().itemAt(0).text, "Pin site");
            compare(opens.count, 0);  // a held press is not also a click
            menu().close();
            tryCompare(menu(), "visible", false);
            const more = findChild(row(0), "resultMenu");
            verify(more.visible);
            mouseClick(more);
            tryCompare(menu(), "opened", true);
            menu().close();
            tryCompare(menu(), "visible", false);
            compare(opens.count, 0);
        }

        function test_rightClickBookmarkPin() {
            mouseClick(row(0), 14, 14, Qt.RightButton);
            tryCompare(menu(), "opened", true);
            compare(menu().itemAt(0).text, "Pin site");
            mouseClick(menu().itemAt(0));
            compare(view.session.lastChange, { url: view.session.hits[0].action.target, action: "pin" });
            compare(opens.count, 0);
        }

        function test_keyboardVisitedAndWebActions() {
            view.selectedIndex = 1;
            view.openSelectedMenu();
            tryCompare(menu(), "opened", true);
            compare(menu().itemAt(0).text, "Unpin site");
            mouseClick(menu().itemAt(1));
            compare(view.session.lastChange, { url: view.session.hits[1].action.target, action: "hide" });
            tryCompare(menu(), "visible", false);
            view.selectedIndex = 2;
            view.openSelectedMenu();
            tryCompare(menu(), "opened", true);
            const copy = childWithText(menu().contentItem, "Copy link");
            verify(!!copy);
            mouseClick(copy);
            compare(links.count, 1);
            compare(links.signalArguments[0][0].location, "https://www.kde.org/news/");
            compare(links.signalArguments[0][1], "copy");
        }

        function test_webSnippetWrapsAndAnOfflinePageNamesItsArchive() {
            verify(!!childWithText(row(2), "kde.org"));
            const snippet = childWithText(row(2), view.session.hits[2].snippet);
            verify(!!snippet);
            compare(snippet.maximumLineCount, 2);
            compare(snippet.lineCount, 2);
            verify(!!childWithText(row(3), "Wikipedia · An article in Wikipedia."));
            mouseClick(row(3));
            compare(opens.signalArguments[0][0].kind, "article");
        }

        // A finger's swipe over a file's row does not start dragging the file out (roadmap Phase 27): it is the
        // list's to scroll. (A mouse drag starts a real drag, which a test cannot finish, so it is not run here.)
        function test_aFingerSwipeOnAFileDoesNotDragItOut() {
            const hits = view.session.hits;
            view.session.finder = "files";
            view.session.hits = [{kind: "file", title: "Report", location: "/home/user/Report.txt"}, hits[1]];
            const file = row(0);
            tryVerify(() => file && file.width > 0);
            let dragged = false;
            const touch = touchEvent(file);
            touch.press(0, file, 40, 14).commit();
            for (let step = 1; step <= 6; ++step) {
                touch.move(0, file, 40 + step * 25, 14 + step * 4).commit();
                dragged = dragged || file.Drag.active;
            }
            touch.release(0, file, 190, 38).commit();
            verify(!dragged);
            view.session.hits = hits;
        }

        function test_bookmarkInTheFileFinderHasItsUsualRow() {
            view.session.finder = "files";
            view.selectedIndex = 0;
            view.openSelectedMenu();
            verify(!menu().visible);
            verify(!!childWithText(row(0), "docs.kde.org · Firefox"));
        }
    }
}
