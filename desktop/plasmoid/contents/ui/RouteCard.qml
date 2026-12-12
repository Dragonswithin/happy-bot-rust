/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * A route at a glance, under the directions step in TranscriptEntry.qml: from and to, the travel time
 * large, the distance in the user's units (miles where the locale measures in them), and "Open route",
 * which opens it on openstreetmap.org in the user's browser.
 *
 * `route` is the card the daemon sends with the directions tool's result (`route_card` in
 * src/happy_bot/tools/maps.py): `{mode: drive|walk|cycle, start, end, km, miles, duration, url}`. Only
 * an openstreetmap.org address is ever opened. `nativeLook` and `accent` are the transcript's look, for
 * the button. The card keeps no state.
 */
ColumnLayout {
    id: card
    required property var route
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    readonly property bool usesMiles: Qt.locale().measurementSystem !== Locale.MetricSystem
    readonly property bool openable: String(route.url || "").startsWith("https://www.openstreetmap.org/")
    spacing: Kirigami.Units.smallSpacing

    PlasmaComponents3.Label {
        Layout.fillWidth: true
        text: Messages.i18n("%1 → %2", card.route.start, card.route.end)
        elide: Text.ElideRight
        font: Kirigami.Theme.smallFont
        opacity: 0.7
    }
    RowLayout {
        spacing: Kirigami.Units.largeSpacing
        Kirigami.Icon {
            implicitWidth: Kirigami.Units.iconSizes.medium
            implicitHeight: Kirigami.Units.iconSizes.medium
            source: card.route.mode === "walk" ? "draw-freehand" : card.route.mode === "cycle" ? "preferences-system-network-proxy" : "car"
            fallback: "map-flat"
        }
        PlasmaComponents3.Label {
            objectName: "routeDuration"
            text: card.route.duration
            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.6
        }
        PlasmaComponents3.Label {
            objectName: "routeDistance"
            text: card.usesMiles ? Messages.i18n("%1 mi", card.route.miles) : Messages.i18n("%1 km", card.route.km)
            opacity: 0.8
        }
    }
    ThemedControls.Button {
        objectName: "routeOpen"
        visible: card.openable
        text: Messages.i18n("Open route")
        icon.name: "map-flat"
        onClicked: Qt.openUrlExternally(card.route.url)
    }
}
