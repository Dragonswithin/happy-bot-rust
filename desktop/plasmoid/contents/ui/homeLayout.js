// SPDX-License-Identifier: MIT
// Read-only projection of the KDE StartTiles layout. Saved rectangles win,
// then missing or overlapping entries take the first free space.
.pragma library

function place(order, saved, columns, rows) {
    const slots = {}
    if (columns === 1) {
        order.forEach((key, i) => slots[key] = [0, i, 1, 1])
        return slots
    }
    function reserve(key, col, row, w, h) {
        if (col < 0 || col + w > columns || row < 0 || row + h > rows)
            return false
        for (const [x, y, width, height] of Object.values(slots)) {
            if (x < col + w && y < row + h && col < x + width && row < y + height)
                return false
        }
        slots[key] = [col, row, w, h]
        return true
    }
    for (const key of order) {
        const rect = saved[key]
        if (rect)
            reserve(key, rect[0], rect[1], rect[2], rect[3])
    }
    function firstFree(key, width, height) {
        for (let row = 0; row < rows && !slots[key]; ++row)
            for (let col = 0; col < columns && !slots[key]; ++col)
                reserve(key, col, row, width, height)
    }
    for (const key of order) {
        if (slots[key]) continue
        const rect = saved[key] || [0, 0, key === "field" ? columns : 1, 1]
        firstFree(key, rect[2], rect[3])
        // A saved layout can leave gaps without an entire free row. KDE
        // keeps the input in the first free cell in that case.
        if (key === "field" && !slots.field)
            firstFree(key, 1, 1)
    }
    return slots
}
