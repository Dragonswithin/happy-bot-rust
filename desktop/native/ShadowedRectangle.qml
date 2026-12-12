import QtQuick

Rectangle {
    id: surface
    readonly property Shadow shadow: Shadow {}
    component Shadow: QtObject {
        property real size: 0
        property real yOffset: 0
        property color color: "transparent"
    }
    // A software-rendered shadow also works on a compositor without a GPU.
    Rectangle {
        z: -1
        visible: surface.shadow.size > 0
        y: surface.shadow.yOffset
        width: surface.width
        height: surface.height
        radius: surface.radius
        color: surface.shadow.color
    }
}
