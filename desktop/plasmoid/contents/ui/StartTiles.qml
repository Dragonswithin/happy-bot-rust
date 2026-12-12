/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * Home's buttons (AssistantWelcome.qml) on a grid of equal cells, and Home's edit mode (the maintainer,
 * 2026-11-30), which replaced the Appearance page's list.
 *
 * The grid is `gridColumns` × `gridRows` cells, chosen at the top of edit mode (`gridSize`, `ui.start_grid`,
 * 1-`largestGrid` (4) each way, 4 × 4 by default). Cards are one size whatever the grid's size (the
 * maintainer, 2026-11-30): a smaller grid makes Home narrower or shorter. Every cell is square and the same
 * size whatever its label (the maintainer, 2026-12-01), each button's icon large and centred over its
 * centred label, and at least wide enough for edit mode's fingertip-sized × beside the icon (`smallestCell`);
 * the × and the see-through resize grip may overlap the label. Each shown
 * button (`order`, `ui.start_screen`) has its own place on it (`cells`, `ui.start_screen_places`: id to
 * [column, row, columns, rows]), kept where the user put it, gaps included; a button covers up to the
 * whole grid. A smaller grid is refused while the buttons would not all fit on it (`setGridSize`,
 * `gridProblem`). A shown button without a place, or whose place is taken or does not fit, goes to the first
 * free spot, in order (`places`); one with no room left is not shown. In a single column (a narrow
 * window) the buttons stack in order, one cell each, icon beside label.
 *
 * The cells are sized for the full grid (`fullWidth`, the width the window has for four columns), not
 * for the grid's own width: outside edit mode the grid is only as wide as the columns its buttons use
 * (`usedWidth`), which ResultsView.qml makes the window's width on Home, as it fits the height (the
 * maintainer, 2026-11-30).
 *
 * Holding a button down starts edit mode (`editing`): clicks no longer open anything; every cell of the grid
 * shows as an outline; dragging a button (with a mouse past the drag distance, with a finger after holding it,
 * so a swipe still scrolls Home) drops it on the cells under it (`moveTile`, previewed while dragging), dragging its corner grip resizes it by whole cells (`resizeTile`), and a button in the
 * way moves to the first free spot (`settle`), unless that would leave one with no room, when the
 * change is refused; × hides it; the hidden ones are listed under the grid to add back while a cell is
 * free (`hasRoom`); "Reset to default" (asked once,
 * `confirmingReset`) puts back `defaultOrder`, placed in order, and the greeting; "Done" (or
 * `stopEditing`, which ResultsView.qml calls on Escape) ends it. Each finished change is reported once
 * with `edited(layout)` for the caller to save (`POST /ui`), the order sorted by place
 * (reading and Tab order); while editing the grid works on its own copy (`order`, `cells`,
 * `greeting`), and outside edit mode it follows `savedOrder`, `savedCells` and `savedGreeting`. The
 * greeting above the grid (AssistantWelcome.qml, `ui.start_greeting`) is hidden with its own × and
 * added back from the same list.
 *
 * Home's input box is a card too (the maintainer, 2026-11-30): the button "field", first in `order`
 * while shown (`savedField`, `ui.start_field`), one row tall and the grid's width until moved or resized.
 * It does not count against the grid's size: while it shows the grid has one row more (`layoutRows`),
 * which cards share when the box is narrower than the grid; a row holding only the box is as short as
 * the box.
 * Its card is an empty frame (`fieldSlot`) that ResultsView.qml puts the real input box into; with no
 * room on the grid it stays at the window's edge, and hidden it appears there once the user types. Edit mode's "Model choice" switch
 * (`modelPicker`, `ui.start_model_picker`) shows or hides the model choice beside it on Home, and the context meter
 * with it.
 *
 * `catalog` is every button there is, in the default order: {id, label, name, icon, enabled, appIcon,
 * description, mascot} (`name` is the plain name, where `label` can be the time). A click outside edit
 * mode emits `chosen(id)`, except on the Happy Bot card (`mascot`), which shows `mascotCard` and does
 * nothing yet. One delegate per catalog entry, hidden when not shown, so a button being dragged is
 * never rebuilt.
 */
ColumnLayout {
    id: tiles

    required property var catalog
    property var savedOrder: []
    property var savedCells: ({})
    property bool savedGreeting: true
    property bool savedField: true        // Home's input box shown as a card (`ui.start_field`)
    property bool savedModelPicker: true  // the model choice beside it on Home (`ui.start_model_picker`)
    property Item fieldSlot: null         // where ResultsView.qml puts the input box while its card shows
    property real fieldHeight: 0          // the input box's own height (0: unknown, a full row)
    property Component mascotCard: null  // the Happy Bot card's picture
    property color accent: Kirigami.Theme.highlightColor
    property bool nativeLook: false
    property bool editing: false
    signal chosen(string id)
    // {order, cells, greeting, field, modelPicker, grid}: the buttons (without the input box), every place,
    // the greeting, the input box, the model choice and the grid's [columns, rows].
    signal edited(var layout)

    // The buttons a new installation shows (ui_settings.UI_DEFAULTS "start_screen").
    readonly property var defaultOrder: ["files", "web", "calculate", "help", "calendar"]
    property bool confirmingReset: false
    // The grid's size, [columns, rows] (`ui.start_grid`), chosen in edit mode (the maintainer, 2026-11-30).
    property var savedGrid: [4, 4]
    property var gridSize: [4, 4]
    Binding on gridSize { value: tiles.savedGrid; when: !tiles.editing; restoreMode: Binding.RestoreNone }
    readonly property int largestGrid: 4  // 4 × 4 at most (the maintainer, 2026-11-30)
    readonly property int gridColumns: Math.max(1, Math.min(largestGrid, gridSize[0] || 4))
    readonly property int gridRows: Math.max(1, Math.min(largestGrid, gridSize[1] || 4))
    property string gridProblem: ""  // why the last grid size was refused
    readonly property int iconSize: Kirigami.Units.iconSizes.medium
    readonly property int maxRows: gridRows  // a button can be as tall as the grid
    // The working copy: the saved layout, except while editing.
    // The input box takes part as the button "field", first in `order` while shown.
    property var order: []
    property var cells: ({})
    property bool greeting: true
    property bool modelPicker: true
    readonly property bool fieldShown: order.indexOf("field") >= 0
    readonly property bool fieldPlaced: !!places.field
    function withField(order, shown) {
        return (shown ? ["field"] : []).concat(order.filter(id => id !== "field"));
    }
    Binding on order { value: tiles.withField(tiles.savedOrder, tiles.savedField); when: !tiles.editing; restoreMode: Binding.RestoreNone }
    Binding on modelPicker { value: tiles.savedModelPicker; when: !tiles.editing; restoreMode: Binding.RestoreNone }
    Binding on cells { value: tiles.savedCells; when: !tiles.editing; restoreMode: Binding.RestoreNone }
    Binding on greeting { value: tiles.savedGreeting; when: !tiles.editing; restoreMode: Binding.RestoreNone }

    readonly property var shownTiles: order.map(id => catalog.find(tile => tile.id === id)).filter(tile => !!tile)
    // What can be added back: the greeting first, then the hidden buttons.
    readonly property var hiddenTiles: (greeting ? [] : [{ id: "greeting", name: Messages.i18n("Greeting") }])
        .concat(catalog.filter(tile => order.indexOf(tile.id) < 0))

    // Four columns, one when narrow.
    property real fullWidth: width  // the width of the full four columns
    // The chosen columns, one when the window is narrow.
    readonly property int columns: fullWidth >= Kirigami.Units.gridUnit * 25 ? gridColumns : 1
    readonly property real gap: Kirigami.Units.largeSpacing
    // Edit mode's × and resize grip are fingertip-sized buttons (Look.touchTarget) in a card's top and bottom
    // right corners, `controlMargin` in from its edges. Cards are at least wide enough for the centred icon with
    // a × beside it, and the window grows a little past its width setting when that needs it (the maintainer,
    // 2026-12-01: "we can't make the controls smaller, the window will need to be a little bigger").
    readonly property int controlMargin: Math.round(Kirigami.Units.smallSpacing / 2)
    // The centred icon with a × beside it on either side's room.
    readonly property real minimumCellWidth: iconSize + 2 * (Look.touchTarget + controlMargin + Kirigami.Units.smallSpacing)
    readonly property real padding: Kirigami.Units.largeSpacing * 1.5
    FontMetrics { id: metrics }
    // What a card's content needs top to bottom: the icon and two lines of label (the date and time takes two).
    // Edit mode's × and grip may overlap the content (the maintainer, 2026-12-01); the grip is see-through.
    readonly property real contentHeight: Math.ceil(2 * padding + iconSize + Kirigami.Units.smallSpacing
                                                    + 2 * metrics.height)
    // Cards are square (the maintainer, 2026-12-01), so the smallest is as wide as the taller of the two needs.
    readonly property real smallestCell: Math.max(minimumCellWidth, contentHeight)
    // The width four columns of the smallest cards take (ResultsView.qml never sets the window narrower).
    readonly property real minimumFullWidth: largestGrid * smallestCell + (largestGrid - 1) * gap
    // A quarter of the full width (a single column takes it all), whatever the grid's size: cards keep one size;
    // never smaller than `smallestCell`, so the grid may be wider than `fullWidth`.
    readonly property real cellWidth: columns === 1 ? Math.max(1, fullWidth)
        : Math.max(smallestCell, (fullWidth - (largestGrid - 1) * gap) / largestGrid)
    // The columns in use (all of them while editing, or in a single column) and their width.
    readonly property int usedColumns: editing || columns === 1 ? columns
        : Math.max(1, Object.values(places).reduce((most, place) => Math.max(most, place.column + place.columns), 0))
    readonly property real usedWidth: columns === 1 ? fullWidth : usedColumns * cellWidth + (usedColumns - 1) * gap
    // Square with columns; in a single column, the icon beside two lines of label.
    readonly property real cellHeight: columns === 1
        ? Math.ceil(2 * padding + Math.max(Kirigami.Units.iconSizes.smallMedium, 2 * metrics.height))
        : cellWidth

    // Where each shown button goes, {column, row, columns, rows}: its own place where that is free and fits,
    // else the first free spot, in order.
    function layOut(order, cells) {
        const result = {};
        if (tiles.columns === 1) {
            order.forEach((id, row) => result[id] = { column: 0, row, columns: 1, rows: 1 });
            return result;
        }
        const rows = tiles.rowsFor(order);
        const taken = [];
        const free = (row, column, wide, tall) => {
            for (let r = row; r < row + tall; r++)
                for (let c = column; c < column + wide; c++)
                    if (taken[r] && taken[r][c]) return false;
            return true;
        };
        const take = (id, column, row, wide, tall) => {
            for (let r = row; r < row + tall; r++) {
                taken[r] = taken[r] || [];
                for (let c = column; c < column + wide; c++) taken[r][c] = true;
            }
            result[id] = { column, row, columns: wide, rows: tall };
        };
        // The input box is one row tall, and the grid's whole width until placed.
        const sizeOf = id => {
            const cell = cells[id];
            if (id === "field") return cell ? [Math.min(cell[2], tiles.columns), 1] : [tiles.columns, 1];
            return cell ? [Math.min(cell[2], tiles.columns), Math.min(cell[3], tiles.maxRows)] : [1, 1];
        };
        const known = id => tiles.catalog.some(tile => tile.id === id);
        for (const id of order) {
            const cell = cells[id];
            if (!cell || !known(id)) continue;
            const [wide, tall] = sizeOf(id);
            const column = Math.max(0, Math.min(cell[0], tiles.columns - wide));
            if (cell[1] + tall <= rows && free(cell[1], column, wide, tall)) take(id, column, cell[1], wide, tall);
        }
        const firstFree = (id, wide, tall) => {
            for (let row = 0; row + tall <= rows && !result[id]; row++)
                for (let column = 0; column + wide <= tiles.columns && !result[id]; column++)
                    if (free(row, column, wide, tall)) take(id, column, row, wide, tall);
        };
        for (const id of order) {
            if (result[id] || !known(id)) continue;
            const [wide, tall] = sizeOf(id);
            firstFree(id, wide, tall);
            if (!result[id] && id === "field") firstFree(id, 1, 1);  // no full row free: one cell will do
        }
        return result;
    }
    // The input box does not count against the grid's size (the maintainer, 2026-11-30): while it shows, the
    // grid has a row more, which it shares with cards when it is narrower than the grid.
    function rowsFor(order) {
        return tiles.gridRows + (tiles.columns > 1 && order.indexOf("field") >= 0 ? 1 : 0);
    }
    readonly property int layoutRows: rowsFor(order)
    readonly property var places: layOut(order, cells)
    readonly property int rowCount: Object.values(places).reduce((most, place) => Math.max(most, place.row + place.rows), 0)
    // In edit mode the whole grid, to drag a button anywhere on it.
    readonly property int shownRows: editing && columns > 1 ? layoutRows : rowCount
    // Whether a one-cell button can be added (a single column has no limit).
    readonly property bool hasRoom: columns === 1
        || Object.values(places).reduce((cells, place) => cells + place.columns * place.rows, 0) < layoutRows * columns
    // Whether every shown button has a place with `cells`, in `order`.
    function allPlaced(cells, order) {
        const placed = tiles.layOut(order, cells);
        return order.every(id => !tiles.catalog.some(tile => tile.id === id) || !!placed[id]);
    }

    // Rows are a card's height, except a row holding only the input box, which is only as tall as the box
    // (with the card's frame), as it was at the window's edge (the maintainer, 2026-11-30).
    readonly property real fieldRowHeight: fieldHeight > 0 ? Math.ceil(fieldHeight + 2 * Kirigami.Units.smallSpacing) : cellHeight
    readonly property var rowHeights: {
        const heights = [];
        const field = places.field;
        for (let row = 0; row < Math.max(layoutRows, rowCount); row++) {
            const fieldOnly = columns > 1 && field && field.row === row && Object.keys(places).every(id =>
                id === "field" || places[id].row > row || places[id].row + places[id].rows <= row);
            heights.push(fieldOnly ? fieldRowHeight : cellHeight);
        }
        return heights;
    }
    function rowY(row) {
        let y = 0;
        for (let r = 0; r < row; r++) y += (tiles.rowHeights[r] ?? tiles.cellHeight) + tiles.gap;
        return y;
    }
    function rectFor(column, row, columns, rows) {
        return Qt.rect(column * (cellWidth + gap), rowY(row),
                       columns * cellWidth + (columns - 1) * gap, rowY(row + rows) - gap - rowY(row));
    }
    function rectOf(id) {
        const place = tiles.places[id];
        return place ? tiles.rectFor(place.column, place.row, place.columns, place.rows) : Qt.rect(0, 0, 0, 0);
    }
    // The cell nearest a button's top-left corner at (x, y) in the grid, kept on the grid for its size.
    function cellAt(x, y, wide, tall) {
        let row = 0;
        for (let r = 1; r < tiles.layoutRows; r++)
            if (y >= tiles.rowY(r) - (tiles.rowHeights[r - 1] ?? tiles.cellHeight) / 2) row = r;
        return { column: Math.max(0, Math.min(tiles.columns - wide, Math.round(x / (cellWidth + gap)))),
                 row: Math.max(0, Math.min(tiles.layoutRows - (tall || 1), row)) };
    }

    // Every shown button's place as it is now, made its own (empty rows stay where the user left them).
    function settle(cells, order = tiles.order) {
        const placed = tiles.layOut(order, cells);
        const next = {};
        for (const id in placed) {
            const place = placed[id];
            next[id] = [place.column, place.row, place.columns, place.rows];
        }
        return next;
    }
    // `id` at the given place; any button it now covers moves to the first free spot.
    function placeTile(id, column, row, wide, tall) {
        const next = {};
        const covers = cell => cell[0] < column + wide && column < cell[0] + cell[2] && cell[1] < row + tall && row < cell[1] + cell[3];
        for (const other in tiles.cells)
            if (other !== id && !covers(tiles.cells[other])) next[other] = tiles.cells[other];
        next[id] = [column, row, wide, tall];
        // The moved button is placed first, then the rest in order; refused when one would have no room left.
        const order = [id].concat(tiles.order.filter(item => item !== id));
        if (!tiles.allPlaced(next, order)) return false;  // (`order` includes the input box while shown)
        tiles.cells = tiles.settle(next, order);
        return true;
    }
    function moveTile(id, column, row) {
        const place = tiles.places[id];
        if (!place || (place.column === column && place.row === row)) return;
        tiles.placeTile(id, column, row, place.columns, place.rows);
    }
    function resizeTile(id, wide, tall) {
        const place = tiles.places[id];
        if (!place) return;
        wide = Math.max(1, Math.min(wide, tiles.columns - place.column));
        tall = id === "field" ? 1 : Math.max(1, Math.min(tall, tiles.maxRows, tiles.layoutRows - place.row));
        if (wide === place.columns && tall === place.rows) return;
        tiles.placeTile(id, place.column, place.row, wide, tall);
    }

    function startEditing() {
        tiles.order = tiles.withField(tiles.savedOrder, tiles.savedField);
        tiles.greeting = tiles.savedGreeting;
        tiles.modelPicker = tiles.savedModelPicker;
        tiles.gridSize = tiles.savedGrid.slice();
        tiles.gridProblem = "";
        tiles.cells = tiles.settle(tiles.savedCells);  // every button's place made its own
        tiles.editing = true;
    }
    function stopEditing() {
        tiles.confirmingReset = false;
        tiles.editing = false;
    }
    function resetToDefault() {
        tiles.confirmingReset = false;
        tiles.order = tiles.withField(tiles.defaultOrder, true);
        tiles.greeting = true;
        tiles.modelPicker = true;
        tiles.gridSize = [4, 4];
        tiles.gridProblem = "";
        tiles.cells = tiles.settle({});
        tiles.save();
    }
    function save() {
        const placed = tiles.places;
        const known = id => tiles.catalog.some(tile => tile.id === id);
        const order = tiles.order.filter(known).sort((a, b) => (placed[a]?.row ?? 0) - (placed[b]?.row ?? 0)
                                                        || (placed[a]?.column ?? 0) - (placed[b]?.column ?? 0));
        const cells = {};
        for (const id of order) if (tiles.cells[id]) cells[id] = tiles.cells[id].slice();
        tiles.edited({ order: order.filter(id => id !== "field"), cells, greeting: tiles.greeting,
                       field: tiles.fieldShown, modelPicker: tiles.modelPicker, grid: [tiles.gridColumns, tiles.gridRows] });
    }
    function hide(id) {
        tiles.order = tiles.order.filter(item => item !== id);
        const next = Object.assign({}, tiles.cells);
        delete next[id];
        tiles.cells = next;
        tiles.save();
    }
    function add(id) {
        if (id === "greeting") {
            tiles.greeting = true;
        } else {
            if (!tiles.hasRoom) return;
            tiles.order = tiles.order.concat([id]);
            tiles.cells = tiles.settle(tiles.cells);  // into the first free spot
        }
        tiles.save();
    }
    function hideGreeting() {
        tiles.greeting = false;
        tiles.save();
    }
    // A new grid size, if every shown button still fits on it (each keeps its place where it can).
    function setGridSize(columns, rows) {
        const old = tiles.gridSize;
        tiles.gridSize = [columns, rows];
        if (!tiles.allPlaced(tiles.cells, tiles.order)) {
            tiles.gridSize = old;
            tiles.gridProblem = Messages.i18n("The buttons do not all fit on %1 × %2: hide some or make them smaller first.", columns, rows);
            return false;
        }
        tiles.gridProblem = "";
        tiles.cells = tiles.settle(tiles.cells);
        tiles.save();
        return true;
    }
    function showModelPicker(shown) {
        tiles.modelPicker = shown;
        tiles.save();
    }

    spacing: Kirigami.Units.largeSpacing
    onVisibleChanged: if (!visible) stopEditing()

    // Edit mode's bar: the hint, then its controls, wrapping onto more lines in a narrow window.
    ColumnLayout {
        objectName: "startEditBar"
        visible: tiles.editing
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        // The grid's size, first.
        Flow {
            objectName: "startGridSize"
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            PlasmaComponents3.Label {
                text: Messages.i18n("Grid size")
                font.weight: Font.DemiBold
                height: gridColumnsBox.height
                verticalAlignment: Text.AlignVCenter
            }
            ThemedControls.SpinBox {
                id: gridColumnsBox
                wheelEnabled: false  // scrolling Home must not change the grid
                objectName: "startGridColumns"
                from: 1
                to: tiles.largestGrid
                value: tiles.gridColumns
                Accessible.name: Messages.i18n("Columns")
                onValueModified: if (!tiles.setGridSize(value, tiles.gridRows)) value = tiles.gridColumns
            }
            PlasmaComponents3.Label {
                text: Messages.i18n("columns by")
                height: gridColumnsBox.height
                verticalAlignment: Text.AlignVCenter
            }
            ThemedControls.SpinBox {
                wheelEnabled: false  // scrolling Home must not change the grid
                objectName: "startGridRows"
                from: 1
                to: tiles.largestGrid
                value: tiles.gridRows
                Accessible.name: Messages.i18n("Rows")
                onValueModified: if (!tiles.setGridSize(tiles.gridColumns, value)) value = tiles.gridRows
            }
            PlasmaComponents3.Label {
                text: Messages.i18n("rows")
                height: gridColumnsBox.height
                verticalAlignment: Text.AlignVCenter
            }
        }
        PlasmaComponents3.Label {
            objectName: "startGridProblem"
            Layout.fillWidth: true
            visible: tiles.gridProblem.length > 0
            text: tiles.gridProblem
            wrapMode: Text.Wrap
            color: Kirigami.Theme.negativeTextColor
        }
        PlasmaComponents3.Label {
            Layout.fillWidth: true
            text: tiles.columns === 1
                ? Messages.i18n("Drag a button to move it. Make the window wider to resize buttons.")
                : Messages.i18n("Drag a button to move it, or its corner to resize it.")
            wrapMode: Text.Wrap
            opacity: 0.8
        }
        Flow {
            Layout.fillWidth: true
            visible: !tiles.confirmingReset
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Switch {
                objectName: "startModelPickerSwitch"
                text: Messages.i18n("Model choice")
                checked: tiles.modelPicker
                Accessible.name: Messages.i18n("Show the model choice and how full its context is beside the input box on Home")
                onToggled: tiles.showModelPicker(checked)
            }
            ThemedControls.Button {
                objectName: "startEditReset"
                text: Messages.i18n("Reset to default")
                icon.name: "edit-reset"
                onClicked: tiles.confirmingReset = true
            }
            ThemedControls.Button {
                objectName: "startEditDone"
                text: Messages.i18n("Done")
                icon.name: "dialog-ok-apply"
                onClicked: tiles.stopEditing()
            }
        }
    }
    // Asked once: a reset throws the layout away.
    RowLayout {
        objectName: "startResetConfirm"
        visible: tiles.editing && tiles.confirmingReset
        Layout.fillWidth: true
        PlasmaComponents3.Label {
            Layout.fillWidth: true
            text: Messages.i18n("Put back the default buttons, one cell each, and the greeting?")
            wrapMode: Text.Wrap
        }
        ThemedControls.Button {
            objectName: "startResetYes"
            text: Messages.i18n("Reset")
            icon.name: "edit-reset"
            onClicked: tiles.resetToDefault()
        }
        ThemedControls.Button {
            objectName: "startResetNo"
            text: Messages.i18n("Cancel")
            onClicked: tiles.confirmingReset = false
        }
    }

    Item {
        id: grid
        objectName: "welcomeShortcuts"
        Layout.preferredWidth: tiles.usedWidth
        Layout.alignment: Qt.AlignHCenter  // in the middle when the window cannot be as narrow as the grid
        implicitHeight: tiles.shownRows > 0 ? tiles.rowY(tiles.shownRows) - tiles.gap : 0
        visible: tiles.shownTiles.length > 0 || tiles.editing

        // Edit mode: every cell outlined, so the empty ones can be seen and aimed at.
        Repeater {
            model: tiles.editing && tiles.columns > 1 ? tiles.shownRows * tiles.columns : 0
            Rectangle {
                required property int index
                readonly property rect cell: tiles.rectFor(index % tiles.columns, Math.floor(index / tiles.columns), 1, 1)
                x: cell.x
                y: cell.y
                width: cell.width
                height: cell.height
                radius: Kirigami.Units.cornerRadius * 2
                color: "transparent"
                border.color: Qt.alpha(Kirigami.Theme.textColor, 0.18)
                border.width: 1
            }
        }
        // Where the button being dragged will land.
        Rectangle {
            id: dropPreview
            objectName: "startDropPreview"
            property var target: null  // {column, row, columns, rows}
            visible: target !== null
            readonly property rect area: target ? tiles.rectFor(target.column, target.row, target.columns, target.rows) : Qt.rect(0, 0, 0, 0)
            x: area.x
            y: area.y
            width: area.width
            height: area.height
            radius: Kirigami.Units.cornerRadius * 2
            color: Qt.alpha(tiles.accent, 0.12)
            border.color: tiles.accent
            border.width: 2
        }

        Repeater {
            model: tiles.catalog.length

            PlasmaComponents3.ItemDelegate {
                id: tile
                required property int index
                readonly property var modelData: tiles.catalog[index] || ({})
                readonly property string tileId: modelData.id || ""
                readonly property rect cell: tiles.rectOf(tileId)
                visible: !!tiles.places[tileId]
                property bool dragging: false
                property point grab: Qt.point(0, 0)     // where in the button the drag took hold
                property point pointer: Qt.point(0, 0)  // the pointer, in the grid's coordinates
                objectName: "startTile-" + tileId
                x: dragging ? pointer.x - grab.x : cell.x
                y: dragging ? pointer.y - grab.y : cell.y
                width: cell.width
                height: cell.height
                z: dragging ? 2 : 0
                Behavior on x { enabled: tiles.editing && !tile.dragging; NumberAnimation { duration: Kirigami.Units.shortDuration } }
                Behavior on y { enabled: tiles.editing && !tile.dragging; NumberAnimation { duration: Kirigami.Units.shortDuration } }
                Behavior on width { enabled: tiles.editing; NumberAnimation { duration: Kirigami.Units.shortDuration } }
                Behavior on height { enabled: tiles.editing; NumberAnimation { duration: Kirigami.Units.shortDuration } }

                padding: modelData.field ? Kirigami.Units.smallSpacing : tiles.padding
                text: modelData.label
                enabled: tiles.editing || modelData.enabled !== false
                Accessible.description: tiles.editing ? Messages.i18n("Editing Home") : (modelData.description || "")
                AssistantToolTip {
                    accent: tiles.accent
                    text: tile.modelData.description || ""
                    visible: !tiles.editing && text.length > 0 && tile.hovered
                }
                onClicked: if (!tiles.editing && !modelData.mascot && !modelData.field) tiles.chosen(tileId)
                hoverEnabled: !modelData.field  // the input box's card is only a frame around it
                onPressAndHold: if (!tiles.editing) tiles.startEditing()

                background: Rectangle {
                    radius: Kirigami.Units.cornerRadius * 2
                    color: Qt.alpha(tile.hovered || tile.down || tile.dragging ? tiles.accent : Kirigami.Theme.textColor,
                                    tile.dragging ? 0.2 : tile.down ? 0.16 : tile.hovered ? 0.10 : 0.035)
                    border.color: tile.visualFocus || tiles.editing ? tiles.accent : Qt.alpha(Kirigami.Theme.textColor, 0.14)
                    border.width: tiles.editing ? 2 : 1
                }
                contentItem: tile.modelData.field ? fieldContent : tile.modelData.mascot ? mascotContent : labelContent
                // The input box's card: ResultsView.qml puts the input box itself here (`fieldSlot`).
                Item {
                    id: fieldContent
                    objectName: "homeFieldSlot"
                    visible: tile.modelData.field === true
                    Component.onCompleted: if (tile.modelData.field) tiles.fieldSlot = fieldContent
                }
                // The Happy Bot card: the picture alone, as large as the card allows.
                Loader {
                    id: mascotContent
                    visible: tile.modelData.mascot === true
                    active: visible && tiles.mascotCard !== null
                    sourceComponent: tiles.mascotCard
                }
                Item {
                    id: labelContent
                    visible: tile.modelData.mascot !== true && tile.modelData.field !== true
                    // On the grid: a large icon, centred, over the label, centred, in the middle of the card.
                    ColumnLayout {
                        visible: tiles.columns > 1
                        anchors.centerIn: parent
                        width: parent.width
                        spacing: Kirigami.Units.smallSpacing
                        ActionIcon {
                            objectName: "startTileIcon"
                            source: tile.modelData.icon
                            fallback: "computer-symbolic"
                            accent: tiles.accent
                            Layout.preferredWidth: tiles.iconSize
                            Layout.preferredHeight: tiles.iconSize
                            Layout.alignment: Qt.AlignHCenter
                        }
                        PlasmaComponents3.Label {
                            objectName: "startTileLabel"
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0
                            text: tile.text
                            horizontalAlignment: Text.AlignHCenter
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }
                    }
                    // In a single column: the icon beside the label.
                    RowLayout {
                        visible: tiles.columns === 1
                        anchors.fill: parent
                        spacing: Kirigami.Units.largeSpacing
                        ActionIcon {
                            source: tile.modelData.icon
                            fallback: "computer-symbolic"
                            accent: tiles.accent
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                        }
                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0
                            text: tile.text
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }
                    }
                }

                // Edit mode: the whole button drags (to move it); the grip and × sit above. A mouse moves it once
                // past the drag distance; a finger picks it up with a held press, so a swipe still scrolls Home
                // (roadmap Phase 27). Until then the page may take the gesture.
                MouseArea {
                    objectName: "startTileMove"
                    anchors.fill: parent
                    visible: tiles.editing
                    cursorShape: tile.dragging ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                    preventStealing: tile.dragging
                    property bool byFinger: false
                    onPressed: mouse => {
                        byFinger = mouse.source !== Qt.MouseEventNotSynthesized;
                        tile.grab = Qt.point(mouse.x, mouse.y);
                        tile.pointer = mapToItem(grid, mouse.x, mouse.y);
                        tile.dragging = false;
                    }
                    onPressAndHold: if (byFinger) tile.dragging = true
                    function target() {
                        const place = tiles.places[tile.tileId];
                        const cell = tiles.cellAt(tile.pointer.x - tile.grab.x, tile.pointer.y - tile.grab.y, place.columns, place.rows);
                        return { column: cell.column, row: cell.row, columns: place.columns, rows: place.rows };
                    }
                    onPositionChanged: mouse => {
                        const point = mapToItem(grid, mouse.x, mouse.y);
                        if (!tile.dragging) {
                            if (byFinger || Math.abs(point.x - tile.pointer.x) + Math.abs(point.y - tile.pointer.y)
                                    < Qt.styleHints.startDragDistance)
                                return;
                            tile.dragging = true;
                        }
                        tile.pointer = point;
                        if (tiles.columns > 1) dropPreview.target = target();
                    }
                    onReleased: {
                        if (!tile.dragging)
                            return;
                        if (tiles.columns > 1) {
                            const place = target();
                            tiles.moveTile(tile.tileId, place.column, place.row);
                        }
                        dropPreview.target = null;
                        tile.dragging = false;
                        tiles.save();
                    }
                    onCanceled: {
                        dropPreview.target = null;
                        tile.dragging = false;
                    }
                }

                ThemedControls.ToolButton {
                    objectName: "startTileHide-" + tile.tileId
                    visible: tiles.editing
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: tiles.controlMargin
                    // The input card is only one control tall. Put Hide beside its resize grip.
                    anchors.rightMargin: tiles.controlMargin + (tile.modelData.field && tiles.columns > 1
                        ? Look.touchTarget + Kirigami.Units.smallSpacing : 0)
                    icon.name: "window-close"
                    display: QQC2.AbstractButton.IconOnly
                    text: Messages.i18n("Hide %1", tile.modelData.name || tile.modelData.label)
                    Accessible.name: text
                    onClicked: tiles.hide(tile.tileId)
                }

                // The corner grip: drag to resize by whole cells.
                Rectangle {
                    objectName: "startTileResize-" + tile.tileId
                    visible: tiles.editing && tiles.columns > 1
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: tiles.controlMargin
                    width: Look.touchTarget  // as big as the × above it
                    height: width
                    radius: Kirigami.Units.cornerRadius
                    color: Qt.alpha(tiles.accent, 0.36)  // leave the label visible behind the grip
                    Accessible.role: Accessible.Grip
                    Accessible.name: Messages.i18n("Resize %1", tile.modelData.name || tile.modelData.label)
                    Kirigami.Icon {
                        anchors.centerIn: parent
                        width: Kirigami.Units.iconSizes.smallMedium  // as the ×'s icon
                        height: width
                        source: "transform-scale"
                        color: Kirigami.Theme.textColor
                        isMask: true
                    }
                    MouseArea {
                        objectName: "startTileResizeArea"
                        anchors.fill: parent
                        cursorShape: Qt.SizeFDiagCursor
                        preventStealing: true
                        property point start
                        property size startSize
                        onPressed: mouse => {
                            start = mapToItem(grid, mouse.x, mouse.y);
                            startSize = Qt.size(tile.cell.width, tile.cell.height);
                        }
                        onPositionChanged: mouse => {
                            const now = mapToItem(grid, mouse.x, mouse.y);
                            tiles.resizeTile(tile.tileId,
                                         Math.round((startSize.width + now.x - start.x + tiles.gap) / (tiles.cellWidth + tiles.gap)),
                                         Math.round((startSize.height + now.y - start.y + tiles.gap) / (tiles.cellHeight + tiles.gap)));
                        }
                        onReleased: tiles.save()
                    }
                }
            }
        }
    }

    // Edit mode: the buttons not shown, to add back.
    ColumnLayout {
        objectName: "startHiddenTiles"
        visible: tiles.editing && tiles.hiddenTiles.length > 0
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        PlasmaComponents3.Label {
            text: Messages.i18n("Add to Home")
            font.weight: Font.DemiBold
        }
        PlasmaComponents3.Label {
            objectName: "startNoRoom"
            visible: !tiles.hasRoom
            Layout.fillWidth: true
            text: Messages.i18n("Home is full: hide a button or make one smaller to add another.")
            wrapMode: Text.Wrap
            opacity: 0.8
        }
        Flow {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            Repeater {
                model: tiles.hiddenTiles
                ThemedControls.Button {
                    required property var modelData
                    objectName: "startTileAdd-" + modelData.id
                    enabled: modelData.id === "greeting" || tiles.hasRoom
                    text: modelData.name || modelData.label
                    icon.name: "list-add"
                    onClicked: tiles.add(modelData.id)
                }
            }
        }
    }
}
