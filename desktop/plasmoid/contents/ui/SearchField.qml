import QtQuick
import QtQuick.Controls as Controls

FocusScope {
    id: bar
    required property var session
    property bool inPanel: false
    property bool logoOpen: false
    property var panelResults: null
    property bool home: false
    property bool tucked: false
    property Component panelIcon
    readonly property var theme: session.theme
    readonly property alias text: field.text
    readonly property alias input: field
    readonly property int buttonInset: Math.max(2, Math.round(theme.gap * 0.75))
    signal focusRequested()
    signal escaped()
    signal logoClicked()
    signal menuRequested()
    signal navigationRequested()

    implicitWidth: theme.unit * 11
    implicitHeight: Math.max(theme.touch + (inPanel ? 0 : buttonInset * 2),
                            field.contentHeight + 2 * theme.gap)
    function takeFocus() {
        field.forceActiveFocus(Qt.ShortcutFocusReason)
        if (!session.state.active)
            session.edit(field.text)
    }
    function clear() {
        field.clear()
        session.dismiss()
    }
    function move(step) {
        if (home)
            navigationRequested()
        if (panelResults?.menuOpen) {
            panelResults.moveMenu(step)
            return
        }
        if (!session.state.active)
            session.edit(field.text)
        session.state.move(step)
    }
    function accept() {
        if (home)
            navigationRequested()
        else if (panelResults?.menuOpen)
            panelResults.acceptMenu()
        else if (inPanel && !text.trim() && !session.state.selected)
            logoClicked()
        else
            session.accept(text)
    }

    Controls.TextField {
        id: field
        objectName: "searchField"
        anchors.fill: parent
        focus: !bar.inPanel
        activeFocusOnTab: !bar.tucked || activeFocus
        readOnly: bar.session.opening || bar.session.recovery
        maximumLength: 500
        selectByMouse: true
        hoverEnabled: true
        leftPadding: bar.inPanel ? bar.theme.touch : bar.theme.smallIcon + 3 * bar.theme.gap
        rightPadding: bar.theme.gap + (send.visible ? send.width + bar.buttonInset : 0)
            + (attach.visible ? attach.width + bar.theme.gap : 0)
            + (spinner.visible ? spinner.width + bar.theme.gap : 0)
        placeholderText: bar.session.recovery ? qsTr("Settings need attention")
            : bar.inPanel || bar.home ? qsTr("Ask or search anything…") : qsTr("Type an app or file name…")
        color: bar.inPanel ? bar.theme.text : bar.theme.ink
        placeholderTextColor: bar.theme.readable(bar.theme.quiet, fill.color, 4.5)
        selectionColor: bar.theme.nativeLook ? bar.theme.palette.highlight : bar.theme.accent
        selectedTextColor: bar.theme.readable(bar.theme.palette.highlightedText, selectionColor, 4.5)
        Accessible.name: qsTr("Search files and applications")
        Accessible.description: bar.session.state.selected?.title ?? bar.session.problem
        onTextEdited: bar.session.edit(text)
        onPressed: {
            if (!bar.session.state.active)
                bar.session.edit(text)
        }
        Keys.onDownPressed: bar.move(1)
        Keys.onUpPressed: bar.move(-1)
        Keys.onReturnPressed: bar.accept()
        Keys.onEnterPressed: bar.accept()
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Menu || (event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier))) {
                bar.menuRequested()
                event.accepted = true
            }
        }
        Keys.onEscapePressed: {
            if (bar.panelResults?.menuOpen) {
                bar.panelResults.closeMenu()
            } else if (bar.inPanel && text.length) {
                clear()
                bar.session.edit("")
            } else {
                bar.clear()
                bar.escaped()
            }
        }

        background: Rectangle {
            id: fill
            radius: bar.theme.corner * (bar.inPanel && bar.theme.nativeLook ? 1 : 2)
            color: bar.inPanel && !bar.theme.nativeLook
                ? bar.theme.mix(bar.theme.accent, bar.theme.base, field.hovered ? 0.24 : 0.13)
                : bar.theme.base
            border.width: field.activeFocus && bar.inPanel && !bar.theme.nativeLook ? 2 : 1
            border.color: field.activeFocus ? bar.theme.accent : bar.inPanel && !bar.theme.nativeLook
                ? bar.theme.transparent(bar.theme.accent, 0.38) : bar.theme.transparent(bar.theme.text, 0.25)
        }
    }

    SearchIcon {
        anchors.left: parent.left
        anchors.leftMargin: bar.inPanel ? Math.round((bar.theme.touch - width) / 2) : bar.theme.gap * 2
        anchors.verticalCenter: parent.verticalCenter
        visible: !bar.inPanel || !mascot.item
        theme: bar.theme
        assistant: bar.inPanel
        name: "edit-find"
        symbolic: !bar.inPanel
        fallback: "⌕"
        opacity: bar.inPanel ? 0.8 : 1
    }
    Loader {
        id: mascot
        anchors.centerIn: logo
        width: bar.theme.smallIcon
        height: width
        active: bar.inPanel && bar.panelIcon !== null
        sourceComponent: bar.panelIcon
        opacity: bar.session.ready ? 0.8 : 0.45
    }
    Controls.BusyIndicator {
        id: spinner
        anchors.right: attach.visible ? attach.left : send.visible ? send.left : parent.right
        anchors.rightMargin: bar.theme.gap
        anchors.verticalCenter: parent.verticalCenter
        width: bar.theme.smallIcon
        height: width
        running: bar.session.state.searching || bar.session.opening
        visible: running
        palette.highlight: bar.theme.focusColor
    }
    UnavailableButton {
        id: attach
        buttonName: "attachFiles"
        visible: bar.home && !bar.tucked && bar.width >= 2 * send.width + 5 * bar.theme.unit
        anchors.right: send.left
        anchors.rightMargin: bar.theme.gap
        anchors.verticalCenter: parent.verticalCenter
        width: send.width
        height: send.height
        theme: bar.theme
        symbol: "mail-attachment"
        fallback: "+"
        text: qsTr("Attach files")
        reason: qsTr("Attachments are unavailable in the search preview.")
    }
    SearchButton {
        id: send
        objectName: "openSelection"
        theme: bar.theme
        visible: !bar.inPanel
        anchors.right: parent.right
        anchors.rightMargin: bar.buttonInset
        anchors.verticalCenter: parent.verticalCenter
        width: height
        height: parent.height - 2 * bar.buttonInset
        enabled: bar.session.ready && !bar.session.opening &&
            (bar.session.state.selected !== null || (bar.session.state.searching && !!field.text.trim()))
        symbol: bar.session.state.selected ? "go-next" : "document-send-symbolic"
        fallback: "›"
        text: bar.session.state.selected?.kind === "ask" ? qsTr("Ask Happy Bot") : qsTr("Open selected result")
        onClicked: {
            field.forceActiveFocus()
            bar.session.accept(field.text)
        }
    }
    MouseArea {
        anchors.fill: parent
        enabled: bar.inPanel && !field.activeFocus
        cursorShape: Qt.IBeamCursor
        onPressed: bar.focusRequested()
    }
    MouseArea {
        id: logo
        objectName: "panelLogo"
        visible: bar.inPanel
        width: bar.theme.touch
        height: parent.height
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        Accessible.role: Accessible.Button
        Accessible.name: qsTr("Open Happy Bot")
        Accessible.onPressAction: bar.logoClicked()
        onClicked: bar.logoClicked()
        Controls.ToolTip.text: qsTr("Open Happy Bot")
        Controls.ToolTip.visible: containsMouse && !bar.logoOpen
        Controls.ToolTip.delay: 600
    }
    Connections {
        target: bar.session
        function onOpened() { field.clear() }
    }
}
