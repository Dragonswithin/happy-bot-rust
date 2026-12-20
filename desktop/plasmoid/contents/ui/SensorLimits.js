// SPDX-License-Identifier: MIT
.pragma library

const keys = ["low", "high", "critical"]

// Non-temperature device ranges are informational in recommended mode.
// Editing one alarm must never arm every reported minimum and maximum.
function defaults(sensor) {
    const r = sensor.unit === "°C" ? sensor.recommended : null
    return {low: r?.low ?? null, high: r?.high ?? null, critical: r?.critical ?? null}
}

function limits(sensor, rule) {
    if (rule?.mode !== "custom") return defaults(sensor)
    return {low: rule.low ?? null, high: rule.high ?? null, critical: rule.critical ?? null}
}

function ordered(values) {
    const set = keys.map(k => values[k]).filter(n => n != null)
    return set.every((n, i) => !i || n >= set[i - 1])
}

// Removing the last override returns the channel to recommended mode,
// including any sustained advisory, without losing its note.
function rule(sensor, values, offset, note) {
    const result = {}
    if (note) result.note = note
    const base = defaults(sensor)
    if (!offset && keys.every(k => values[k] === base[k])) {
        return note ? {mode: "recommended", note} : null
    }
    result.mode = "custom"
    for (const k of keys) {
        if (values[k] != null) result[k] = values[k]
    }
    if (offset) result.offset = offset
    return result
}

// These are slider scales, never implicit alarm thresholds. Keep them
// fixed through a drag. Larger readings and saved limits extend the range.
function scale(sensor, values) {
    const [span, step] = ({
        "°C": [120, 1], "RPM": [5000, 10], "V": [2, 0.01], "A": [5, 0.01],
        "W": [100, 0.1], "J": [100, 1], "% RH": [100, 1], "MHz": [3000, 1]
    })[sensor.unit] || [100, 1]
    const reading = sensor.value ?? sensor.raw ?? 0
    const points = [reading * 1.25, ...keys.map(k => values[k]),
                    ...keys.map(k => sensor.recommended?.[k])].filter(n => n != null)
    const part = span / 10
    return {step, from: Math.floor(Math.min(0, ...points) / part) * part,
            to: Math.ceil(Math.max(span, ...points) / part) * part}
}

function clamp(key, value, values) {
    const i = keys.indexOf(key)
    const below = keys.slice(0, i).map(k => values[k]).filter(n => n != null)
    const above = keys.slice(i + 1).map(k => values[k]).filter(n => n != null)
    return Math.min(...above, Math.max(...below, value))
}

// A missing limit stays off until explicitly enabled. Put its initial
// thumb near the reading and on the correct side of any active limits.
function initial(sensor, key, values, scale, remembered) {
    const center = sensor.value ?? sensor.raw ?? (scale.to + scale.from) / 2
    if (remembered != null) return clamp(key, remembered, values)
    const suggested = sensor.recommended?.[key]
    // A device maximum of zero on an idle port isn't a useful first alert.
    if (suggested != null && (sensor.unit === "°C" || (key === "low" ? suggested < center : suggested > center)))
        return clamp(key, suggested, values)
    const gap = (scale.to - scale.from) / 10
    const value = center + (key === "low" ? -1 : key === "high" ? 1 : 2) * gap
    const stepped = Number((Math.round(value / scale.step) * scale.step).toFixed(6))
    return clamp(key, Math.max(scale.from, Math.min(scale.to, stepped)), values)
}
