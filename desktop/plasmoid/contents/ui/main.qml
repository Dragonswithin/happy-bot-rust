// Inline Plasma field. Results stay in a separate, non-focusable popup so that
// arrows, Enter and Escape continue to reach the field on the panel.
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasmoid

PlasmoidItem {
    id: root
    readonly property bool supported: Qt.platform.pluginName.startsWith("wayland")
    readonly property bool horizontal: Plasmoid.formFactor !== PlasmaCore.Types.Vertical
    readonly property int barWidth: Math.max(8, Math.min(60, Plasmoid.configuration.barWidth || 14))
    property bool wantsInput: false
    readonly property alias session: session
    readonly property alias resultsDialog: popup

    Plasmoid.icon: "system-search"
    Plasmoid.status: !supported ? PlasmaCore.Types.HiddenStatus
        : wantsInput ? PlasmaCore.Types.AcceptingInputStatus : PlasmaCore.Types.ActiveStatus
    preferredRepresentation: horizontal ? fullRepresentation : compactRepresentation
    activationTogglesExpanded: !horizontal
    toolTipMainText: qsTr("Happy Bot Search")
    toolTipSubText: !supported ? qsTr("Happy Bot requires a Wayland session")
                              : session.problem || qsTr("Search files and applications")

    function focusBar() {
        if (!supported)
            return
        wantsInput = true
        release.stop()
        Qt.callLater(function() {
            if (root.wantsInput && root.fullRepresentationItem)
                root.fullRepresentationItem.takeFocus()
        })
    }
    function dismiss() {
        wantsInput = false
        session.dismiss()
        if (fullRepresentationItem && horizontal)
            fullRepresentationItem.releaseFocus()
    }
    Connections {
        target: Plasmoid
        function onActivated() {
            if (root.horizontal)
                root.focusBar()
        }
    }
    onExpandedChanged: {
        if (!horizontal && expanded)
            focusBar()
        else if (!horizontal)
            dismiss()
    }

    SearchSession {
        id: session
        enabled: root.supported
        configuredUrl: Plasmoid.configuration.daemonUrl || ""
        onOpened: {
            root.dismiss()
            if (!root.horizontal)
                root.expanded = false
        }
    }
    // Let a pointer click in the popup finish before releasing panel focus.
    Timer {
        id: release
        interval: 230
        onTriggered: {
            if (!session.opening)
                root.dismiss()
        }
    }
    compactRepresentation: Controls.ToolButton {
        enabled: root.supported
        icon.name: "system-search"
        Accessible.name: qsTr("Happy Bot Search")
        onClicked: root.expanded = !root.expanded
    }
    fullRepresentation: Item {
        id: host
        Layout.minimumWidth: Kirigami.Units.gridUnit * (root.horizontal ? root.barWidth : 20)
        Layout.preferredWidth: root.horizontal ? Layout.minimumWidth : 560
        Layout.maximumWidth: root.horizontal ? Layout.minimumWidth : Infinity
        Layout.fillHeight: true
        Layout.minimumHeight: root.horizontal ? 1 : 315
        Layout.preferredHeight: root.horizontal ? Kirigami.Units.gridUnit * 2 : 460

        function takeFocus() {
            if (root.horizontal)
                field.takeFocus()
            else if (page.item)
                page.item.takeFocus()
        }
        function releaseFocus() {
            field.input.clear()
            field.input.focus = false
        }

        SearchField {
            id: field
            objectName: "panelSearch"
            visible: root.horizontal && root.supported
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            height: Math.min(parent.height, implicitHeight)
            session: root.session
            inPanel: true
            onFocusRequested: root.focusBar()
            onEscaped: root.dismiss()
            readonly property bool editing: input.activeFocus && Window.active
            onEditingChanged: {
                if (editing)
                    release.stop()
                else if (root.wantsInput && root.horizontal)
                    release.restart()
            }
        }
        Loader {
            id: page
            anchors.fill: parent
            active: !root.horizontal && root.supported
            sourceComponent: SearchPage {
                session: root.session
                onDismissed: root.expanded = false
            }
        }
    }
    PlasmaCore.Dialog {
        id: popup
        objectName: "panelResultsPopup"
        visualParent: root.fullRepresentationItem
        location: Plasmoid.location
        flags: Qt.WindowStaysOnTopHint | Qt.WindowDoesNotAcceptFocus
        hideOnWindowDeactivate: false
        backgroundHints: PlasmaCore.Dialog.NoBackground
        visible: root.horizontal && root.wantsInput && session.state.active
        mainItem: SearchResults {
            session: root.session
            panel: true
            width: Math.max(popup.visualParent?.width ?? 0,
                            Kirigami.Units.gridUnit * (root.session.ui.popup_width ?? 30))
            height: Math.min(naturalHeight, Kirigami.Units.gridUnit * (root.session.ui.popup_height ?? 26))
        }
    }
}
