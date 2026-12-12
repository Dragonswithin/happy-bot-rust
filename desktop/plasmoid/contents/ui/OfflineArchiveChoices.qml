/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * The offline library's list of archives to download, shown by
 * OfflineLibrarySetup.qml under its choices.
 *
 * `offers` and `groups` come from `POST /library/choices`
 * (src/happy_bot/offline_setup.py): every archive Happy Bot lists, under its
 * group's heading, with a tick box, its size, what it is, and a mark when it
 * is recommended for this computer (with the reason), already in use, already
 * on this computer, or too big for the free space. An archive Kiwix makes in
 * several editions has a chooser for them, and one that exists only in
 * English says so when another language was asked for. A group opens and
 * closes from its heading; groups holding a recommendation start open.
 *
 * The main action downloads the recommended editions directly. The optional browser
 * keeps its own selection and edition choices for a custom download.
 */
ColumnLayout {
    id: list

    required property var offers
    required property var groups
    property real free: 0
    property real margin: 0
    property string language: ""
    property bool busy: false
    readonly property var recommendations: offers.filter(o => o.recommended)
        .map(o => ({title:o.title, item:o.editions.find(e => e.book === o.edition)}))
        .filter(r => r.item && !r.item.in_use)
    readonly property real recommendedBytes: recommendations.reduce((sum, r) => sum + r.item.size, 0)
    readonly property bool browsing: browse.checked || recommendations.length === 0
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal downloadRequested(var books)

    property var picked: ({})
    property var edition: ({})
    property var open: ({})
    readonly property var pickedEditions: offers.filter(offer => picked[offer.id] === true)
        .map(offer => list.chosen(offer)).filter(item => !item.in_use)
    readonly property real pickedBytes: pickedEditions.reduce((sum, item) => sum + item.size, 0)
    readonly property bool pickedFit: pickedEditions.every(item => item.fits) && pickedBytes + margin < free

    spacing: Kirigami.Units.smallSpacing
    onOffersChanged: reset()
    Component.onCompleted: reset()

    function chosen(offer) {
        return offer.editions.find(item => item.book === list.edition[offer.id]) || offer.editions[0];
    }

    function sizeText(bytes) {
        const gigabytes = bytes / 1024 / 1024 / 1024;
        if (gigabytes >= 0.95)
            return Messages.i18n("%1 GB", gigabytes >= 10 ? Math.round(gigabytes) : Math.round(gigabytes * 10) / 10);
        return Messages.i18n("%1 MB", Math.max(1, Math.round(bytes / 1024 / 1024)));
    }

    function recommended() {
        const ticks = {};
        for (const offer of list.offers)
            if (offer.recommended) ticks[offer.id] = true;
        return ticks;
    }

    function reset() {
        const editions = {};
        const groups = {};
        for (const offer of list.offers) {
            editions[offer.id] = offer.edition;
            if (offer.recommended) groups[offer.group] = true;
        }
        list.edition = editions;
        list.open = groups;
        list.picked = ({});
    }

    function tick(id, on) {
        const ticks = Object.assign({}, list.picked);
        if (on) ticks[id] = true;
        else delete ticks[id];
        list.picked = ticks;
    }

    function chooseEdition(id, book) {
        const editions = Object.assign({}, list.edition);
        editions[id] = book;
        list.edition = editions;
    }

    function toggleGroup(id) {
        const groups = Object.assign({}, list.open);
        groups[id] = !groups[id];
        list.open = groups;
    }

    Kirigami.Heading {
        Layout.fillWidth: true
        level: 4
        text: Messages.i18n("Archives to download")
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: list.recommendations.length > 0 && !list.browsing
        wrapMode: Text.Wrap
        text: list.recommendations.map(r => r.item.label ? r.title + " (" + r.item.label + ")" : r.title).join(", ")
    }
    SetupButton {
        objectName: "downloadRecommended"
        accent: list.accent
        nativeLook: list.nativeLook
        primary: true
        icon.name: "download"
        visible: list.recommendations.length > 0 && !list.browsing
        text: Messages.i18n("Download recommended · %1", list.sizeText(list.recommendedBytes))
        enabled: !list.busy && list.recommendedBytes + list.margin < list.free && list.recommendations.every(r => r.item.fits)
        onClicked: list.downloadRequested(list.recommendations.map(r => r.item.book))
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !list.browsing && list.recommendedBytes + list.margin >= list.free
        wrapMode: Text.Wrap
        text: Messages.i18n("The recommended archives need more space. Browse archives for a smaller download.")
    }
    ThemedControls.Button {
        id: browse
        objectName: "browseArchives"
        visible: list.recommendations.length > 0
        checkable: true
        text: checked ? Messages.i18n("Back to recommended") : Messages.i18n("Browse archives…")
    }

    RowLayout {
        visible: list.browsing
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.Button {
            objectName: "selectRecommended"
            visible: list.offers.some(offer => offer.recommended)
            text: Messages.i18n("Select recommended")
            icon.name: "favorite"
            enabled: !list.busy
            onClicked: list.picked = list.recommended()
        }
        ThemedControls.Button {
            objectName: "clearPicks"
            text: Messages.i18n("Clear")
            icon.name: "edit-clear"
            enabled: !list.busy && Object.keys(list.picked).length > 0
            onClicked: list.picked = ({})
        }
    }

    RowLayout {
        visible: list.browsing
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.smallSpacing
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label {
            objectName: "pickedTotal"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: list.pickedFit ? Kirigami.Theme.textColor : Kirigami.Theme.negativeTextColor
            text: list.pickedEditions.length === 0 ? Messages.i18n("Tick the archives you want.")
                : !list.pickedFit ? Messages.i18n("%1 selected does not fit: %2 are free.", list.sizeText(list.pickedBytes),
                                         list.sizeText(list.free))
                : list.pickedEditions.length === 1 ? Messages.i18n("1 archive selected, %1.", list.sizeText(list.pickedBytes))
                : Messages.i18n("%1 archives selected, %2.", list.pickedEditions.length, list.sizeText(list.pickedBytes))
        }
        SetupButton {
            objectName: "downloadPicked"
            accent: list.accent
            nativeLook: list.nativeLook
            primary: true
            text: Messages.i18n("Download selected")
            icon.name: "download"
            enabled: list.pickedEditions.length > 0 && list.pickedFit && !list.busy
            onClicked: list.downloadRequested(list.pickedEditions.map(item => item.book))
        }
    }

    Repeater {
        model: list.browsing ? list.groups.filter(group => list.offers.some(offer => offer.group === group.id)) : []

        ColumnLayout {
            id: section
            required property var modelData
            readonly property var entries: list.offers.filter(offer => offer.group === modelData.id)
            readonly property int ticked: entries.filter(offer => list.picked[offer.id] === true).length
            readonly property bool shown: list.open[modelData.id] === true
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            ThemedControls.ToolButton {
                objectName: "group-" + section.modelData.id
                Layout.fillWidth: true
                icon.name: section.shown ? "arrow-down" : "arrow-right"
                text: section.ticked > 0
                    ? Messages.i18n("%1 · %2 of %3 selected", section.modelData.title, section.ticked, section.entries.length)
                    : Messages.i18n("%1 · %2", section.modelData.title, section.entries.length)
                Accessible.name: section.modelData.title
                font.weight: Font.DemiBold
                onClicked: list.toggleGroup(section.modelData.id)
            }

            Repeater {
                model: section.shown ? section.entries : []

                ColumnLayout {
                    id: row
                    required property var modelData
                    readonly property var item: list.chosen(modelData)
                    readonly property bool ticked: item.in_use || list.picked[modelData.id] === true
                    readonly property string mark: item.in_use ? Messages.i18n("In use")
                        : modelData.on_disk ? Messages.i18n("On this computer")
                        : !item.fits ? Messages.i18n("Does not fit")
                        : modelData.recommended ? Messages.i18n("Recommended") : ""
                    Layout.fillWidth: true
                    Layout.leftMargin: Kirigami.Units.gridUnit
                    spacing: 0

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Kirigami.Units.smallSpacing

                        SetupCheckBox {
                            id: box
                            objectName: "pick-" + row.modelData.id
                            Layout.fillWidth: true
                            text: row.modelData.title
                            checked: row.ticked
                            enabled: !row.item.in_use && row.item.fits && !list.busy
                            // A click sets `checked` itself, which would stop it following the list's ticks.
                            onToggled: {
                                list.tick(row.modelData.id, checked);
                                checked = Qt.binding(() => row.ticked);
                            }
                        }
                        QQC2.Label {
                            visible: row.mark.length > 0
                            text: row.mark
                            color: row.item.fits || row.item.in_use ? Kirigami.Theme.positiveTextColor
                                                                   : Kirigami.Theme.neutralTextColor
                            font: Kirigami.Theme.smallFont
                        }
                        AssistantComboBox {
                            objectName: "edition-" + row.modelData.id
                            visible: row.modelData.editions.length > 1
                            Accessible.name: Messages.i18n("Edition of %1", row.modelData.title)
                            enabled: !list.busy
                            model: row.modelData.editions.map(item => item.label)
                            currentIndex: Math.max(0, row.modelData.editions.findIndex(item => item.book === row.item.book))
                            onActivated: index => list.chooseEdition(row.modelData.id, row.modelData.editions[index].book)
                        }
                        QQC2.Label {
                            text: list.sizeText(row.item.size)
                        }
                    }

                    QQC2.Label {
                        Layout.fillWidth: true
                        Layout.leftMargin: box.indicator.width + box.spacing
                        Layout.bottomMargin: Kirigami.Units.smallSpacing
                        wrapMode: Text.Wrap
                        font: Kirigami.Theme.smallFont
                        opacity: 0.8
                        text: [row.modelData.description,
                               row.modelData.editions.length > 1 ? row.item.detail : "",
                               row.modelData.recommended ? row.modelData.reason : "",
                               row.modelData.language === "en" && list.language !== "en" ? Messages.i18n("In English.") : ""]
                            .filter(part => !!part).join(" ")
                    }
                }
            }
        }
    }

}
