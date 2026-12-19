// Draw the shared assistant pages against a live private daemon and save
// each one as a PNG. compare.sh runs this file twice: with the original KDE
// package and the Python daemon, then with the Rust package and daemon.
// The scene, sizes and the order of pages are identical in both runs.
import QtQuick
import QtTest
import "../ui" as HappyBot

Item {
    id: root
    width: 760
    height: 1100
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }
    function i18np(one, many, count, ...values) {
        return (count === 1 ? one : many).replace(/%1/g, count).replace(/%(\d+)/g,
            (match, number) => values[number - 2] ?? match);
    }
    function i18nc(context, text, ...values) { return i18n(text, ...values); }
    function i18ncp(context, one, many, count, ...values) { return i18np(one, many, count, ...values); }

    Rectangle {
        anchors.fill: parent
        color: "#232629"
    }
    HappyBot.ResultsView {
        id: view
        width: 720
        heightInGridUnits: 40
        session: HappyBot.AssistantSession {
            id: session
            configuredUrl: Snapshot.url
        }
    }
    TestCase {
        name: "Snapshot"
        when: windowShown
        function settle() {
            tryVerify(() => session.uiLoaded, 8000);
            wait(1500);
        }
        function save(name) {
            const image = grabImage(view);
            image.save(Snapshot.out + "/" + name + ".png");
        }
        function test_pages() {
            settle();
            save("01-home");
            const pages = [["02-recent", () => session.showRecent()],
                           ["03-calendar", () => session.showCalendar()],
                           ["04-quick-settings", () => session.showQuickSettings()],
                           ["05-tasks", () => session.showTasks()],
                           ["06-system", () => session.showSystemInfo()],
                           ["07-pictures", () => session.showPictures("")]];
            for (const [name, open] of pages) {
                session.clearSearch();
                wait(300);
                open();
                // The reference daemon takes over 3 s to read Quick settings.
                wait(5000);
                save(name);
            }
            session.clearSearch();
            wait(300);
            if (Snapshot.conversation) {
                session.openConversation(Snapshot.conversation);
                wait(2500);
                save("08-conversation");
                session.clearSearch();
                wait(300);
            }
        }
        // Each setup page that takes the settings store, at the dialog's size.
        function test_setup() {
            if (Snapshot.pagesOnly) skip("PAGES_ONLY");
            tryVerify(() => store.ready, 8000)
            view.visible = false;
            frame.visible = true;
            const pages = ["SetupOverview", "HomeSetup", "OfficeSetup", "OfflineLibrarySetup", "PhotoSetup",
                           "PictureSetup", "PimSetup", "SetupVoice", "SetupReadAloud", "HandsFreeSetup",
                           "SetupRoutines", "SetupHistory", "SetupBehavior"];
            for (const [index, name] of pages.entries()) {
                const component = Qt.createComponent(Qt.resolvedUrl("../ui/" + name + ".qml"));
                if (component.status !== Component.Ready) {
                    console.warn("Snapshot: cannot load " + name + ": " + component.errorString());
                    continue;
                }
                const item = component.createObject(frame, {page: store, width: frame.width});
                verify(item, name);
                wait(3000);
                grabImage(frame).save(Snapshot.out + "/" + String(40 + index) + "-setup-" + name + ".png");
                item.destroy();
                wait(100);
            }
            frame.visible = false;
            view.visible = true;
        }
        // Each settings section, created alone at the dialog's page size.
        function test_settings() {
            if (Snapshot.pagesOnly) skip("PAGES_ONLY");
            // grabImage reads the window, so only the frame may be showing.
            view.visible = false;
            frame.visible = true;
            const sections = ["Setup", "ChatModels", "Appearance", "Behavior", "Panel", "History",
                              "Notifications", "Sounds", "Routines", "KeyboardShortcuts", "Advanced"];
            for (const [index, name] of sections.entries()) {
                const component = Qt.createComponent(Qt.resolvedUrl("../ui/Config" + name + ".qml"));
                if (component.status !== Component.Ready) {
                    console.warn("Snapshot: cannot load Config" + name + ": " + component.errorString());
                    continue;
                }
                const page = component.createObject(frame, {width: frame.width, height: frame.height});
                verify(page, name);
                wait(3000);
                grabImage(frame).save(Snapshot.out + "/" + String(20 + index) + "-settings-" + name + ".png");
                page.destroy();
                wait(100);
            }
        }
    }
    HappyBot.DaemonSettings {
        id: store
        visible: false
    }
    Rectangle {
        id: frame
        x: 0
        y: 0
        visible: false
        width: 900
        height: 760
        color: palette.window
        clip: true
    }
}
