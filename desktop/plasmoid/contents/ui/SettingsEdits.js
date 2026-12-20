// SPDX-License-Identifier: MIT
.pragma library

function copy(value) {
    return JSON.parse(JSON.stringify(value))
}

function object(value) {
    return value !== null && typeof value === "object" && !Array.isArray(value)
}

// Capture a form's values while its controls still exist. Lists are single
// values since an index can mean something else after a reorder.
function edits(before, after, path = [], result = []) {
    if (object(before) && object(after)) {
        for (const key of Object.keys(before))
            edits(before[key], after[key], path.concat(key), result)
        for (const key of Object.keys(after)) {
            if (!Object.prototype.hasOwnProperty.call(before, key))
                edits(undefined, after[key], path.concat(key), result)
        }
    } else if (JSON.stringify(before) !== JSON.stringify(after)) {
        result.push({ path, before, after })
    }
    return result
}

// Only reapply changes whose old value is still current. A simultaneous
// change to the same field needs the user's attention.
function apply(settings, changes) {
    const result = copy(settings)
    for (const change of changes) {
        let parent = result
        for (const part of change.path.slice(0, -1)) {
            if (!Object.prototype.hasOwnProperty.call(parent, part) || !object(parent[part]))
                return null
            parent = parent[part]
        }
        const key = change.path[change.path.length - 1]
        const current = Object.prototype.hasOwnProperty.call(parent, key) ? parent[key] : undefined
        if (JSON.stringify(current) === JSON.stringify(change.after))
            continue
        if (JSON.stringify(current) !== JSON.stringify(change.before))
            return null
        if (change.after === undefined)
            delete parent[key]
        else
            parent[key] = change.after
    }
    return result
}
