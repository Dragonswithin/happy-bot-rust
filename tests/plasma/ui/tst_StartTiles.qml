// SPDX-License-Identifier: MIT
// StartTiles.qml: Home's buttons on a 4 × 4 grid of equal square cells (a large icon centred over its label), each where the user put it (gaps kept; a button without
// a place, or whose place is taken, goes to the first free spot), and Home's edit mode: holding a button starts
// it, clicks then open nothing, a drag (by mouse, or by a finger after holding) drops a button on the cells under
// it and pushes a covered one aside while a finger's quick swipe leaves it, the
// corner resizes it (as big as the grid, whose size is chosen up to 4 × 4 with cards one size), × hides a button or the greeting and the list adds them
// back, Reset to default asks first, and each change is reported once for saving. The Happy Bot card does nothing
// when clicked. Mascot look and Native. Nothing is saved; `edited` is recorded.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 1000
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }

    HappyBot.StartTiles {
        id: tiles
        width: 600
        catalog: [{id: "files", label: "Find a file", icon: "folder"},
                  {id: "web", label: "Search the web", icon: "globe"},
                  {id: "calendar", name: "Date and calendar", label: "10:18 PM\nMon 30 Nov", icon: "view-calendar"},
                  {id: "help", label: "Desktop help", icon: "help"},
                  {id: "quick", label: "Quick settings", icon: "configure"},
                  {id: "tasks", label: "Tasks", icon: "view-task"},
                  {id: "mascot", name: "Happy Bot", label: "", mascot: true},
                  {id: "field", name: "Input box", label: "", field: true}]
        mascotCard: Component { Rectangle { objectName: "mascotPicture"; color: "teal" } }
        accent: "#72c8bf"
    }
    SignalSpy { id: edits; target: tiles; signalName: "edited" }
    SignalSpy { id: choices; target: tiles; signalName: "chosen" }

    TestCase {
        name: "StartTiles"
        when: windowShown

        function init() {
            tiles.stopEditing();
            tiles.savedOrder = ["files", "web", "calendar", "help", "quick"];
            tiles.savedCells = {};
            tiles.savedGreeting = true;
            tiles.savedField = false;  // the input box's own test below shows it
            tiles.savedModelPicker = true;
            tiles.savedGrid = [4, 4];
            tiles.nativeLook = false;
            edits.clear();
            choices.clear();
        }
        function tile(id) { return findChild(tiles, "startTile-" + id); }
        function place(id) { const p = tiles.places[id]; return [p.column, p.row, p.columns, p.rows]; }
        // The last edit as [order, cells, greeting, the whole layout].
        function lastEdit() {
            const layout = edits.signalArguments[edits.count - 1][0];
            return [layout.order, layout.cells, layout.greeting, layout];
        }
        // Drags a button by the pointer, in the grid's coordinates (the button follows the pointer).
        function drag(id, column, row) {
            const grid = findChild(tiles, "welcomeShortcuts");
            waitForItemPolished(tiles);  // edit mode's bar above the grid has just appeared
            waitForRendering(tiles);
            const from = tiles.rectOf(id);
            const startX = from.x + 10, startY = from.y + 10;
            tryCompare(tile(id), "x", from.x);  // settled in its cell (edit mode animates moves)
            tryCompare(tile(id), "y", from.y);
            const endX = column * (tiles.cellWidth + tiles.gap) + 10, endY = row * (tiles.cellHeight + tiles.gap) + 10;
            mousePress(grid, startX, startY);
            mouseMove(grid, (startX + endX) / 2, (startY + endY) / 2);
            mouseMove(grid, endX, endY);
            const preview = findChild(tiles, "startDropPreview");
            verify(preview.visible);
            mouseRelease(grid, endX, endY);
            verify(!findChild(tiles, "startDropPreview").visible);
        }

        function test_every_cell_is_the_same_height_data() {
            return [{tag: "mascot", nativeLook: false}, {tag: "Native", nativeLook: true}];
        }
        function test_every_cell_is_the_same_height(data) {
            tiles.nativeLook = data.nativeLook;
            compare(tiles.columns, 4);
            // The two-line date and time and a one-line label on the last row: one height.
            for (const id of tiles.savedOrder) compare(tile(id).height, tiles.cellHeight, id);
            tryVerify(() => tile("quick").y > tile("files").y);  // the fifth goes on a second row
            verify(!tile("tasks").visible);  // not shown
        }

        // Cards are square, and big enough for edit mode's fingertip-sized × beside the icon (the maintainer,
        // 2026-12-01).
        function test_cards_are_square_with_room_for_their_controls() {
            tryVerify(() => tile("files") && tile("files").width > 0);
            compare(Math.round(tile("files").width), Math.round(tile("files").height));
            verify(tiles.cellWidth >= tiles.minimumCellWidth && tiles.cellWidth >= tiles.contentHeight);
        }

        function test_icons_are_large_and_centred_over_a_centred_label() {
            const card = tile("files");
            const icon = findChild(card, "startTileIcon");
            const label = findChild(card, "startTileLabel");
            compare(icon.width, tiles.iconSize);
            verify(tiles.iconSize > 22);
            const middle = icon.mapToItem(card, icon.width / 2, 0).x;
            verify(Math.abs(middle - card.width / 2) < 1.5);
            compare(label.horizontalAlignment, Text.AlignHCenter);
            verify(label.mapToItem(card, 0, 0).y > icon.mapToItem(card, 0, icon.height).y - 1);  // under it
        }

        function test_the_grid_stops_at_four_by_four() {
            tiles.savedOrder = ["files", "web"];
            tiles.startEditing();
            tiles.hideGreeting();
            tiles.resizeTile("files", 4, 4);  // would leave web no room: refused
            compare(place("files"), [0, 0, 1, 1]);
            compare(place("web"), [1, 0, 1, 1]);
            tiles.resizeTile("web", 9, 9);  // as far as the grid's right and bottom edges
            compare(place("web"), [1, 0, 3, 4]);
            tiles.moveTile("files", 0, 3);  // the bottom row
            compare(place("files"), [0, 3, 1, 1]);
            compare(tiles.cellAt(0, 99999, 1, 1).row, 3);  // a drop below the grid lands on its last row
            verify(tiles.hasRoom);
            // Full: nothing to add.
            tiles.moveTile("files", 0, 0);
            tiles.resizeTile("files", 1, 4);
            compare(place("files"), [0, 0, 1, 4]);
            verify(!tiles.hasRoom);
            verify(findChild(tiles, "startNoRoom").visible);
            verify(!findChild(tiles, "startTileAdd-tasks").enabled);
            tiles.add("tasks");
            verify(tiles.order.indexOf("tasks") < 0);
        }

        function test_the_input_box_is_a_card_of_its_own() {
            tiles.savedField = true;
            compare(place("field"), [0, 0, 4, 1]);  // the grid's width, first, until moved
            compare(place("files"), [0, 1, 1, 1]);
            verify(!!tiles.fieldSlot && tiles.fieldSlot.visible);
            compare(tiles.fieldSlot.objectName, "homeFieldSlot");
            tile("field").clicked();
            compare(choices.count, 0);  // only a frame around the box
            tiles.startEditing();
            tiles.resizeTile("field", 2, 3);
            compare(place("field"), [0, 0, 2, 1]);  // one row tall, always
            tiles.moveTile("field", 2, 3);
            compare(place("field"), [2, 3, 2, 1]);
            tiles.save();  // (a drag or the grip saves on release)
            verify(lastEdit()[3].field);
            verify(lastEdit()[0].indexOf("field") < 0);  // not one of the buttons in `start_screen`
            compare(lastEdit()[1].field, [2, 3, 2, 1]);
            const hide = findChild(tiles, "startTileHide-field");
            const grip = findChild(tiles, "startTileResize-field");
            verify(hide.x + hide.width <= grip.x);
            mouseClick(hide);
            verify(!lastEdit()[3].field);
            verify(!!findChild(tiles, "startTileAdd-field"));
            // The model choice switch.
            const choice = findChild(tiles, "startModelPickerSwitch");
            verify(choice.checked);
            choice.toggle();
            choice.toggled();
            verify(!lastEdit()[3].modelPicker);
        }

        function test_a_row_holding_only_the_input_box_is_as_short_as_the_box() {
            tiles.savedField = true;
            tiles.fieldHeight = 36;
            const rect = tiles.rectOf("field");
            compare(rect.height, tiles.fieldRowHeight);
            verify(tiles.fieldRowHeight < tiles.cellHeight);
            compare(tiles.rectOf("files").y, rect.height + tiles.gap);  // the next row starts right under it
            compare(tile("files").height, tiles.cellHeight);
            // Shortened, cards can share its row, which is then a full row.
            tiles.startEditing();
            tiles.resizeTile("field", 2, 1);
            tiles.moveTile("files", 3, 0);
            compare(place("files"), [3, 0, 1, 1]);
            compare(tiles.rectOf("field").height, tiles.cellHeight);
            tiles.stopEditing();
            tiles.fieldHeight = 0;
        }

        function test_the_input_box_does_not_count_against_the_grid() {
            tiles.savedField = true;
            tiles.savedOrder = ["files"];
            tiles.startEditing();
            compare(tiles.layoutRows, 5);  // 4 × 4 for cards, and the box's row
            tryCompare(findChild(tiles, "welcomeShortcuts"), "height", tiles.rowY(5) - tiles.gap);
            // A 4 × 4 card fits beside the box's row.
            verify(tiles.placeTile("files", 0, 1, 4, 4));
            compare(place("files"), [0, 1, 4, 4]);
            compare(place("field"), [0, 0, 4, 1]);
            verify(!tiles.hasRoom);
            // A narrower box leaves room in its row.
            tiles.resizeTile("field", 3, 1);
            verify(tiles.hasRoom);
            tiles.add("tasks");
            compare(place("tasks"), [3, 0, 1, 1]);
            tiles.hide("field");
            compare(tiles.layoutRows, 4);
        }

        function test_buttons_stay_where_they_were_put_gaps_and_all() {
            tiles.savedCells = {files: [0, 0, 1, 1], web: [3, 2, 1, 1], calendar: [1, 0, 2, 2]};
            compare(place("files"), [0, 0, 1, 1]);
            compare(place("web"), [3, 2, 1, 1]);  // the rest of row 2 stays empty
            compare(place("calendar"), [1, 0, 2, 2]);
            compare(place("help"), [3, 0, 1, 1]);  // no place of its own: the first free spot
            compare(place("quick"), [0, 1, 1, 1]);
            compare(tiles.rowCount, 3);
            // A place already taken (here by files) is not used twice: the later button moves on.
            tiles.savedCells = {files: [0, 0, 1, 1], web: [0, 0, 1, 1]};
            compare(place("web"), [1, 0, 1, 1]);
        }

        function test_holding_a_button_starts_edit_mode_where_clicks_open_nothing() {
            tile("files").clicked();
            compare(choices.count, 1);
            compare(choices.signalArguments[0][0], "files");
            tile("web").pressAndHold();
            verify(tiles.editing);
            verify(findChild(tiles, "startEditBar").visible);
            compare(findChild(tiles, "welcomeShortcuts").height,  // the whole 4 × 4 grid to drag into
                    4 * tiles.cellHeight + 3 * tiles.gap);
            tile("web").clicked();
            compare(choices.count, 1);
            findChild(tiles, "startEditDone").clicked();
            verify(!tiles.editing);
            compare(edits.count, 0);  // nothing changed, nothing saved
        }

        function test_a_dragged_button_lands_where_it_is_dropped_leaving_a_gap() {
            tiles.startEditing();
            drag("files", 2, 2);
            compare(place("files"), [2, 2, 1, 1]);
            compare(place("web"), [1, 0, 1, 1]);  // the others stay put
            compare(place("quick"), [0, 1, 1, 1]);
            compare(edits.count, 1);
            compare(lastEdit()[1].files, [2, 2, 1, 1]);
            // Saved in reading order, row by row.
            compare(lastEdit()[0], ["web", "calendar", "help", "quick", "files"]);
            tryCompare(tile("files"), "x", tiles.rectOf("files").x);
        }

        // A finger (roadmap Phase 27): a quick swipe over a button leaves it be, so Home can scroll; a press
        // held on it picks it up, and it then follows the finger.
        function test_a_finger_holds_a_button_to_move_it_and_a_swipe_leaves_it() {
            tiles.startEditing();
            const grid = findChild(tiles, "welcomeShortcuts");
            waitForItemPolished(tiles);
            waitForRendering(tiles);
            const from = tiles.rectOf("files");
            tryCompare(tile("files"), "x", from.x);
            const startX = from.x + 10, startY = from.y + 10;
            const endX = 2 * (tiles.cellWidth + tiles.gap) + 10, endY = 2 * (tiles.cellHeight + tiles.gap) + 10;
            let touch = touchEvent(grid);
            touch.press(0, grid, startX, startY).commit();
            touch.move(0, grid, (startX + endX) / 2, (startY + endY) / 2).commit();
            touch.move(0, grid, endX, endY).commit();
            touch.release(0, grid, endX, endY).commit();
            compare(place("files"), [0, 0, 1, 1]);
            compare(edits.count, 0);
            touch = touchEvent(grid);
            touch.press(0, grid, startX, startY).commit();
            wait(Qt.styleHints.mousePressAndHoldInterval + 200);
            touch.move(0, grid, (startX + endX) / 2, (startY + endY) / 2).commit();
            touch.move(0, grid, endX, endY).commit();
            touch.release(0, grid, endX, endY).commit();
            compare(place("files"), [2, 2, 1, 1]);
            compare(edits.count, 1);
        }

        function test_a_button_dropped_on_another_pushes_it_to_a_free_spot() {
            tiles.startEditing();
            drag("files", 1, 0);  // onto web
            compare(place("files"), [1, 0, 1, 1]);
            compare(place("web"), [0, 0, 1, 1]);  // the first free spot
        }

        function test_resizing_by_the_corner_and_stacking_four_tall() {
            tiles.savedOrder = ["files", "web", "mascot"];
            tiles.startEditing();
            const grip = findChild(tiles, "startTileResize-web");
            verify(grip.visible);
            const stepX = tiles.cellWidth + tiles.gap, stepY = tiles.cellHeight + tiles.gap;
            mousePress(grip, grip.width / 2, grip.height / 2);
            mouseMove(grip, grip.width / 2 + stepX, grip.height / 2 + stepY);
            mouseRelease(grip, grip.width / 2 + stepX, grip.height / 2 + stepY);
            compare(place("web"), [1, 0, 2, 2]);  // covered the mascot's cell: it moved on
            compare(place("mascot"), [3, 0, 1, 1]);
            compare(edits.count, 1);
            // As tall as the grid; never past its right edge.
            tiles.resizeTile("mascot", 3, 9);
            compare(place("mascot"), [3, 0, 1, 4]);
        }

        function test_the_grid_size_is_chosen_up_to_four_by_four_with_cards_one_size() {
            const width = tiles.cellWidth, height = tiles.cellHeight;
            tiles.startEditing();
            verify(findChild(tiles, "startGridSize").visible);
            compare(findChild(tiles, "startGridColumns").to, 4);
            compare(findChild(tiles, "startGridRows").to, 4);
            verify(tiles.setGridSize(3, 2));  // five buttons fit on six cells
            compare(tiles.columns, 3);
            compare(tiles.cellWidth, width);  // the same size of card
            compare(tiles.cellHeight, height);
            compare(tiles.usedWidth, 3 * width + 2 * tiles.gap);  // Home narrower instead
            for (const id of tiles.order) {
                const p = tiles.places[id];
                verify(p.column + p.columns <= 3 && p.row + p.rows <= 2, id);
            }
            compare(lastEdit()[3].grid, [3, 2]);
            compare(findChild(tiles, "startGridColumns").value, 3);
            // Too small for the buttons: refused, with the reason.
            verify(!tiles.setGridSize(2, 2));
            compare(tiles.columns, 3);
            verify(findChild(tiles, "startGridProblem").visible);
            verify(tiles.setGridSize(4, 4));
            verify(!findChild(tiles, "startGridProblem").visible);
        }

        function test_the_happy_bot_card_shows_its_picture_and_does_nothing() {
            tiles.savedOrder = ["mascot"];
            verify(!!findChild(tile("mascot"), "mascotPicture"));
            tile("mascot").clicked();
            compare(choices.count, 0);
            tile("mascot").pressAndHold();
            verify(tiles.editing);
        }

        function test_hiding_and_adding_buttons_and_the_greeting() {
            tiles.startEditing();
            findChild(tiles, "startTileHide-help").clicked();
            compare(lastEdit()[0], ["files", "web", "calendar", "quick"]);
            verify(!("help" in lastEdit()[1]));
            verify(!tile("help").visible);
            tiles.hideGreeting();
            compare(lastEdit()[2], false);
            findChild(tiles, "startTileAdd-tasks").clicked();
            verify(lastEdit()[0].indexOf("tasks") >= 0);
            compare(lastEdit()[1].tasks, [3, 0, 1, 1]);  // the first free spot, where help was
            findChild(tiles, "startTileAdd-greeting").clicked();
            compare(lastEdit()[2], true);
            compare(findChild(tiles, "startTileAdd-greeting"), null);
        }

        function test_reset_to_default_asks_first() {
            tiles.savedOrder = ["tasks", "files"];
            tiles.savedCells = {files: [2, 3, 2, 2]};
            tiles.savedGreeting = false;
            tiles.startEditing();
            findChild(tiles, "startEditReset").clicked();
            verify(findChild(tiles, "startResetConfirm").visible);
            findChild(tiles, "startResetNo").clicked();
            compare(edits.count, 0);  // nothing yet
            findChild(tiles, "startEditReset").clicked();
            findChild(tiles, "startResetYes").clicked();
            compare(edits.count, 1);
            compare(lastEdit()[0], ["files", "web", "help", "calendar"]);  // in reading order, the known ones
            compare(lastEdit()[1].field, [0, 0, 4, 1]);  // the input box back across the top
            compare(lastEdit()[1].files, [0, 1, 1, 1]);
            compare(lastEdit()[2], true);
            verify(lastEdit()[3].field && lastEdit()[3].modelPicker);
            compare(lastEdit()[3].grid, [4, 4]);
            verify(tiles.editing);  // still editing, to carry on from the default
        }
    }
}
