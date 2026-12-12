/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Shapes

import org.kde.kirigami as Kirigami

/**
 * The Skynet mode emblem: an original robot eye, a glowing red pupil in a dark
 * ring with a visor line across it, drawn here so it scales to any size.
 * Shown beside the setting (SkynetSection.qml) and in the chat window's
 * warning (SkynetBanner.qml) while every action runs without asking.
 *
 * Its red is the theme's warning colour (`Kirigami.Theme.negativeTextColor`),
 * so it follows the colour scheme like the rest of Happy Bot; `warning`
 * overrides it. Decorative: the text beside it says what it means, so it is
 * hidden from screen readers.
 */
Item {
    id: emblem

    property color warning: Kirigami.Theme.negativeTextColor
    readonly property real unit: Math.min(width, height) / 100

    implicitWidth: Kirigami.Units.iconSizes.medium
    implicitHeight: implicitWidth
    Accessible.ignored: true

    // The dark ring, rimmed in the warning colour.
    Rectangle {
        anchors.centerIn: parent
        width: emblem.unit * 96
        height: width
        radius: width / 2
        color: Qt.rgba(0.07, 0.07, 0.08, 1)
        border.color: emblem.warning
        border.width: Math.max(1, emblem.unit * 5)
    }

    // The glow around the pupil.
    Rectangle {
        anchors.centerIn: parent
        width: emblem.unit * 56
        height: width
        radius: width / 2
        color: Qt.alpha(emblem.warning, 0.3)
    }

    // The pupil, with a pale catchlight.
    Rectangle {
        anchors.centerIn: parent
        width: emblem.unit * 34
        height: width
        radius: width / 2
        color: emblem.warning
        Rectangle {
            x: parent.width * 0.2
            y: parent.height * 0.18
            width: parent.width * 0.28
            height: width
            radius: width / 2
            color: Qt.alpha("white", 0.75)
        }
    }

    // The visor: a thin line across the eye, ending in two notches.
    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeColor: Qt.alpha(emblem.warning, 0.9)
            strokeWidth: Math.max(1, emblem.unit * 4)
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            startX: emblem.width / 2 - emblem.unit * 40; startY: emblem.height / 2
            PathLine { x: emblem.width / 2 - emblem.unit * 30; y: emblem.height / 2 }
            PathMove { x: emblem.width / 2 + emblem.unit * 30; y: emblem.height / 2 }
            PathLine { x: emblem.width / 2 + emblem.unit * 40; y: emblem.height / 2 }
        }
    }
}
