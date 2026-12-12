import QtQuick
import QtQuick.Controls as Controls

Controls.TextField {
    id: field
    property var rightActions: ["clear"]
    property bool showClearButton: rightActions.length > 0
    selectByMouse: true
    implicitHeight: Math.max(Units.gridUnit * 2, contentHeight + topPadding + bottomPadding)
    readonly property bool searchOnRight: effectiveHorizontalAlignment === TextInput.AlignRight
    readonly property int searchSpace: magnifier.width + Units.smallSpacing
    leftPadding: (background?.margins?.left ?? Units.largeSpacing)
        + (searchOnRight ? (clear.visible ? clear.width : 0) : searchSpace)
    rightPadding: (background?.margins?.right ?? Units.largeSpacing)
        + (searchOnRight ? searchSpace : (clear.visible ? clear.width : 0))
    Icon {
        id: magnifier
        objectName: "portableSearchIcon"
        anchors.verticalCenter: parent.verticalCenter
        x: field.searchOnRight ? parent.width - width - Units.smallSpacing : Units.smallSpacing
        width: Units.iconSizes.small
        height: width
        source: "edit-find-symbolic"
        fallback: "edit-find"
        isMask: true
        color: field.color
        opacity: field.enabled ? 0.9 : 0.5
    }
    Controls.ToolButton {
        id: clear
        width: height
        height: parent.height
        x: field.searchOnRight ? 0 : parent.width - width
        display: Controls.AbstractButton.IconOnly
        visible: field.showClearButton && !!field.text
        text: qsTr("Clear")
        icon.name: "edit-clear"
        onClicked: { field.clear(); field.forceActiveFocus() }
    }
}
