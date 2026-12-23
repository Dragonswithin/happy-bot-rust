/* SPDX-License-Identifier: MIT */
import QtQuick
import org.kde.kirigami as Kirigami

/**
 * A picture code that a phone scans, drawn from the daemon's `qr` rows ("1" is dark).
 *
 * Used to pair a phone (PhoneSetup.qml) and to continue a chat on one
 * (ConversationDrawer.qml). It is dark on white whatever the theme is, because cameras need
 * the contrast, with the quiet border of four cells that readers expect. `side` is the
 * width to aim for. Cells keep a whole number of pixels, so the picture may be smaller.
 * The user sets `Accessible.name`.
 */
Rectangle {
    id: code
    property var rows: []
    property real side: Kirigami.Units.gridUnit * 14
    readonly property int cell: Math.max(3, Math.floor(side / (rows.length + 8)))
    color: "white"
    implicitWidth: cell * (rows.length + 8)
    implicitHeight: implicitWidth
    Accessible.role: Accessible.Graphic
    onRowsChanged: canvas.requestPaint()
    onCellChanged: canvas.requestPaint()
    Canvas {
        id: canvas
        anchors.fill: parent
        onPaint: {
            const draw = getContext("2d");
            draw.reset();
            draw.fillStyle = "black";
            code.rows.forEach((row, y) => {
                for (let x = 0; x < row.length; x++)
                    if (row[x] === "1") draw.fillRect((x + 4) * code.cell, (y + 4) * code.cell, code.cell, code.cell);
            });
        }
    }
}
