// A single live theme for the host, popup and nested appearance controls.
import QtQuick

QtObject {
    id: theme
    required property var ui
    property string preview: ""
    readonly property var palette: SystemPalette { colorGroup: SystemPalette.Active }
    readonly property var accents: ({
        pip: "#72c8bf", rivet: "#df926e", orbit: "#829de7", watt: "#efbc51",
        pixel: "#b19ae8", sprig: "#86bf77", nixie: "#ec8b9a", sprocket: "#9aafc4",
        sonar: "#64bacc", dotty: "#ca8cc0"
    })
    readonly property string style: preview || (ui.robot_mascot === false ? "native" : ui.robot_style || "pip")
    readonly property bool nativeLook: style === "native"
    readonly property color accent: nativeLook ? palette.highlight : accents[style] ?? accents.pip
    readonly property FontMetrics metrics: FontMetrics { font: Qt.application.font }
    // The applet supplies Kirigami's units and palette. The standalone window
    // tracks the desktop font without loading Plasma or Kirigami.
    property int unit: Math.max(16, 2 * Math.ceil(metrics.height / 2))
    property int gap: Math.max(3, Math.round(unit / 5))
    property int corner: Math.round(unit * 0.28)
    property int smallIcon: 16
    property int mediumIcon: 32
    property font smallFont: Qt.font({pointSize: Math.max(8, Qt.application.font.pointSize - 1)})
    readonly property int touch: 2 * unit
    readonly property int inset: 3 * gap
    property color surface: palette.window
    readonly property color base: palette.base
    property color text: palette.windowText
    readonly property color ink: palette.text
    readonly property color quiet: mix(text, surface, 0.74)
    readonly property color rule: mix(text, surface, 0.19)
    readonly property color focusColor: readable(accent, base, 3)
    readonly property color selected: nativeLook ? accent : mix(accent, base, 0.26)
    readonly property color selectedText: readable(nativeLook ? palette.highlightedText : ink, selected, 4.5)
    readonly property color badge: nativeLook ? palette.button : mix(accent, base, 0.23)
    readonly property color badgeText: readable(ink, badge, 4.5)
    readonly property color leftEdge: nativeLook ? surface : mix(accent, surface, 0.06)
    readonly property color rightEdge: nativeLook ? surface : mix(accent, surface, 0.18)
    readonly property color iconInk: nativeLook ? text : mix(accent, text, 0.4)
    readonly property string mascot: Object.keys(accents).includes(style) ? style : "pip"
    readonly property url artwork: Qt.resolvedUrl("../images/" + (mascot === "pip"
        ? "happy-bot" : "robots/" + mascot) + ".svg")

    function transparent(color, amount) {
        return Qt.rgba(color.r, color.g, color.b, amount)
    }

    function mix(top, bottom, amount) {
        return Qt.tint(bottom, Qt.rgba(top.r, top.g, top.b, amount))
    }
    function channel(value) {
        return value <= 0.04045 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4)
    }
    function light(color) {
        return 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }
    function contrast(a, b) {
        const x = light(a), y = light(b)
        return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
    }
    function readable(preferred, background, ratio) {
        if (contrast(preferred, background) >= ratio)
            return preferred
        const fallback = light(background) > 0.179 ? Qt.rgba(0, 0, 0, 1) : Qt.rgba(1, 1, 1, 1)
        for (let step = 1; step <= 10; ++step) {
            const next = mix(fallback, preferred, step / 10)
            if (contrast(next, background) >= ratio)
                return next
        }
        return fallback
    }
}
