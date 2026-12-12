// SPDX-License-Identifier: MIT
// Apply the mascot surface to a Plasma text or password field while retaining its native editing and layout.
pragma ComponentBehavior: Bound
import QtQuick

PopupControlBackground {
    id: surface
    required property Item field
    anchors.fill: parent
    z: -1
    visible: !nativeLook
    highlighted: field.hovered
    emphasized: field.activeFocus
    border.width: field.activeFocus ? 2 : 1

    Binding { target: surface.field.background; property: "opacity"; value: 0; when: !surface.nativeLook }
    Binding { target: surface.field; property: "selectionColor"; value: surface.accent; when: !surface.nativeLook }
    Binding { target: surface.field; property: "selectedTextColor"; value: Look.onMascotAccent; when: !surface.nativeLook }
}
