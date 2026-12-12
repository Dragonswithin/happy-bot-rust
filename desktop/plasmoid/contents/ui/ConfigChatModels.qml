// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ConfigPage {
    property alias client: store.client
    ColumnLayout {
        readonly property var controlAppearance: store.settings?.ui
        spacing: Kirigami.Units.largeSpacing
        DaemonSettings {
            id: store
            objectName: "chatModelStore"
            Layout.fillWidth: true
        }
        SetupModels {
            Layout.fillWidth: true
            visible: store.ready
            page: store
            function loadOptions(refresh) {
                store.client.request(refresh ? "POST" : "GET", refresh ? "/setup/options/refresh" : "/setup/options",
                    refresh ? {force:true} : null, data => { options = data; }, data => store.report(data?.error || Messages.i18n("Could not read local suggestions."), true))
            }
            Component.onCompleted: loadOptions(false)
            onOptionsStale: loadOptions(false)
            onRefreshCatalog: loadOptions(true)
        }
    }
}
