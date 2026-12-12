pragma Singleton
import QtQuick

QtObject {
    readonly property FontMetrics metrics: FontMetrics { font: Qt.application.font }
    readonly property int gridUnit: Math.max(16, Math.round(metrics.height / 2) * 2 + 4)
    readonly property int smallSpacing: Math.max(3, Math.round(gridUnit / 5))
    readonly property int largeSpacing: smallSpacing * 2
    readonly property int cornerRadius: smallSpacing
    readonly property int shortDuration: 120
    readonly property int longDuration: 240
    readonly property int toolTipDelay: 700
    readonly property var iconSizes: ({ small: 16, smallMedium: 22, medium: 32, large: 48, huge: 64 })
}
