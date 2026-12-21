// Read health and settings from the isolated Rust daemon through the packaged
// DaemonClient (its bridge authenticates), at the address tests/plasma/smoke.sh
// publishes as SessionAddress.
import QtQuick
import QtTest
import "../rust/ui" as HappyBot

TestCase {
    name: "RustDaemonReads"
    HappyBot.DaemonClient { id: client; configuredUrl: SessionAddress.url }
    property var result
    function read(path) {
        result = null;
        client.request("GET", path, null, data => result = data, problem => result = problem);
        tryVerify(() => result !== null);
        verify(result.ok !== false, JSON.stringify(result));
        return result;
    }
    function test_widget_reads() {
        compare(read("/health").schema, "happy_bot_daemon.v1");
        const data = read("/settings");
        compare(data.settings.history_days, 30);
        verify(Array.isArray(data.ranked_models));
        verify(data.effective_folders.Documents.length > 0);
    }
}
