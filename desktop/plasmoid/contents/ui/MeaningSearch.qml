// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs
import QtCore
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * The document meaning index's form (src/happy_bot/semantic_search.py, through
 * `/search/meaning/setup`): choose folders and a model, then index, pause,
 * resume or clear. Indexing reads text, Markdown, PDF, Word and LibreOffice
 * documents, and the text in pictures and scans (OCR), on this computer and
 * keeps passages of them, so the chat AI can search them (its
 * `search_documents` tool) and Find a file can find documents by what they
 * say. A connected LocalContext index is used by the finder when there is no
 * local one. Its progress, and Retry or Start over after a failure, are shown
 * by IndexProgress.qml (the `restart` action starts over).
 *
 * How documents are read is the user's choice, each with a note on its cost
 * in indexing time and index size: reading text in pictures and scans
 * (`ocr`), the largest file to read (`maxFileMb`, a slider whose last step is
 * no limit) and the text read per document (`maxChars`, a slider in pages).
 * They are sent with the folders when indexing starts.
 *
 * Used in two places: the file finder's guide (FinderSetup.qml, `finder`:
 * adds the search field and hits) and the setup wizard's File search step (FirstRunSetup.qml, `guided`: an on/off
 * switch heads the form and greys out the rest while off; it starts on only
 * when an index is already set up. It suggests the whole home folder when none
 * is chosen (src/happy_bot/semantic_search.py `sources` skips what is not the
 * user's to search) and emits `started` once indexing begins, which keeps going in
 * the background. Switching it off deletes an existing index, pausing any
 * indexing first (`setActive`); the documents themselves are never touched.
 * The wizard's Save calls `save`, which starts indexing the chosen folders
 * when they are not indexed yet, so switching on and pressing Save is enough). `page` is the DaemonSettings.qml store whose
 * client makes the requests; the status is polled while indexing.
 */
ColumnLayout {
    id: form
    required property var page
    property bool finder: false
    property bool guided: false
    signal started()
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property string query: ""
    signal openFile(string path)
    property var info: ({})
    property var folders: []
    property string model: ""
    // How documents are read (src/happy_bot/semantic_search.py DEFAULTS): text in pictures and scans,
    // the largest file to read (MB, 0 = no limit) and the text read per document (characters).
    property bool ocr: true
    readonly property bool scansOffered: !SharedUiPreferences.missing.includes("scans")
    property int maxFileMb: 0
    property int maxChars: 5000000
    // The sliders' steps. Sizes in MB, the last (0) meaning no limit; text in characters (~2,000 a page).
    readonly property var fileSizeSteps: [10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 0]
    readonly property var textSteps: [50000, 100000, 200000, 500000, 1000000, 2000000, 5000000, 10000000, 20000000,
                                      50000000]
    function nearestStep(steps, value) {
        let best = 0;
        for (let i = 0; i < steps.length; ++i)
            if (Math.abs(steps[i] - value) < Math.abs(steps[best] - value)) best = i;
        return best;
    }
    // The size slider's step for `mb`: no limit (0) is the last step, not the size nearest to "very large".
    function sizeStep(mb) {
        return mb === 0 ? fileSizeSteps.length - 1 : nearestStep(fileSizeSteps.slice(0, -1), mb);
    }
    function sizeText(mb) {
        return mb === 0 ? Messages.i18n("No limit") : mb >= 1000 ? Messages.i18n("%1 GB", mb / 1000) : Messages.i18n("%1 MB", mb);
    }
    function pagesText(chars) {
        return Messages.i18n("About %1 pages", Math.round(chars / 2000).toLocaleString(Qt.locale(), "f", 0));
    }
    property string notice: ""
    property var hits: []
    property bool searching: false
    property bool submitting: false
    property bool editing: false
    readonly property bool indexing: ["indexing","preparing"].includes(info.phase)
    readonly property bool configured: !!info.model || !!info.local_context
    // Guided only: whether the user wants their documents searched. Elsewhere the form is always active.
    property bool active: !guided
    property bool decided: false  // `active` was set from the first status
    property bool pendingClear: false  // switched off while indexing: clear once the pause has taken

    function setActive(on) {
        active = on;
        notice = "";
        if (on || !info.model) return;
        if (indexing) {
            pendingClear = true;
            change("pause");
        } else {
            change("clear");
        }
    }
    // The wizard's Save: "saved" when there is nothing left to do (off, indexing, or these folders are
    // indexed), "waiting" after asking to index the chosen folders (`started` follows), or "blocked"
    // with a notice when switched on without a folder.
    function save() {
        if (!active || indexing) return "saved";
        const chosen = JSON.stringify([...folders].sort());
        if (info.model === model && JSON.stringify([...(info.folders || [])].sort()) === chosen && info.phase !== "paused"
                && (info.ocr ?? true) === ocr && (info.max_file_mb ?? 0) === maxFileMb && (info.max_chars ?? 5000000) === maxChars)
            return "saved";
        if (!folders.length || !model) {
            notice = Messages.i18n("Choose a folder of documents, or turn Search my documents off.");
            return "blocked";
        }
        change("index");
        return "waiting";
    }
    function apply(data) {
        info = data;
        if (guided && !decided) {
            decided = true;
            active = !!data.model;
        }
        if (pendingClear && !["indexing", "preparing"].includes(data.phase)) {
            pendingClear = false;
            change("clear");
        }
        if (!editing) {
            folders = data.folders || [];
            model = data.model || data.recommended || "";
            ocr = data.ocr ?? true;
            maxFileMb = data.max_file_mb ?? 0;
            maxChars = data.max_chars ?? 5000000;
            if (guided && !folders.length) {
                // The whole home folder: what is not the user's to search is skipped when indexing.
                const home = LocalPaths.path(StandardPaths.writableLocation(StandardPaths.HomeLocation));
                if (home) folders = [home];
            }
        }
    }
    function refresh() {
        page.client.request("GET", "/search/meaning/setup", null, data => apply(data), data => notice = data.error || Messages.i18n("Could not read file search setup."));
    }
    function change(action) {
        submitting = true;
        notice = "";
        page.client.request("POST", "/search/meaning/setup", {action: action, model: model, folders: folders,
                                                                 ocr: ocr, max_file_mb: maxFileMb, max_chars: maxChars}, function(data) {
            submitting = false;
            if (action === "clear") {
                editing = false;
                page.reload();
            }
            if (action === "index") editing = false;
            apply(data);
            if (action === "index") form.started();
        }, function(data) {
            submitting = false;
            notice = data.error || Messages.i18n("Could not change the document index.");
        });
    }
    function search() {
        searching = true;
        hits = [];
        notice = "";
        page.client.request("POST", "/search/meaning", {query: phrase.text}, function(data) {
            searching = false;
            notice = data.message;
            hits = data.hits || [];
        }, function(data) {
            searching = false;
            notice = data.error || Messages.i18n("Search failed. Try again.");
        });
    }
    Component.onCompleted: refresh()
    Timer {
        interval: 1000
        repeat: true
        running: (form.indexing || form.pendingClear) && form.visible
        onTriggered: form.refresh()
    }
    Dialogs.FolderDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: form.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: pick
        title: Messages.i18n("Choose a folder to search")
        onAccepted: {
            const path = LocalPaths.path(selectedFolder);
            form.editing = true;
            if (!form.folders.includes(path)) form.folders = form.folders.concat([path]);
        }
    }
    ThemedControls.Switch {
        objectName: "documentsSwitch"
        visible: form.guided
        Layout.fillWidth: true
        text: Messages.i18n("Search my documents")
        checked: form.active
        enabled: !form.submitting
        onToggled: form.setActive(checked)
    }
    QQC2.Label {
        visible: form.guided && form.active && !!form.info.model
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Turning this off deletes the document index. Your files are not changed.")
    }
    // Refusals and failures, where they are seen (not greyed out with the options below).
    Kirigami.InlineMessage {
        objectName: "documentsNotice"
        Layout.fillWidth: true
        visible: !form.finder && !!form.notice
        type: Kirigami.MessageType.Error
        text: form.notice
    }
    // Everything below is greyed out while the switch is off.
    ColumnLayout {
        id: options
        objectName: "documentsOptions"
        Layout.fillWidth: true
        spacing: form.spacing
        enabled: form.active
        opacity: enabled ? 1 : 0.5

        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: form.info.local_context && !form.info.model
                ? Messages.i18n("Your connected LocalContext index is available for meaning search.")
                : Messages.i18n("Lets Happy Bot answer from your own documents, and find them by describing what they say. Happy Bot reads the text, Markdown, PDF, Word and LibreOffice files in the folders you choose, and the text in pictures and scans (such as a photo of a driver's licence), and indexes them on this computer. Hidden folders, program files and anything KDE's File Search excludes are skipped automatically. When you ask about them, the passages it finds go to the AI you chat with. Works best with English.")
        }
        RowLayout {
            visible: form.finder && form.configured
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: phrase
                Layout.fillWidth: true
                text: form.query
                placeholderText: Messages.i18n("Describe a document…")
                onAccepted: if (text.trim() && !form.searching) form.search()
            }
            ThemedControls.Button {
                objectName: "runMeaningSearch"
                text: form.searching ? Messages.i18n("Searching…") : Messages.i18n("Find by meaning")
                enabled: !!phrase.text.trim() && !form.searching
                onClicked: form.search()
            }
        }
        QQC2.Label {
            // The finder's search outcome ("Matches from document embeddings."), under the search field.
            visible: form.finder && !!form.notice
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: form.notice
        }
        Repeater {
            model: form.hits
            ThemedControls.Button {
                id: hit
                required property var modelData
                text: modelData.title
                icon.name: "document-open"
                onClicked: form.openFile(modelData.location)
                AssistantToolTip { visible: hit.hovered; text: hit.modelData.location; nativeLook: form.nativeLook; accent: form.accent }
            }
        }
        ThemedControls.Button {
            visible: form.configured && !form.editing && !form.indexing
            text: Messages.i18n("Manage indexed folders…")
            onClicked: form.editing = true
        }
        ColumnLayout {
            visible: !form.configured || form.editing || form.indexing
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("The first time, Happy Bot downloads its indexing software from PyPI and the selected model from Hugging Face. Allow about 500 MiB of disk space, plus the index. On the test computer the two models used about 120 and 165 MiB of RAM while indexing. Happy Bot then checks the folders for new and changed documents every few hours.")
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                QQC2.Label {
                    text: Messages.i18n("Detail:")
                }
                // Low detail: the 2M model (faster, less memory). High detail: the 8M model (better matches).
                // The recommended one is what fits this computer (semantic_search.Index.status).
                AssistantComboBox {
                    id: models
                    objectName: "documentsDetail"
                    Layout.fillWidth: true
                    nativeLook: form.nativeLook
                    accent: form.accent
                    readonly property var choices: form.info.choices || []
                    Accessible.name: Messages.i18n("Detail")
                    enabled: !form.indexing
                    model: choices.map(item =>
                        (item.id.endsWith("2M") ? Messages.i18n("Low detail") : Messages.i18n("High detail")) + " · " + Math.round(item.size) + " MB"
                        + (item.id === form.info.recommended ? " · " + Messages.i18n("Recommended") : ""))
                    currentIndex: choices.findIndex(item => item.id === form.model)
                    onActivated: index => {
                        form.editing = true;
                        form.model = choices[index].id;
                    }
                }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("High detail finds better matches but uses more memory and takes longer to index. Low detail is quicker and suits older computers.")
            }
            // How documents are read. Each note says what the choice costs in indexing time and index size.
            SetupCheckBox {
                objectName: "documentsOcr"
                visible: form.scansOffered
                Layout.fillWidth: true
                text: Messages.i18n("Read text in pictures and scans")
                checked: form.ocr
                enabled: !form.indexing
                onToggled: { form.editing = true; form.ocr = checked; }
            }
            QQC2.Label {
                visible: form.scansOffered
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("Finds scans and photos of documents, such as a driver's licence. It makes the first indexing much slower: a second or more for every picture and scanned page, so a large photo collection can take hours. The index grows only by the text found; photos without words add nothing.")
            }
            RowLayout {
                Layout.fillWidth: true
                QQC2.Label { text: Messages.i18n("Largest file to read:") }
                QQC2.Label {
                    objectName: "documentsFileSizeValue"
                    Layout.fillWidth: true
                    font.weight: Font.DemiBold
                    text: form.sizeText(form.maxFileMb)
                }
            }
            ThemedControls.Slider {
                objectName: "documentsFileSize"
                wheelEnabled: false  // scrolling the page past it must not change it
                Layout.fillWidth: true
                Accessible.name: Messages.i18n("Largest file to read")
                from: 0
                to: form.fileSizeSteps.length - 1
                stepSize: 1
                snapMode: QQC2.Slider.SnapAlways
                // A Binding, not a plain one: dragging would end that, and a later status could no longer move it.
                Binding on value { value: form.sizeStep(form.maxFileMb) }
                enabled: !form.indexing
                onMoved: { form.editing = true; form.maxFileMb = form.fileSizeSteps[Math.round(value)]; }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("Files larger than this are left out. Big files are often the ones worth finding (manuals, scanned reports), but the largest take longest to read. Indexing time and index size follow how much text a file holds more than its size: a 500 MB scan of photos adds little text.")
            }
            RowLayout {
                Layout.fillWidth: true
                QQC2.Label { text: Messages.i18n("Text read from each document:") }
                QQC2.Label {
                    objectName: "documentsTextValue"
                    Layout.fillWidth: true
                    font.weight: Font.DemiBold
                    text: form.pagesText(form.maxChars)
                }
            }
            ThemedControls.Slider {
                objectName: "documentsTextLimit"
                wheelEnabled: false  // scrolling the page past it must not change it
                Layout.fillWidth: true
                Accessible.name: Messages.i18n("Text read from each document")
                from: 0
                to: form.textSteps.length - 1
                stepSize: 1
                snapMode: QQC2.Slider.SnapAlways
                Binding on value { value: form.nearestStep(form.textSteps, form.maxChars) }
                enabled: !form.indexing
                onMoved: { form.editing = true; form.maxChars = form.textSteps[Math.round(value)]; }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("More text finds things deep inside long documents. Each 1,000 pages of text adds about 4 to 6 MB to the index and some indexing time; most documents are far shorter than the limit, so a high limit costs only for the long ones. Changing this or the picture setting reads your documents again.")
            }
            Repeater {
                model: form.folders
                RowLayout {
                    required property string modelData
                    Layout.fillWidth: true
                    QQC2.Label { Layout.fillWidth: true; wrapMode: Text.WrapAnywhere; text: parent.modelData }
                    ThemedControls.Button {
                        text: Messages.i18n("Remove")
                        enabled: !form.indexing
                        onClicked: { form.editing = true; form.folders = form.folders.filter(p => p !== parent.modelData); }
                    }
                }
            }
            Flow {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                ThemedControls.Button {
                    text: Messages.i18n("Choose folder…")
                    enabled: !form.indexing && !form.submitting
                    onClicked: pick.open()
                }
                ThemedControls.Button {
                    objectName: "indexDocuments"
                    text: form.info.phase === "paused" ? Messages.i18n("Resume indexing") : Messages.i18n("Index selected folders")
                    visible: !form.indexing
                    enabled: form.folders.length > 0 && !!form.model && !form.submitting
                    onClicked: form.change("index")
                }
                ThemedControls.Button {
                    text: Messages.i18n("Pause indexing")
                    visible: form.indexing
                    onClicked: form.change("pause")
                }
                ThemedControls.Button {
                    text: Messages.i18n("Clear local index")
                    visible: !!form.info.model && !form.indexing
                    onClicked: { form.hits = []; form.change("clear"); }
                }
            }
        }
        // Progress while indexing; after a failure, why, with Retry and Start over (IndexProgress.qml).
        IndexProgress {
            Layout.fillWidth: true
            info: form.info
            busy: form.submitting
            nativeLook: form.nativeLook
            accent: form.accent
            onRetry: form.change("index")  // continues: what is indexed and unchanged is not read again
            onStartOver: form.change("restart")
        }
    }
}
