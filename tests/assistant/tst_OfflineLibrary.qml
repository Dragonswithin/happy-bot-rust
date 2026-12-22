// Drive the shared Offline library setup against the isolated Rust daemon:
// find the archive smoke.sh placed in Happy Bot's library folder, use it
// through the sandboxed fake reader, then stop using it. Kiwix is a dead
// loopback address here, so the download list reports that it is unreachable.
// Runs with the Rivet mascot, then switches to Native while the page is open.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 720
    height: 900
    QtObject {
        id: store
        property int reloads: 0
        property string message: ""
        property var settings: ({ ui: { robot_mascot: true, robot_style: "rivet" } })
        readonly property var client: Happy.DaemonClient {}
        function reload() { reloads++ }
        function report(text, error) { message = text }
    }
    Happy.OfflineLibrarySetup {
        id: library
        width: 680
        page: store
    }
    AssistantTestCase {
        name: "OfflineLibrary"
        when: windowShown

        function button(item, label) {
            if (!item)
                return null;
            if (item.text === label && item.visible && typeof item.clicked === "function")
                return item;
            const children = item.children || [];
            for (let i = 0; i < children.length; ++i) {
                const found = button(children[i], label);
                if (found)
                    return found;
            }
            return null;
        }

        function test_use_and_stop_using() {
            tryVerify(() => library.info.ok === true, 6000);
            compare(library.info.set_up, false);
            compare(library.download.state, "idle");
            verify(!library.nativeLook);

            const find = button(library, "Find archives and downloads…");
            verify(!!find);
            clickWhenSettled(find);
            tryVerify(() => library.choosing && !library.loadingChoices, 15000);
            compare(library.offer.found.length, 1, JSON.stringify(library.offer));
            compare(library.offer.found[0].archives[0].title, "ArchWiki");
            verify(library.offer.problem.indexOf("Kiwix") >= 0, library.offer.problem);

            const use = button(library, "Use this");
            verify(!!use);
            clickWhenSettled(use);
            tryVerify(() => library.info.set_up === true, 15000);
            tryCompare(library, "busyId", "");
            verify(store.message.indexOf("ArchWiki is ready.") === 0, store.message);
            verify(store.reloads >= 1);
            const stop = findChild(library, "stopUsing-archlinux_en_all_maxi");
            tryVerify(() => stop.visible && stop.enabled);
            verify(findChild(library, "turnLibraryOff").visible);

            store.settings = { ui: { robot_mascot: false, robot_style: "rivet" } };
            verify(library.nativeLook);

            clickWhenSettled(stop);
            tryVerify(() => library.info.set_up === false, 8000);
            verify(store.message.indexOf("The offline library is off.") === 0, store.message);
            compare(library.info.books.length, 0);
        }
    }
}
