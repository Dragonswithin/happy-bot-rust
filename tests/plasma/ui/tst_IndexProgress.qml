// SPDX-License-Identifier: MIT
// IndexProgress.qml, the document index's progress and recovery under Search my documents: N of M with the
// time left and the document being read while indexing; after a failure the reason, Retry and Start over,
// and when Happy Bot will retry by itself; documents left out are named.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 500
    function i18n(text, a, b) {
        return String(text).replace("%1", a === undefined ? "%1" : a).replace("%2", b === undefined ? "%2" : b);
    }

    HappyBot.IndexProgress { id: progress; width: parent.width; info: ({phase: "idle"}) }
    SignalSpy { id: retried; target: progress; signalName: "retry" }
    SignalSpy { id: restarted; target: progress; signalName: "startOver" }

    TestCase {
        name: "IndexProgress"
        when: windowShown

        function test_progress_while_indexing() {
            progress.info = {phase: "indexing", indexed: 1200, total: null, current: "/home/user/report.pdf", attempt: 1};
            verify(findChild(progress, "indexProgressBar").indeterminate);  // not counted yet
            verify(findChild(progress, "indexProgressCount").text.indexOf("so far") >= 0);
            progress.info = {phase: "indexing", indexed: 1200, total: 4800, eta_seconds: 7800, current: "/home/user/report.pdf", attempt: 1};
            const bar = findChild(progress, "indexProgressBar");
            verify(!bar.indeterminate);
            compare(bar.value, 1200);
            compare(bar.to, 4800);
            const count = findChild(progress, "indexProgressCount").text;
            verify(count.indexOf("4,800") >= 0 || count.indexOf("4800") >= 0, count);
            verify(count.indexOf("2 h 10 min") >= 0, count);
            verify(findChild(progress, "indexProgressCurrent").text.indexOf("report.pdf") >= 0);
            verify(!findChild(progress, "indexFailed").visible);
        }

        function test_a_failure_offers_retry_and_start_over() {
            progress.info = {phase: "failed", message: "Indexing stopped before the document was saved.", retry_in_minutes: 10,
                             problems: ["/home/user/broken.pdf"]};
            const failed = findChild(progress, "indexFailed");
            verify(failed.visible);
            verify(failed.text.indexOf("Retry continues") >= 0 && failed.text.indexOf("10 minutes") >= 0);
            mouseClick(findChild(progress, "retryIndexing"));
            compare(retried.count, 1);
            mouseClick(findChild(progress, "startIndexOver"));
            compare(restarted.count, 1);
            verify(findChild(progress, "indexProblems").text.indexOf("broken.pdf") >= 0);
            verify(!findChild(progress, "indexProgressBar").visible);
        }
    }
}
