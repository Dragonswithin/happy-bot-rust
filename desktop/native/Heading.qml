import QtQuick
import QtQuick.Controls as Controls

Controls.Label {
    property int level: 1
    font.pointSize: Theme.defaultFont.pointSize * (level === 1 ? 1.42 : level === 2 ? 1.22 : 1.06)
    font.weight: Font.DemiBold
    Accessible.role: Accessible.Heading
}
