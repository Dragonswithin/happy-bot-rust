// SPDX-License-Identifier: MIT
// The static icon and animated parts come from the same 48-unit drawing.
pragma ComponentBehavior: Bound
import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.ksvg as KSvg

Item {
    id: robot
    property bool animate: true
    required property var theme
    readonly property string robotStyle: theme.mascot
    readonly property var designs: [
        { id: "pip", pivot: Qt.point(25, 15), turn: 16, ms: 450 },
        { id: "rivet", pivot: Qt.point(36, 13), turn: 48, ms: 570 },
        { id: "orbit", pivot: Qt.point(24, 10), turn: 24, rise: 1.3, ms: 670 },
        { id: "watt", pivot: Qt.point(24, 9), zoom: 0.20, rise: -1.2, ms: 320 },
        { id: "pixel", pivot: Qt.point(24, 8), rise: 1.5, slide: 2, ms: 360 },
        { id: "sprig", pivot: Qt.point(24, 15), turn: 16, ms: 640 },
        { id: "nixie", pivot: Qt.point(24, 8), dim: 0.72, ms: 330 },
        { id: "sprocket", pivot: Qt.point(37, 12), turn: 90, ms: 720 },
        { id: "sonar", pivot: Qt.point(24, 12), turn: -84, ms: 740 },
        { id: "dotty", pivot: Qt.point(24, 9), turn: 110, ms: 580 }
    ]
    readonly property var design: designs.find(d => d.id === robotStyle) ?? designs[0]
    readonly property url artwork: theme.artwork
    readonly property bool canMove: animate && visible && width > 0 && height > 0
        && Window.window !== null && Window.window.visible && Window.window.visibility !== Window.Minimized
        && Kirigami.Units.longDuration > 1
    readonly property real unit: Math.min(width, height) / 48
    Accessible.ignored: true

    function duration(ms: real): int {
        // Give the eyes time to move even when Plasma's UI transitions are fast.
        return Math.round(ms * Math.max(1, Kirigami.Units.longDuration / 200));
    }

    QtObject {
        id: pose
        objectName: "characterPose"
        property real eyelid: 1
        property real gaze: 0
        property real gesture: 0
    }

    component Beat: NumberAnimation {
        target: pose
        required property int ms
        duration: robot.duration(ms)
        easing.type: Easing.InOutSine
    }

    SequentialAnimation {
        id: idle
        running: robot.canMove
        loops: Animation.Infinite
        PauseAnimation { duration: 950 }
        Beat { property: "gesture"; to: 1; ms: robot.design.ms }
        Beat { property: "gesture"; to: 0; ms: robot.design.ms }
        PauseAnimation { duration: 650 }
        Beat { property: "eyelid"; to: 0.12; ms: 90 }
        Beat { property: "eyelid"; to: 1; ms: 145 }
        PauseAnimation { duration: 1300 }
        Beat { property: "gaze"; to: 2.6; ms: 420 }
        PauseAnimation { duration: robot.duration(880) }
        Beat { property: "gaze"; to: -2.4; ms: 760 }
        PauseAnimation { duration: robot.duration(800) }
        Beat { property: "eyelid"; to: 0.12; ms: 100 }
        Beat { property: "eyelid"; to: 1; ms: 145 }
        Beat { property: "gaze"; to: 0; ms: 440 }
        onStopped: { pose.eyelid = 1; pose.gaze = 0; pose.gesture = 0; }
    }

    // Preview the newly chosen robot from its resting pose.
    onRobotStyleChanged: if (idle.running) idle.restart()

    Image {
        anchors.fill: parent
        fillMode: Image.PreserveAspectFit
        visible: !robot.canMove
        source: robot.artwork
        sourceSize.width: Math.ceil(robot.unit * 48)
    }

    Item {
        anchors.centerIn: parent
        width: 48 * robot.unit
        height: width
        visible: robot.canMove

        KSvg.Svg {
            id: artworkLayers
            multipleImages: true
            imagePath: decodeURIComponent(robot.artwork.toString().replace(/^file:\/\//, ""))
        }
        KSvg.SvgItem {
            anchors.fill: parent
            svg: artworkLayers
            elementId: "shell"
        }
        KSvg.SvgItem {
            anchors.fill: parent
            svg: artworkLayers
            elementId: "beacon"
            // Pip's antenna joins the back of the housing.
            z: robot.design.id === "pip" ? -1 : 1
            opacity: 1 - (robot.design.dim || 0) * pose.gesture
            transform: [
                Scale {
                    origin.x: robot.design.pivot.x * robot.unit
                    origin.y: robot.design.pivot.y * robot.unit
                    xScale: 1 + (robot.design.zoom || 0) * pose.gesture
                    yScale: xScale
                },
                Rotation {
                    origin.x: robot.design.pivot.x * robot.unit
                    origin.y: robot.design.pivot.y * robot.unit
                    angle: (robot.design.turn || 0) * pose.gesture
                },
                Translate {
                    x: (robot.design.slide || 0) * robot.unit * pose.gesture
                    y: -(robot.design.rise || 0) * robot.unit * pose.gesture
                }
            ]
        }
    }

    Item {
        anchors.centerIn: parent
        width: 48
        height: 48
        scale: robot.unit
        visible: robot.canMove

        component Eye: Rectangle {
            width: 4
            height: 6
            y: 22
            radius: 2
            color: "#adfff1"
            transform: Scale { origin.y: 3; yScale: pose.eyelid }
        }
        Eye { x: 15 + pose.gaze }
        Eye { x: 29 + pose.gaze }
    }
}
