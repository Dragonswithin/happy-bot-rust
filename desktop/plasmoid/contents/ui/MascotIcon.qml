// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import org.kde.kirigami as Kirigami

// All drawings share the original mascot's 48-unit canvas. The tray installer
// composes these same layers at their resting positions into named theme icons.
Item {
    id: face

    required property IconActivity activity
    property bool mascot: true
    property string robotStyle: "pip"
    property bool animate: true
    readonly property bool moving: animate && visible && Window.window && Window.window.visible
                                   && Window.visibility !== Window.Minimized && Kirigami.Units.longDuration > 1
    readonly property string expression: mascot ? activity.expression : ""
    readonly property bool hot: expression === "hot"
    // The nudge's note uses the same corner as the network arrows.
    readonly property string transfer: mascot && !activity.recording && expression !== "nudge" ? activity.transfer : ""
    readonly property real unit: Math.min(width, height) / 48

    // Keep the artwork in proportion, including when the shortcut reappears
    // while the CPU is busy or memory is tight.
    transform: Translate {
        id: motion
        SequentialAnimation on y {
            running: face.moving && face.expression === "busy"
            NumberAnimation { from: 0; to: 2 * face.unit; duration: Kirigami.Units.shortDuration }
            NumberAnimation { to: 0; duration: Kirigami.Units.longDuration; easing.type: Easing.OutCubic }
            onStopped: motion.y = 0
        }
        SequentialAnimation on x {
            running: face.moving && face.expression === "memory"
            NumberAnimation { from: 0; to: -2 * face.unit; duration: Kirigami.Units.shortDuration }
            NumberAnimation { to: 0; duration: Kirigami.Units.longDuration; easing.type: Easing.OutCubic }
            onStopped: motion.x = 0
        }
    }

    function artwork(name: string): string {
        return name ? Qt.resolvedUrl("../images/reactions/" + name + ".svg").toString() : "";
    }

    // Heat and recording have a dedicated visor and antenna to keep their
    // indicators readable. Other expressions appear on the character's visor.
    RobotCharacter {
        anchors.fill: parent
        visible: face.mascot && !face.hot && !face.activity.recording
        robotStyle: face.robotStyle
        animate: face.animate
        expressionSource: visible ? face.artwork(face.expression) : ""
    }

    Image {
        anchors.fill: parent
        fillMode: Image.PreserveAspectFit
        sourceSize.width: Math.ceil(face.unit * 48)
        source: face.mascot && (face.hot || face.activity.recording) ? Look.robotImage(face.robotStyle)
              : face.activity.recording ? Look.activeMicrophoneIcon : ""
    }
    Kirigami.Icon {
        anchors.fill: parent
        visible: !face.mascot && !face.activity.recording
        source: Look.assistantIcon(false, face.robotStyle)
    }

    Image {
        anchors.fill: parent
        fillMode: Image.PreserveAspectFit
        sourceSize.width: Math.ceil(face.unit * 48)
        source: face.hot ? face.artwork("hot-face") : face.mascot && face.activity.recording ? face.artwork("recording") : ""
    }
    Image {
        id: drop
        width: parent.width
        height: parent.height
        fillMode: Image.PreserveAspectFit
        sourceSize.width: Math.ceil(face.unit * 48)
        source: face.artwork(face.hot ? "sweat" : "")
        NumberAnimation on y {
            running: face.hot && face.moving
            from: -4 * face.unit
            to: 0
            duration: 2 * Kirigami.Units.longDuration
            easing.type: Easing.OutBounce
            onStopped: drop.y = 0
        }
    }

    Image {
        id: packet
        width: parent.width
        height: parent.height
        fillMode: Image.PreserveAspectFit
        sourceSize.width: Math.ceil(face.unit * 48)
        property bool outgoing: false
        readonly property string direction: face.transfer === "transfer" && face.moving
            ? (outgoing ? "upload" : "download") : face.transfer
        source: face.artwork(direction)
        SequentialAnimation {
            id: sendPacket
            running: face.transfer.length > 0 && face.moving
            loops: Animation.Infinite
            NumberAnimation {
                target: packet; property: "y"
                from: packet.direction === "upload" ? 5 * face.unit : 0
                to: packet.direction === "upload" ? 0 : 5 * face.unit
                duration: 2 * Kirigami.Units.longDuration
                easing.type: Easing.InOutSine
            }
            PauseAnimation { duration: 3 * Kirigami.Units.longDuration }
            ScriptAction { script: packet.outgoing = !packet.outgoing }
            onStopped: { packet.y = 0; packet.outgoing = false; }
        }
    }

    // The microphone and red tally stay solid throughout capture. Only the
    // surrounding ring breathes, independently of what the microphone hears.
    Rectangle {
        id: tallyRing
        visible: face.mascot && face.activity.recording && face.moving
        width: 11 * face.unit
        height: width
        x: (face.width - 48 * face.unit) / 2 + 32 * face.unit - width / 2
        y: (face.height - 48 * face.unit) / 2 + 6 * face.unit - height / 2
        radius: width / 2
        border.width: 1.5 * face.unit
        border.color: "#ff777c"
        color: "transparent"
        SequentialAnimation on scale {
            running: tallyRing.visible
            loops: Animation.Infinite
            NumberAnimation { from: 0.88; to: 1.35; duration: 2 * Kirigami.Units.longDuration }
            NumberAnimation { from: 1.35; to: 0.88; duration: 2 * Kirigami.Units.longDuration }
        }
    }
}
