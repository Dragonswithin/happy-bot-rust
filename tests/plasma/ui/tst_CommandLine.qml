// SPDX-License-Identifier: MIT
// commandLine.js: the one line a tool server is started with, taken apart and put together again. On
// Linux it follows the shell's rules. On Windows a backslash separates folders, so it must survive.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui/commandLine.js" as CommandLine

TestCase {
    name: "CommandLine"

    function test_split_data() {
        return [
            {tag: "words", line: "  npx -y\tsome-server ", linux: ["npx", "-y", "some-server"], windows: ["npx", "-y", "some-server"]},
            {tag: "quotes", line: "a 'b c' \"d e\" ''", linux: ["a", "b c", "d e", ""], windows: ["a", "b c", "d e", ""]},
            {tag: "path", line: "C:\\Tools\\notes.exe", linux: ["C:Toolsnotes.exe"], windows: ["C:\\Tools\\notes.exe"]},
            {tag: "quoted path", line: "\"C:\\My Tools\\notes.exe\" --all", linux: ["C:\\My Tools\\notes.exe", "--all"], windows: ["C:\\My Tools\\notes.exe", "--all"]},
            {tag: "double backslash", line: "\"a\\\\b\"", linux: ["a\\b"], windows: ["a\\\\b"]},
            {tag: "escaped quote", line: "\"say \\\"hi\\\"\"", linux: ["say \"hi\""], windows: ["say \"hi\""]},
            {tag: "escaped space", line: "My\\ Files", linux: ["My Files"], windows: ["My\\", "Files"]},
            {tag: "last backslash", line: "C:\\", linux: ["C:\\"], windows: ["C:\\"]},
        ];
    }
    function test_split(data) {
        compare(CommandLine.split(data.line, false), data.linux);
        compare(CommandLine.split(data.line), data.linux);
        compare(CommandLine.split(data.line, true), data.windows);
    }

    function test_a_joined_line_gives_back_the_same_words() {
        const words = ["C:\\Program Files\\x.exe", "C:\\x\\", "a'b", "say \"hi\"", "", "\\'", "\\\\", "$HOME", "ü"];
        for (const windows of [false, true]) {
            compare(CommandLine.split(CommandLine.join(words[0], words.slice(1), windows), windows), words);
        }
        compare(CommandLine.join("C:\\Tools\\notes.exe", ["--all"], true), "C:\\Tools\\notes.exe --all");
    }
}
