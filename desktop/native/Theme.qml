// Kirigami's theme colors and fonts for Qt controls. They follow the desktop's
// palette, also when it changes between light and dark while the app runs.
pragma Singleton
import QtQuick

QtObject {
    readonly property SystemPalette colors: SystemPalette { colorGroup: SystemPalette.Active }
    readonly property SystemPalette inactive: SystemPalette { colorGroup: SystemPalette.Disabled }
    readonly property color textColor: colors.windowText
    readonly property color disabledTextColor: inactive.windowText
    readonly property color backgroundColor: colors.window
    readonly property color highlightColor: colors.highlight
    readonly property color highlightedTextColor: colors.highlightedText
    readonly property color linkColor: dark ? "#8bc5ff" : "#165fa5"
    readonly property bool dark: backgroundColor.hslLightness < 0.5
    readonly property color negativeTextColor: dark ? "#ff9696" : "#a8202c"
    readonly property color positiveTextColor: dark ? "#72d6a0" : "#18613d"
    readonly property color neutralTextColor: dark ? "#ffca72" : "#865100"
    readonly property font defaultFont: Qt.application.font
    readonly property font smallFont: Qt.font({pointSize: Math.max(8, defaultFont.pointSize - 1)})
    readonly property font fixedWidthFont: Qt.font({family: Qt.platform.os === "windows" ? "Consolas" : "monospace", pointSize: defaultFont.pointSize})
    function alpha(ink: color, opacity: real): color {
        return Qt.rgba(ink.r, ink.g, ink.b, opacity)
    }
}
