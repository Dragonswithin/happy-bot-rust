/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import "messages.js" as Messages

/**
 * "Fix selected text": the text the shortcut noted, the AI's rewrite of it, and putting the rewrite
 * back over the selection, for AssistantSession.qml (`selectionFix`), shown by SelectionFixCard.qml.
 *
 * `start` reads the selection the daemon noted (`GET /selection`; `start(true)` has it read the selection
 * now, `?fresh=1`, for Home's "Fix selected text" button) into `fixing` (`{text, window, app,
 * title, terminal}`; `{loading: true}` until it arrives, `{text: ""}` with `problem` when it cannot be
 * read). `rewrite(style, instruction)` asks for a rewrite (`POST /selection/rewrite`: `style` "fix",
 * "shorter", "translate" or "explain", or the user's own `instruction`) into `result`, with `replaces`
 * (whether it can replace the selection), `model` (which AI wrote it), `busy` and `problem`. `replace`
 * emits `replaceStarted` (main.qml hides Happy Bot so the application is active again) and asks the
 * daemon to paste `result` over the selection (`POST /selection/replace`); when that fails `fixing` is
 * kept, `problem` says why and `replaceFailed` lets main.qml show Happy Bot again. `stop` ends it all.
 *
 * Each `start` and `stop` moves `sequence` on, so an answer to an earlier request is ignored. `client`
 * is anything with `request(method, path, body, ok, fail)` (AssistantSession.qml).
 */
QtObject {
    id: fix

    required property var client
    // null when not fixing (see above).
    property var fixing: null
    property string result: ""
    property bool replaces: false
    property string model: ""
    property bool busy: false
    property string problem: ""
    property bool replacing: false
    property int sequence: 0

    signal replaceStarted()
    signal replaceFailed()

    /** Reads the selected text the "Fix selected text" shortcut noted (`/selection`) into `fixing`. */
    function start(fresh) {
        fix.sequence += 1;
        const sequence = fix.sequence;
        fix.fixing = { loading: true, text: "" };
        fix.result = "";
        fix.problem = "";
        fix.busy = false;
        fix.client.request("GET", "/selection" + (fresh ? "?fresh=1" : ""), null, function(data) {
            if (sequence === fix.sequence) {
                fix.fixing = data;
            }
        }, function(data) {
            if (sequence === fix.sequence) {
                fix.fixing = { text: "" };
                fix.problem = data.error || Messages.i18n("The selected text could not be read.");
            }
        });
    }

    /** Asks an AI to rewrite the noted text: `style` is "fix", "shorter", "translate" or "explain", or
     *  `instruction` is what the user typed. */
    function rewrite(style, instruction) {
        if (!fix.fixing || !fix.fixing.text || fix.busy) {
            return;
        }
        const sequence = fix.sequence;
        fix.busy = true;
        fix.problem = "";
        fix.client.request("POST", "/selection/rewrite", { text: fix.fixing.text, style: style || "",
                                                instruction: instruction || "" }, function(data) {
            if (sequence === fix.sequence) {
                fix.busy = false;
                fix.result = data.text || "";
                fix.replaces = data.replaces === true;
                fix.model = data.model || "";
                fix.problem = data.warning || "";
            }
        }, function(data) {
            if (sequence === fix.sequence) {
                fix.busy = false;
                fix.problem = data.error || Messages.i18n("No AI could do it.");
            }
        });
    }

    /** Pastes `result` over the selection in its application (see the header). */
    function replace() {
        if (!fix.fixing || !fix.result || fix.replacing) {
            return;
        }
        const sequence = fix.sequence;
        fix.replacing = true;
        fix.problem = "";
        fix.replaceStarted();
        fix.client.request("POST", "/selection/replace", { window: fix.fixing.window || "", text: fix.result },
            function(data) {
                fix.replacing = false;
                if (sequence === fix.sequence) {
                    fix.stop();
                }
            }, function(data) {
                fix.replacing = false;
                if (sequence === fix.sequence) {
                    fix.problem = data.error || Messages.i18n("The text could not be put back.");
                    fix.replaceFailed();
                }
            });
    }

    function stop() {
        fix.sequence += 1;
        fix.fixing = null;
        fix.result = "";
        fix.replaces = false;
        fix.model = "";
        fix.busy = false;
        fix.problem = "";
    }
}
