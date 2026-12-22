/*
    SPDX-License-Identifier: MIT
*/

/**
 * Splits an answer's Markdown into the parts AnswerBody.qml draws
 * differently, so code can be copied with one press and files opened with
 * one click:
 *
 * - `{kind: "text", text}`: ordinary Markdown (paragraphs, lists, tables,
 *   links), drawn as Markdown.
 * - `{kind: "code", language, code}`: a fenced code block (``` or ~~~, with
 *   an optional language word), drawn in a box with a Copy button. A fence
 *   that is not closed yet, while an answer is still arriving, runs to the
 *   end.
 * - `{kind: "files", paths}`: two or more lines in a row that each hold only
 *   a path on this computer (starting with `/`, `~/` or, when `home` is a
 *   Windows path, a drive), optionally as a list item or in backticks, drawn
 *   as rows that open the file. `~` becomes `home`. A single path stays in
 *   the text.
 *
 * `split(markdown, home)` returns the parts in order; empty text parts are
 * dropped. Pure function, no Qt: tests/test_answer_parts.py runs it in
 * Node.
 */
.pragma library

const FENCE = /^\s*(`{3,}|~{3,})\s*([\w+#.-]*)\s*$/;
const PATH_LINE = /^\s*(?:[-*+]\s+|\d+[.)]\s+)?`?((?:~\/|\/)[^`]*?)`?\s*$/;
const WINDOWS_PATH_LINE = /^\s*(?:[-*+]\s+|\d+[.)]\s+)?`?((?:~|[A-Za-z]:)[\\/][^`]*?)`?\s*$/;

// Some chat models append a standalone XML envelope to ordinary prose. Qt's Markdown reader
// treats it as raw HTML and joins the surrounding paragraphs. Only interpret a terminal envelope.
function presentation(source, request) {
    const unchanged = {markdown: source, speech: source};
    const literal = /\b(?:xml|html|markup|verbatim|literal)\b|<\/?(?:answer|response)>|\b(?:answer|response)\s+tags?\b/i.test(request || "");
    const opening = (literal ? /(?:^|\r?\n\r?\n)<(answer|response)>(?:[ \t]*\r?\n)?/i
                             : /(?:^|\r?\n\r?\n)<(answer|response)>[ \t]*\r?\n/i).exec(source);
    if (!opening) return unchanged;
    const before = source.slice(0, opening.index);
    let fence = "";
    for (const line of before.split("\n")) {
        const delimiter = FENCE.exec(line);
        if (!delimiter) continue;
        if (!fence) fence = delimiter[1];
        else if (line.trim().startsWith(fence) && /^`+$|^~+$/.test(line.trim())) fence = "";
    }
    if (fence) return unchanged;
    const tag = opening[1];
    const tail = source.slice(opening.index + opening[0].length);
    const closing = "</" + tag + ">";
    const close = new RegExp((literal ? "" : "(?:^|\\r?\\n)") + closing + "\\s*$", "i").exec(tail);
    if (!close && tail.toLowerCase().includes(closing.toLowerCase())) return unchanged;
    let inner = close ? tail.slice(0, close.index) : tail;
    // A second root, HTML fragment, or completed wrapper followed by more prose is ambiguous.
    if (literal) {
        const xml = source.slice(opening.index + opening[0].indexOf("<"));
        let fenceLength = 3;
        for (const run of xml.match(/~+/g) || []) fenceLength = Math.max(fenceLength, run.length + 1);
        const delimiter = "~".repeat(fenceLength);
        return {markdown: (before ? before + "\n\n" : "") + delimiter + "xml\n" + xml + "\n" + delimiter, speech: source};
    }
    if (/<\/?[a-z][^>]*>/i.test(inner) || /(?:^|\n)[ \t]*(?:`{3,}|~{3,})/.test(inner)) return unchanged;
    if (!close) {
        const end = inner.lastIndexOf("\n");
        const partial = inner.slice(end + 1).toLowerCase();
        if (partial && closing.toLowerCase().startsWith(partial)) inner = inner.slice(0, Math.max(0, end));
    }
    let shown = before ? before + "\n\n" + inner : inner;
    // Preserve any distinct detail, even when the two paragraphs sound similar.
    if (close && before) {
        const prior = before.trim();
        if (prior === inner.trim() || prior.split(/\n\s*\n/).pop().trim() === inner.trim()) shown = before;
    }
    return {markdown: shown, speech: shown};
}

function pathOf(line, home) {
    const match = (/^[A-Za-z]:/.test(home) ? WINDOWS_PATH_LINE : PATH_LINE).exec(line);
    if (!match || match[1].indexOf("://") !== -1 || match[1].length < 2) {
        return "";
    }
    const path = match[1].trim();
    return path.startsWith("~") ? home + path.substring(1) : path;
}

function split(markdown, home) {
    const lines = String(markdown || "").split("\n");
    const parts = [];
    let text = [];

    function flushText() {
        const joined = text.join("\n");
        if (joined.trim().length > 0) {
            parts.push({ kind: "text", text: joined });
        }
        text = [];
    }

    let index = 0;
    while (index < lines.length) {
        const fence = FENCE.exec(lines[index]);
        if (fence) {
            flushText();
            const closing = fence[1];
            const code = [];
            index += 1;
            while (index < lines.length && !(lines[index].trim().startsWith(closing.charAt(0).repeat(closing.length))
                                              && lines[index].trim().replace(/[`~]/g, "").length === 0)) {
                code.push(lines[index]);
                index += 1;
            }
            parts.push({ kind: "code", language: fence[2] || "", code: code.join("\n") });
            index += 1;
            continue;
        }
        const paths = [];
        let next = index;
        while (next < lines.length && pathOf(lines[next], home)) {
            paths.push(pathOf(lines[next], home));
            next += 1;
        }
        if (paths.length >= 2) {
            flushText();
            parts.push({ kind: "files", paths: paths });
            index = next;
            continue;
        }
        text.push(lines[index]);
        index += 1;
    }
    flushText();
    return parts;
}
