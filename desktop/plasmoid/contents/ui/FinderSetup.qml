// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

PopupScrollView {
    id: guide
    required property string feature
    required property var session
    signal done()
    signal dismissed()
    QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff

    QtObject {
        id: guidePage
        readonly property var client: guide.session
        property var settings: null
        property string problem: ""
        function report(message, error) { problem = error ? message : ""; }
        function reload() { guide.session.refreshStatus(); }
    }

    contentItem: Flickable {
        // Flickable.acceptedButtons needs Qt 6.9. Older Qt (Debian 13) lacks it.
        Component.onCompleted: if ("acceptedButtons" in this) acceptedButtons = Qt.NoButton
        contentWidth: width
        contentHeight: form.implicitHeight + 2 * guide.popup.inset
        ColumnLayout {
            id: form
            x: guide.popup.inset
            y: guide.popup.inset
            width: parent.width - 2 * x
            spacing: Kirigami.Units.largeSpacing
            RowLayout {
                Layout.fillWidth: true
                Kirigami.Heading {
                    Layout.fillWidth: true
                    level: 4
                    wrapMode: Text.Wrap
                    text: guide.feature === "meaning" ? Messages.i18n("Find files by meaning") : guide.feature === "library" ? Messages.i18n("Set up the offline library")
                        : guide.feature === "web_search" ? Messages.i18n("Set up web search") : Messages.i18n("Set up file search")
                }
                ThemedControls.Button {
                    text: Messages.i18n("Back to search")
                    onClicked: guide.dismissed()
                }
            }
            Kirigami.InlineMessage {
                visible: !!guidePage.problem
                Layout.fillWidth: true
                text: guidePage.problem
                type: Kirigami.MessageType.Error
            }
            Loader {
                Layout.fillWidth: true
                sourceComponent: guide.feature === "meaning" ? meaningComponent : guide.feature === "library" ? libraryComponent : searchComponent
                Component {
                    id: meaningComponent
                    MeaningSearch {
                        page: guidePage
                        finder: true
                        accent: guide.popup.accent
                        nativeLook: guide.popup.nativeLook
                        query: guide.popup.inputText
                        onOpenFile: path => guide.session.openLocation(path)
                    }
                }
                Component {
                    id: searchComponent
                    RoleChooser {
                        page: guidePage
                        role: guide.feature
                        onDone: guide.done()
                    }
                }
                Component {
                    id: libraryComponent
                    OfflineLibrarySetup {
                        page: guidePage
                        onLibraryReady: {
                            guide.session.libraryReady = true;
                            guide.done();
                        }
                    }
                }
            }
        }
    }
}
