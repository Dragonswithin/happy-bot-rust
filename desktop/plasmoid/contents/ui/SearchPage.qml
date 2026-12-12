import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

SearchSurface {
    id: page
    required property var session
    theme: session.theme
    property bool finder: false
    property bool pinnable: false
    property bool pinned: false
    readonly property bool hasHome: !session.recovery && (home.showInput || home.keys.length > 0 || session.ui.start_greeting !== false)
    readonly property bool homeVisible: !finder && hasHome
    readonly property alias bar: bar
    readonly property alias options: options
    readonly property alias results: results
    readonly property alias homeGrid: home
    signal dismissed()
    signal closeRequested()

    readonly property int fullWidth: Math.max(24, session.ui.popup_width ?? 30) * theme.unit
    implicitWidth: homeVisible ? Math.max(16 * theme.unit, home.naturalWidth + 2 * theme.inset) : fullWidth
    implicitHeight: homeVisible ? Math.max(8 * theme.unit, title.height + theme.inset + home.naturalHeight)
                                : (session.ui.popup_height ?? 26) * theme.unit

    function takeFocus() {
        if (homeVisible)
            home.showField()
        bar.takeFocus()
    }
    function findFiles() {
        finder = true
        bar.takeFocus()
    }
    function back() {
        bar.clear()
        finder = false
        bar.input.forceActiveFocus()
    }
    onHomeVisibleChanged: Qt.callLater(function() {
        if (page.visible && !options.visible)
            bar.input.forceActiveFocus()
    })

    RowLayout {
        id: title
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: page.theme.inset
        spacing: page.theme.gap
        UnavailableButton {
            buttonName: "drawerHandle"
            theme: page.theme
            visible: page.homeVisible
            action: "conversations-show"
            fallback: "☷"
            text: qsTr("Show conversations")
            reason: qsTr("Conversation history is unavailable in the search preview.")
        }
        SearchIcon {
            objectName: "viewHeadingIcon"
            theme: page.theme
            assistant: page.homeVisible
            action: page.homeVisible ? "" : "files"
            symbolic: true
            fallback: "▤"
        }
        Controls.Label {
            objectName: "viewHeading"
            Layout.fillWidth: true
            text: page.homeVisible ? qsTr("Home") : qsTr("Find a file")
            font.weight: Font.DemiBold
            color: page.theme.text
            elide: Text.ElideRight
            Accessible.role: Accessible.Heading
        }
        SearchButton {
            objectName: "appearanceButton"
            visible: !page.pinnable
            text: qsTr("Appearance…")
            symbol: "configure"
            fallback: "⚙"
            theme: page.theme
            onClicked: options.open()
        }
        SearchButton {
            objectName: "windowPin"
            visible: page.pinnable
            text: page.pinned ? qsTr("Unpin window") : qsTr("Pin window")
            symbol: "pin"
            fallback: "⌖"
            theme: page.theme
            checkable: true
            checked: page.pinned
            onClicked: page.pinned = checked
        }
        SearchButton {
            objectName: "assistantClose"
            theme: page.theme
            text: qsTr("Close")
            symbol: "window-close"
            fallback: "×"
            onClicked: page.closeRequested()
        }
    }

    HomeGrid {
        id: home
        visible: page.homeVisible
        anchors.top: title.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: page.theme.inset
        anchors.rightMargin: page.theme.inset
        anchors.bottom: parent.bottom
        session: page.session
        fieldHeight: bar.implicitHeight
        fullWidth: page.fullWidth - 2 * page.theme.inset
        onFindFiles: page.findFiles()
        onAppearance: options.open()
    }
    SearchResults {
        id: results
        anchors.top: title.bottom
        anchors.bottom: bottom.top
        anchors.bottomMargin: page.theme.inset
        anchors.left: parent.left
        anchors.right: parent.right
        visible: !page.homeVisible
        session: page.session
        // Qt 6.4 can leave focus in the popup's parent after Escape.
        onMenuClosed: Qt.callLater(function() {
            if (page.visible && !options.visible)
                bar.input.forceActiveFocus(Qt.PopupFocusReason)
        })
    }
    Item {
        id: bottom
        visible: !page.homeVisible
        anchors.bottom: parent.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: page.theme.inset
        height: bar.implicitHeight
        SearchButton {
            id: back
            objectName: "assistantBack"
            anchors.verticalCenter: parent.verticalCenter
            visible: page.hasHome
            theme: page.theme
            text: qsTr("Back")
            symbol: "go-previous"
            fallback: "‹"
            showLabel: true
            onClicked: page.back()
        }
    }
    SearchField {
        id: bar
        parent: page.homeVisible ? page.homeGrid.fieldSlot : bottom
        session: page.session
        home: page.homeVisible
        tucked: bar.home && !page.homeGrid.places.field
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: page.homeVisible ? page.theme.gap : back.visible ? back.width + page.theme.gap * 2 : 0
        // The KDE composer leaves a gap and a collapsed model column.
        anchors.rightMargin: (page.homeVisible ? page.theme.gap : 0) + 2 * page.theme.gap + 1
        height: implicitHeight
        onTextChanged: if (text.length) page.finder = true
        onNavigationRequested: page.findFiles()
        onMenuRequested: results.selectedMenu()
        onEscaped: {
            if (page.finder)
                page.back()
            else
                page.dismissed()
        }
    }
    AppearanceDialog {
        id: options
        theme: page.theme
        onClosed: bar.takeFocus()
    }
    Shortcut {
        sequence: "Ctrl+L"
        enabled: !options.visible
        onActivated: {
            if (bar.tucked)
                page.findFiles()
            else
                page.takeFocus()
            bar.input.selectAll()
        }
    }
    Shortcut {
        sequence: "Ctrl+,"
        onActivated: options.open()
    }
}
