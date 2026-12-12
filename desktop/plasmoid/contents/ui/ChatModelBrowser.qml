// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2

ColumnLayout {
    id: browser
    required property var models
    required property var recommended
    required property string everydayModel
    required property string generalModel
    required property color accent
    required property bool nativeLook
    signal selected(string name)
    property int limit: 4
    readonly property string recommendedName: purpose.currentIndex === 3
        ? (models.find(item => item.harder_questions)?.model || "") : (recommended?.model || "")
    readonly property var matches: {
        const query = search.text.trim().toLowerCase();
        const rows = models.filter(item => item.model.toLowerCase().includes(query)
            && (purpose.currentIndex === 0
                || (purpose.currentIndex === 1 && item.model === everydayModel)
                || (purpose.currentIndex === 2 && item.vision)
                || (purpose.currentIndex === 3 && item.harder_questions === true)));
        return rows.sort((a, b) => {
            if (order.currentIndex === 1) return (a.downloaded ? 0 : a.download_gb) - (b.downloaded ? 0 : b.download_gb);
            if (order.currentIndex === 2) return a.memory_gib - b.memory_gib;
            return Number(b.model === recommendedName) - Number(a.model === recommendedName);
        });
    }
    onMatchesChanged: limit = 4
    ThemedControls.TextField {
        id: search
        objectName: "modelBrowserSearch"
        Layout.fillWidth: true
        placeholderText: Messages.i18n("Search models by name")
        Accessible.name: placeholderText
    }
    QQC2.Label { text: Messages.i18n("What do you want to do?") }
    AssistantComboBox {
        id: purpose
        objectName: "modelBrowserPurpose"
        Layout.fillWidth: true
        Accessible.name: Messages.i18n("What do you want to do?")
        model: [Messages.i18n("All tasks"), Messages.i18n("Everyday questions and tasks"), Messages.i18n("Read pictures and screenshots"), Messages.i18n("Get help with harder questions")]
    }
    QQC2.Label { text: Messages.i18n("Sort by") }
    AssistantComboBox {
        id: order
        objectName: "modelBrowserOrder"
        Layout.fillWidth: true
        Accessible.name: Messages.i18n("Sort models by")
        model: [Messages.i18n("Recommended for this computer"), Messages.i18n("Smallest download"), Messages.i18n("Least memory needed")]
    }
    QQC2.Label {
        visible: !browser.matches.length
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("No matching models. Try another task or search name.")
    }
    Repeater {
        model: browser.matches.slice(0, browser.limit)
        SetupChoice {
            required property var modelData
            objectName: "browseModel-" + modelData.model
            accent: browser.accent
            nativeLook: browser.nativeLook
            text: modelData.model === browser.recommendedName ? Messages.i18n("%1 (recommended)", modelData.model) : modelData.model
            hint: [modelData.model === browser.everydayModel ? Messages.i18n("Everyday assistant") : "",
                   modelData.model === browser.generalModel ? Messages.i18n("General-purpose chat") : "",
                   modelData.vision ? Messages.i18n("Reads pictures") : Messages.i18n("Text chat"),
                   modelData.downloaded ? Messages.i18n("Already downloaded") : Messages.i18n("%1 GB download", modelData.download_gb),
                   Messages.i18n("About %1 GiB of memory", modelData.memory_gib)].filter(Boolean).join(" · ")
            symbol: modelData.vision ? "viewimage" : "view-conversation-balloon-symbolic"
            onClicked: browser.selected(modelData.model)
        }
    }
    ThemedControls.Button {
        visible: browser.matches.length > browser.limit
        text: Messages.i18n("Show more (%1 remaining)", browser.matches.length - browser.limit)
        onClicked: browser.limit += 4
    }
}
