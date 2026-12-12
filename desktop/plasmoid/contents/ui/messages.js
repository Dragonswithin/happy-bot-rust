// Qt-only hosts do not have a KLocalizedContext. Preserve positional
// substitutions and plural counts, including literal percent signs.
.pragma library
function format(message, args, first) {
    return message.replace(/%(\d+)/g, (original, index) => {
        const pos = Number(index) - 1 + first
        return pos < args.length ? String(args[pos]) : original
    })
}
function i18n(message) {
    return format(qsTranslate("HappyBot", message), arguments, 1)
}
function i18np(one, many, count) {
    return format(qsTranslate("HappyBot", count === 1 ? one : many), arguments, 2)
}
