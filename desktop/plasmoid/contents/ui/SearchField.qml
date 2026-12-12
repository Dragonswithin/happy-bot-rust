import QtQuick
import QtQuick.Controls as Controls

FocusScope {
    id: bar
    required property var session
    property bool inPanel: false
    readonly property var theme: session.theme
    readonly property alias text: field.text
    readonly property alias input: field
    signal focusRequested()
    signal escaped()

    implicitWidth: 300
    implicitHeight: inPanel ? 36 : 46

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
        if (!session.state.active)
            session.edit(field.text)
        session.state.move(step)
    }

    Controls.TextField {
        id: field
        objectName: "searchField"
        anchors.fill: parent
        focus: !bar.inPanel
        readOnly: bar.session.opening || bar.session.recovery
        maximumLength: 500
        selectByMouse: true
        font.pointSize: Qt.application.font.pointSize + (bar.inPanel ? 0 : 2)
        leftPadding: bar.inPanel ? 34 : 42
        rightPadding: 36
        placeholderText: bar.session.recovery ? qsTr("Settings need attention")
                                             : (bar.inPanel ? qsTr("Search files…") : qsTr("Search files and applications"))
        color: bar.theme.ink
        selectionColor: bar.theme.selected
        selectedTextColor: bar.theme.selectedText
        Accessible.name: qsTr("Search files and applications")
        Accessible.description: bar.session.state.selected?.title ?? bar.session.problem
        onTextEdited: bar.session.edit(text)
        onPressed: {
            if (!bar.session.state.active)
                bar.session.edit(text)
        }
        Keys.onDownPressed: bar.move(1)
        Keys.onUpPressed: bar.move(-1)
        Keys.onReturnPressed: bar.session.accept(text)
        Keys.onEnterPressed: bar.session.accept(text)
        Keys.onEscapePressed: {
            bar.clear()
            bar.escaped()
        }

        Binding {
            target: field.background
            property: "visible"
            value: false
            when: field.background !== null && !bar.theme.nativeLook
        }
        Rectangle {
            anchors.fill: parent
            z: -1
            visible: !bar.theme.nativeLook
            radius: Math.min(10, height / 3)
            color: bar.theme.base
            border.width: field.activeFocus ? 2 : 1
            border.color: field.activeFocus ? bar.theme.focusColor : bar.theme.rule
        }
    }

    // A small vector magnifier doesn't require an installed desktop icon theme.
    Item {
        width: bar.inPanel ? 15 : 18
        height: width
        anchors.left: parent.left
        anchors.leftMargin: bar.inPanel ? 10 : 14
        anchors.verticalCenter: parent.verticalCenter
        Rectangle {
            width: parent.width * 0.75
            height: width
            radius: width / 2
            color: "transparent"
            border.width: 2
            border.color: bar.theme.focusColor
        }
        Rectangle {
            width: parent.width * 0.47
            height: 2
            x: parent.width * 0.61
            y: parent.height * 0.59
            rotation: 45
            transformOrigin: Item.Left
            radius: 1
            color: bar.theme.focusColor
        }
    }
    Controls.BusyIndicator {
        anchors.right: parent.right
        anchors.rightMargin: 9
        anchors.verticalCenter: parent.verticalCenter
        width: 20
        height: width
        running: bar.session.state.searching || bar.session.opening
        visible: running
        palette.highlight: bar.theme.focusColor
    }
    Controls.ToolButton {
        anchors.right: parent.right
        anchors.rightMargin: 3
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(36, bar.height)
        height: width
        visible: field.text.length > 0 && !bar.session.state.searching && !bar.session.opening
        focusPolicy: Qt.NoFocus
        text: "×"
        font.pointSize: Qt.application.font.pointSize + 3
        Accessible.name: qsTr("Clear search")
        palette.highlight: bar.theme.focusColor
        AccentBackground { theme: bar.theme; flat: true }
        onClicked: {
            bar.clear()
            bar.takeFocus()
        }
    }
    MouseArea {
        anchors.fill: parent
        enabled: bar.inPanel && !field.activeFocus
        onClicked: bar.focusRequested()
    }
    Connections {
        target: bar.session
        function onOpened() { field.clear() }
    }
}
