// SPDX-License-Identifier: MIT
// OfflineLibrarySetup.qml in the setup wizard (`guided`) and in the finder's guide: the choices are the
// wizard's page itself, with the recommended archives marked but nothing ticked, and "Open an existing
// archive…" last; the list ticks, clears, changes edition and sends what is ticked; archives in use show once with one update
// setting, shown in MB or GB; a download's progress shows beside its button and its "Downloading…" note goes when
// it ends; and the page follows a change to another mascot and to Native while it is open. The daemon
// is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 1400
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }

    readonly property real gib: 1024 * 1024 * 1024
    readonly property var wikipediaInUse: ({book: "wikipedia_en_all_maxi", title: "Wikipedia", edition: "With pictures",
                                            language: "en", size: 127e9, build: "2026-08", folder: "/srv/zim",
                                            updatable: true})

    QtObject {
        id: store
        property var settings: ({ui: {robot_mascot: true, robot_style: "pip"}})
        property var asked: []
        property var bodies: ({})
        property bool setUp: false  // Wikipedia in /srv/zim in use, monthly checks on, a download stopped
        property bool downloading: false  // the second of three picked archives is on its way
        property string downloadState: "downloading"
        property string message: ""  // the page's report (DaemonSettings.qml)
        function offers() {
            const edition = (flavour, label, size) => ({book: "wikipedia_en_all_" + flavour, flavour: flavour, label: label,
                                                        detail: label + " detail.", size: size * gib, build: "2026-06",
                                                        in_use: store.setUp && flavour === "maxi", fits: size < 100});
            const one = (book, size) => [{book: book, flavour: "", label: "", detail: "", size: size * gib, build: "2026-10",
                                          in_use: false, fits: true}];
            return [
                {id: "wikipedia", title: "Wikipedia", description: "The free encyclopedia.", group: "reference", language: "en",
                 editions: [edition("nopic", "Without pictures", 49), edition("mini", "Introductions only", 13),
                            edition("maxi", "With pictures", 119)],
                 edition: "wikipedia_en_all_nopic", installed: store.setUp, on_disk: false, recommended: !store.setUp,
                 reason: store.setUp ? "" : "The best single source for everyday questions."},
                {id: "archlinux", title: "ArchWiki", description: "The Arch Linux documentation.", group: "linux", language: "en",
                 editions: one("archlinux_en_all_maxi", 0.04), edition: "archlinux_en_all_maxi", installed: false,
                 on_disk: false, recommended: true, reason: "This computer runs Test Linux."},
                {id: "stackoverflow", title: "Stack Overflow", description: "Programming questions. Very large.",
                 group: "programming", language: "en", editions: one("stackoverflow.com_en_all", 107),
                 edition: "stackoverflow.com_en_all", installed: false, on_disk: false, recommended: false, reason: ""}];
        }
        property var client: ({request: function(method, path, body, ok, fail) {
            store.asked = store.asked.concat([path]);
            store.bodies = Object.assign({}, store.bodies, {[path]: body});
            if (path === "/library" && store.downloading)
                ok({set_up: false, folders: [], books: [], archives: [], missing: [],
                    download: {state: store.downloadState, book: "archlinux_en_all_maxi", title: "ArchWiki", index: 2, count: 3,
                               done_bytes: gib, total_bytes: 2 * gib, message: ""}});
            else if (path === "/library")
                ok(store.setUp
                   ? {set_up: true, folders: ["/srv/zim"], books: ["wikipedia_en_all_maxi"], missing: [], auto_update: true,
                      download_monthly: false, archives: [wikipediaInUse], updated_elsewhere: "",
                      download: {state: "stopped", message: "The download was stopped; it continues from here next time."}}
                   : {set_up: false, folders: [], books: [], archives: [], missing: [], download: {state: "idle"}});
            else if (path === "/library/choices")
                ok({language: "en", languages: ["en", "de"], free: 200 * gib, margin: 5 * gib, folder: "/home/user/library",
                    problem: "", groups: [{id: "reference", title: "Encyclopedias and dictionaries"},
                                          {id: "linux", title: "Linux and this computer"}, {id: "programming", title: "Programming"},
                                          {id: "books", title: "Books"}],
                    found: store.setUp ? [{id: "folder:/srv/zim", folder: "/srv/zim", size: 127e9, updated_elsewhere: "",
                                           in_use: true, archives: [wikipediaInUse]}] : [],
                    offers: store.offers()});
            else if (path === "/library/use")
                ok({started: true, message: "Downloading… you can close this; it carries on."});
            else if (path === "/library/cancel")
                ok({});
            else
                fail({error: "not faked"});
        }})
        function reload() {}
        function report(text) { message = text || ""; }
    }

    Component {
        id: wizardPage
        HappyBot.OfflineLibrarySetup { page: store; guided: true; width: 600 }
    }
    Component {
        id: settingsPage
        HappyBot.OfflineLibrarySetup { page: store; width: 600 }
    }

    TestCase {
        name: "OfflineLibraryWizard"
        when: windowShown

        function init() {
            store.downloadState = "downloading";
            store.setUp = false;
            store.downloading = false;
            store.asked = [];
            store.message = "";
            store.bodies = {};
            store.settings = {ui: {robot_mascot: true, robot_style: "pip"}};
        }

        // A shown button whose text starts with `text`.
        function shownButton(item, text) {
            for (const child of item.children) {
                if (child.visible && String(child.text).startsWith(text) && typeof child.clicked === "function") return child;
                const found = shownButton(child, text);
                if (found) return found;
            }
            return null;
        }

        // The page laid out and drawn, so clicks land on its controls.
        function shown(component) {
            const page = createTemporaryObject(component, parent);
            waitForRendering(page);
            return page;
        }

        function shownCount(item, text) {
            let count = 0;
            for (const child of item.children) {
                if (child.visible && child.text === text && typeof child.clicked === "function") count += 1;
                count += shownCount(child, text);
            }
            return count;
        }

        function shownTexts(item, text) {
            let count = 0;
            for (const child of item.children)
                count += (child.visible && child.text === text ? 1 : 0) + shownTexts(child, text);
            return count;
        }

        function test_the_wizard_opens_on_the_choices_with_the_recommended_marked_and_an_own_archive_last() {
            const page = shown(wizardPage);
            verify(store.asked.includes("/library/choices"));
            verify(page.choosing);
            verify(!shownButton(page, "Find archives and downloads…"));
            verify(!page.goBack());  // the choices are the page, not a step to go back from
            const list = findChild(page, "archiveChoices");
            mouseClick(findChild(list, "browseArchives"));
            waitForRendering(page);
            verify(!findChild(list, "pick-wikipedia").checked && !findChild(list, "pick-archlinux").checked);
            verify(!findChild(list, "pick-stackoverflow"));  // its group has no recommendation, so it starts closed
            compare(findChild(list, "pickedTotal").text, "Tick the archives you want.");
            verify(!findChild(list, "downloadPicked").enabled);  // nothing large starts from one press
            compare(shownTexts(list, "Recommended"), 2);
            mouseClick(findChild(list, "selectRecommended"));
            compare(findChild(list, "pickedTotal").text, "2 archives selected, 49 GB.");
            verify(findChild(list, "downloadPicked").enabled);
            verify(shownTexts(list, "The Arch Linux documentation. This computer runs Test Linux.") === 1);
            const own = findChild(page, "wizardOwnArchive");
            verify(own.visible);
            let last = null;  // the last shown item on the page
            for (const child of page.children)
                if (child.visible && child.height > 0) last = child;
            compare(last, own);
            verify(!!shownButton(own, "Open an existing archive…"));
        }

        function test_recommended_starts_the_queue_without_save_or_browsing() {
            for (const component of [wizardPage, settingsPage]) {
                const page = shown(component);
                if (!page.guided) mouseClick(shownButton(page, "Find archives and downloads"));
                const action = findChild(page, "downloadRecommended");
                tryVerify(() => action.visible && action.enabled && action.text.includes("49 GB"));
                verify(!findChild(page, "pick-wikipedia"));
                mouseClick(action);
                compare(store.bodies["/library/use"].books, ["wikipedia_en_all_nopic", "archlinux_en_all_maxi"]);
                store.downloading = true;
                page.refresh();
                verify(findChild(page, "libraryDownloadProgress").visible && !action.visible);
                verify(findChild(page, "stopLibraryDownload").visible);
                store.downloading = false;
                page.destroy();
                wait(0);
            }
            compare(store.asked.filter(p => p === "/library/use").length, 2);
        }

        function test_ticks_editions_and_groups_decide_what_is_downloaded() {
            const page = shown(wizardPage);
            const list = findChild(page, "archiveChoices");
            mouseClick(findChild(list, "browseArchives"));
            waitForRendering(page);
            mouseClick(findChild(list, "selectRecommended"));
            verify(findChild(list, "pick-wikipedia").checked && findChild(list, "pick-archlinux").checked);
            mouseClick(findChild(list, "clearPicks"));
            verify(!findChild(list, "pick-wikipedia").checked);
            compare(findChild(list, "pickedTotal").text, "Tick the archives you want.");
            verify(!findChild(list, "downloadPicked").enabled);
            mouseClick(findChild(list, "selectRecommended"));
            verify(findChild(list, "pick-wikipedia").checked);  // still follows the list after being clicked around
            mouseClick(findChild(list, "pick-archlinux"));
            compare(findChild(list, "pickedTotal").text, "1 archive selected, 49 GB.");
            list.chooseEdition("wikipedia", "wikipedia_en_all_mini");
            compare(findChild(list, "pickedTotal").text, "1 archive selected, 13 GB.");
            compare(findChild(list, "edition-wikipedia").currentIndex, 1);
            list.chooseEdition("wikipedia", "wikipedia_en_all_maxi");  // 119 GB: marked, and cannot be ticked
            verify(!findChild(list, "pick-wikipedia").enabled);
            compare(shownTexts(list, "Does not fit"), 1);
            list.chooseEdition("wikipedia", "wikipedia_en_all_mini");
            mouseClick(findChild(list, "group-programming"));
            const large = findChild(list, "pick-stackoverflow");
            verify(large.visible && !large.checked);
            mouseClick(large);
            compare(findChild(list, "pickedTotal").text, "2 archives selected, 120 GB.");
            mouseClick(findChild(page, "libraryDownloadOptions"));
            waitForRendering(page);
            mouseClick(findChild(page, "newArchiveUpdates"));  // "Check for updates each month" goes with the pick
            verify(page.keepUpdated);
            mouseClick(findChild(list, "downloadPicked"));
            compare(store.bodies["/library/use"], {books: ["wikipedia_en_all_mini", "stackoverflow.com_en_all"], auto_update: true});
        }

        // Once archives are in use: each listed once with "Stop using", one update setting, no word about a
        // download the user stopped, and what is in use marked as such instead of offered again.
        function test_archives_in_use_have_one_update_setting_and_no_stale_warning() {
            store.setUp = true;
            const page = shown(wizardPage);
            verify(findChild(page, "libraryUpdates").visible);
            compare(shownCount(page, "Check for updates each month"), 1);
            verify(!findChild(page, "newArchiveUpdates").visible);
            verify(!findChild(page, "libraryDownloadResult").visible);
            verify(findChild(page, "stopUsing-wikipedia_en_all_maxi").visible);
            verify(!findChild(page, "missingArchives").visible);
            compare(shownTexts(page, "In use"), 2);  // the "In use" heading, and the mark on the folder found in /srv/zim
            verify(!shownButton(page, "Use th"));
            verify(page.newPickUpdates);  // whatever is added now follows "Updates"
            const list = findChild(page, "archiveChoices");
            mouseClick(findChild(list, "browseArchives"));
            waitForRendering(page);
            verify(!findChild(list, "pick-archlinux").checked);  // recommended and marked, not ticked
            compare(shownTexts(list, "Recommended"), 1);
            mouseClick(findChild(page, "stopUsing-wikipedia_en_all_maxi"));
            compare(store.bodies["/library/remove"], {book: "wikipedia_en_all_maxi"});
        }

        function test_a_started_download_shows_by_its_button_and_its_note_goes_when_it_ends() {
            const page = shown(wizardPage);
            const list = findChild(page, "archiveChoices");
            mouseClick(findChild(list, "browseArchives"));
            waitForRendering(page);
            mouseClick(findChild(list, "pick-archlinux"));
            compare(findChild(list, "pickedTotal").text, "1 archive selected, 41 MB.");  // small archives in MB, not "0.1 GB"
            mouseClick(findChild(list, "downloadPicked"));
            compare(store.message, "Downloading… you can close this; it carries on.");
            store.downloading = true;
            page.refresh();
            verify(findChild(page, "libraryDownloadProgress").visible);
            store.downloading = false;
            page.refresh();
            compare(store.message, "");  // OfflineDownloadProgress says how it ended
        }

        function test_archives_in_use_show_megabytes_or_gigabytes() {
            store.setUp = true;
            const page = shown(wizardPage);
            compare(page.sizeText(28 * 1024 * 1024), "28 MB");
            compare(page.sizeText(1.2 * gib), "1.2 GB");
            compare(page.sizeText(127e9), "118 GB");
        }

        function test_a_queue_under_way_says_which_archive_and_can_be_stopped() {
            store.downloading = true;
            const page = shown(wizardPage);
            compare(findChild(page, "libraryDownloadProgress").text,
                    "Downloading ArchWiki (2 of 3): 1 GB of 2 GB. It carries on if you close this window.");
            verify(!findChild(page, "libraryDownloadResult").visible);
            verify(!findChild(findChild(page, "archiveChoices"), "downloadPicked").enabled);  // one queue at a time
            mouseClick(findChild(page, "stopLibraryDownload"));
            verify(store.asked.includes("/library/cancel"));
        }

        function test_mirror_check_keeps_queue_active_and_can_be_stopped() {
            store.downloading = true;
            store.downloadState = "checking_mirrors";
            const page = shown(settingsPage);
            compare(findChild(page, "libraryDownloadProgress").text, "Checking download mirror speeds for ArchWiki (2 of 3)…");
            verify(page.downloading);
            store.settings = {ui: {robot_mascot: true, robot_style: "orbit"}};
            store.settings = {ui: {robot_mascot: false}};
            mouseClick(findChild(page, "stopLibraryDownload"));
            verify(store.asked.includes("/library/cancel"));
        }

        function test_settings_keeps_its_buttons_and_waits() {
            const page = shown(settingsPage);
            verify(!store.asked.includes("/library/choices"));
            verify(!page.choosing);
            verify(!findChild(page, "wizardOwnArchive").visible);
            verify(!!shownButton(page, "Open an existing archive…"));
            verify(!!shownButton(page, "Find archives and downloads…"));
        }

        function test_the_page_follows_another_mascot_and_native_while_open_data() {
            return [{tag: "Orbit", ui: {robot_mascot: true, robot_style: "orbit"}, native: false},
                    {tag: "Native", ui: {robot_mascot: false, robot_style: "pip"}, native: true}];
        }

        function test_the_page_follows_another_mascot_and_native_while_open(theme) {
            const page = shown(wizardPage);
            const list = findChild(page, "archiveChoices");
            mouseClick(findChild(list, "browseArchives"));
            waitForRendering(page);
            const before = String(findChild(list, "downloadPicked").accent);
            compare(findChild(list, "pick-archlinux").nativeLook, false);
            store.settings = {ui: theme.ui};
            compare(page.nativeLook, theme.native);
            for (const name of ["downloadPicked", "pick-archlinux", "pick-wikipedia", "edition-wikipedia"])
                compare(findChild(list, name).nativeLook, theme.native, name);
            compare(findChild(page, "archiveLanguage").nativeLook, theme.native);
            compare(findChild(page, "newArchiveUpdates").nativeLook, theme.native);
            if (!theme.native) verify(String(findChild(list, "downloadPicked").accent) !== before);
            const box = findChild(list, "pick-archlinux");  // and the controls still work afterwards
            verify(box.enabled && !box.checked);
            mouseClick(box);
            verify(box.checked);
            compare(findChild(list, "pickedTotal").text, "1 archive selected, 41 MB.");
            box.forceActiveFocus();
            keyClick(Qt.Key_Space);
            verify(!box.checked);
        }
    }
}
