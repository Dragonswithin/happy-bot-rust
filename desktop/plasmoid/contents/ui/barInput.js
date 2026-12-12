/*
    SPDX-License-Identifier: MIT
*/

/**
 * Optional prefixes in the search bar, for people who want to say what kind
 * of request they mean. They are never required: plain text goes to the
 * assistant on Enter, which decides what to do.
 *
 * - `?text`: on Enter, asks the assistant to answer from the web.
 * - `>text`: on Enter, asks the assistant to run `text` as a shell command
 *   (it still goes through the same approval rules).
 *
 * `parse(text)` returns `{mode, text}` with mode "all", "web" or "command" and the text without the prefix; `request(parsed)` is
 * the message sent to the assistant for it.
 *
 * `isWebAddress(text)` says whether the text is plainly a web address ("github.com", "www.kde.org",
 * "https://example.org/page"): one word with http(s)://, a leading "www." or a known web ending (`WEB_ENDINGS`,
 * so "notes.txt" and "12.5" are not). Enter on Home opens "Search the web" with it rather than asking the
 * assistant (main.qml `handleAccepted`, the maintainer, 2026-12-01).
 */
.pragma library

function parse(text) {
    const value = String(text || "").trim();
    const modes = { "?": "web", ">": "command" };
    const mode = modes[value.charAt(0)];
    if (mode && value.length > 1) {
        return { mode: mode, text: value.substring(1).trim() };
    }
    return { mode: "all", text: value };
}

// Endings that make a bare "name.ending" a web address; file types ("txt", "pdf", "py") are left out on purpose.
const WEB_ENDINGS = ["com", "org", "net", "edu", "gov", "mil", "int", "io", "dev", "app", "ai", "co", "me", "tv", "gg",
    "info", "biz", "xyz", "online", "site", "store", "shop", "blog", "page", "wiki", "news", "tech", "cloud", "social",
    "uk", "us", "ca", "au", "nz", "de", "fr", "es", "it", "nl", "be", "ch", "at", "se", "no", "dk", "fi", "pl", "cz",
    "ie", "pt", "gr", "ru", "ua", "jp", "cn", "kr", "in", "br", "mx", "ar", "za", "eu", "fm", "ly", "to", "cc", "ws"];

function isWebAddress(text) {
    const value = String(text || "").trim();
    if (!value || /\s/.test(value)) return false;
    if (/^https?:\/\/[^\s/]+\.[^\s]+/i.test(value)) return true;
    const host = value.replace(/^www\./i, "").split(/[/?#:]/)[0];
    const labels = host.split(".");
    if (labels.length < 2 || labels.some(label => !/^[a-z0-9-]+$/i.test(label))) return false;
    if (/^www\./i.test(value)) return true;
    return WEB_ENDINGS.indexOf(labels[labels.length - 1].toLowerCase()) >= 0 && /[a-z]/i.test(labels[0]);
}

function request(parsed) {
    if (parsed.mode === "web") {
        return "Search the web and answer, with links: " + parsed.text;
    }
    if (parsed.mode === "command") {
        return "Run this shell command and show me its output: " + parsed.text;
    }
    return parsed.text;
}
