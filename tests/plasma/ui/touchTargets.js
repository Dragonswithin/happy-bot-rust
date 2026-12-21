// SPDX-License-Identifier: MIT
// Shared by the QML tests (tst_TouchTargets.qml): finds what a finger cannot press comfortably on a page,
// every shown, enabled control smaller than Look.qml's `touchTarget` (roadmap Phase 27, "one mode for both").
// A control is anything that can be pressed or dragged: a button or delegate (it has `clicked`), a MouseArea
// taking a button, a slider, a drop-down, a spin box's +/− and a text field. Only what is on screen counts: hidden items,
// see-through ones and those clipped out of their scroll area are skipped. Returns readable descriptions,
// so a failing test names each control by its objectName, text or accessible name and its size.
.pragma library

function shown(item, root) {
    for (let at = item; at && at !== root; at = at.parent) {
        if (!at.visible || at.opacity === 0)
            return false;
    }
    return true;
}

// Whether any part of the item is inside every clipping ancestor (a scroll area hides what is scrolled away).
function onScreen(item, root) {
    const box = item.mapToItem(root, 0, 0, item.width, item.height);
    if (box.width <= 0 || box.height <= 0 || box.x + box.width <= 0 || box.y + box.height <= 0
            || box.x >= root.width || box.y >= root.height)
        return false;
    for (let at = item.parent; at && at !== root; at = at.parent) {
        if (!at.clip)
            continue;
        const area = at.mapToItem(root, 0, 0, at.width, at.height);
        if (box.x >= area.x + area.width || box.x + box.width <= area.x
                || box.y >= area.y + area.height || box.y + box.height <= area.y)
            return false;
    }
    return true;
}

function kind(item) {
    if (item.hasOwnProperty("acceptedButtons") && item.hasOwnProperty("pressAndHoldInterval"))
        return item.acceptedButtons !== 0 ? "MouseArea" : "";  // a hover-only area is not pressed
    if (item.hasOwnProperty("up") && item.hasOwnProperty("down") && item.hasOwnProperty("stepSize"))
        return "SpinBox";
    if (typeof item.textAt === "function" && item.hasOwnProperty("popup"))
        return "ComboBox";
    if (item.hasOwnProperty("handle") && item.hasOwnProperty("position") && item.hasOwnProperty("stepSize"))
        return "Slider";
    // A text field, unless it is a SpinBox's own text, which is pressed within the (checked) box.
    if (item.hasOwnProperty("cursorPosition") && item.hasOwnProperty("echoMode"))
        return item.parent && item.parent.hasOwnProperty("stepSize") ? "" : "TextField";
    if (typeof item.clicked === "function" && item.hasOwnProperty("checkable"))
        return "Button";
    return "";
}

function name(item) {
    return item.objectName || item.text || item.Accessible?.name || item.placeholderText || String(item).split("(")[0];
}

function tooSmall(root, minimum) {
    const found = [];
    const least = minimum - 1;  // rounding
    function visit(item) {
        if (!item.visible || item.opacity === 0)
            return;
        const what = kind(item);
        if (what && item.enabled && shown(item, root) && onScreen(item, root)) {
            if (what === "SpinBox") {
                for (const step of [item.up.indicator, item.down.indicator])
                    if (step && (step.width < least || step.height < least))
                        found.push(`${name(item)} (SpinBox step ${Math.round(step.width)}×${Math.round(step.height)})`);
            } else if (what === "Slider" || what === "TextField" || what === "ComboBox") {
                if (item.height < least)
                    found.push(`${name(item)} (${what} ${Math.round(item.width)}×${Math.round(item.height)})`);
            } else if (item.width < least || item.height < least) {
                found.push(`${name(item)} (${what} ${Math.round(item.width)}×${Math.round(item.height)})`);
            }
        }
        for (const child of item.children)
            visit(child);
    }
    visit(root);
    return found;
}
