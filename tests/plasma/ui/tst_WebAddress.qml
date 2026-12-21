// SPDX-License-Identifier: MIT
// barInput.js `isWebAddress`: what counts as a web address typed on Home (Enter then opens "Search the web" with it,
// main.qml `openWebSearch`) and what does not: sentences, sums, file names and other words with a dot.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui/barInput.js" as BarInput

TestCase {
    name: "WebAddress"

    function test_addresses_data() {
        return ["github.com", "www.kde.org", "https://example.org/page?q=1", "http://localhost.dev:8080",
                "bbc.co.uk", "en.wikipedia.org/wiki/KDE", "  kde.org  ", "WWW.KDE.ORG", "duck.ai"]
            .map(text => ({tag: text, text}));
    }
    function test_addresses(data) {
        verify(BarInput.isWebAddress(data.text));
    }

    function test_not_addresses_data() {
        return ["", "open github.com", "what is kde.org", "12.5", "3.14*2", "notes.txt", "report.pdf", "script.py",
                "e.g.", "firefox", "www", "node.js", "?github.com", "1.2.3.4.5"]
            .map(text => ({tag: text || "(empty)", text}));
    }
    function test_not_addresses(data) {
        verify(!BarInput.isWebAddress(data.text));
    }
}
