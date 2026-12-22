// SPDX-License-Identifier: MIT
// Finds KDE weather stations for a place name, for crates/daemon/src/session/tools/widgets.rs (ported from Happy Bot KDE). Run as
// `qml weather_stations.qml -- <place>` (offscreen): it asks Plasma's weather service (the "weather"
// Plasma5Support engine, the one the Weather Report widget uses) for its providers ("ions") and, at the same
// time, has each known provider (`providerIds`) validate the place ("<ion>|validate|<place>"); it prints one
// JSON line, {"providers": {ion: name}, "answers": {ion: "<ion>|valid|single|place|<name>|extra|<id>|..."}},
// and quits once every provider answered, 6 seconds after the last answer (a provider that does not know the
// place may never answer), or after 20 seconds. The place is the only thing sent, to those providers. All
// lookups are connected at the start: connecting more sources later cancelled the slower providers' lookups
// (tested 2026-11-29: BBC and DWD never answered).
import QtQuick
import org.kde.plasma.plasma5support as P5

Item {
    id: lookup
    readonly property string place: {
        const args = Qt.application.arguments;
        const at = args.indexOf("--");
        return (at >= 0 ? args.slice(at + 1).join(" ") : "").replace(/\|/g, " ").trim();
    }
    readonly property var providerIds: ["noaa", "envcan", "dwd", "bbcukmet", "wettercom"]  // widgets.rs PREFERENCE
    property var providers: ({})
    property var answers: ({})

    function finish() {
        console.warn("STATIONS " + JSON.stringify({providers: providers, answers: answers}));
        Qt.quit();
    }

    P5.DataSource {
        engine: "weather"
        connectedSources: lookup.place ? ["ions"].concat(lookup.providerIds.map(ion => ion + "|validate|" + lookup.place)) : ["ions"]
        onNewData: (source, data) => {
            if (source === "ions") {
                const found = {};
                for (const key in data) {
                    const parts = String(data[key]).split("|");
                    if (parts.length === 2) found[parts[1]] = parts[0];
                }
                lookup.providers = found;
                if (!lookup.place || !Object.keys(found).length) lookup.finish();
            } else if (data.validate !== undefined) {
                const next = Object.assign({}, lookup.answers);
                next[source.split("|")[0]] = String(data.validate);
                lookup.answers = next;
                if (Object.keys(lookup.providers).length && Object.keys(next).length >= Object.keys(lookup.providers).length)
                    lookup.finish();
                else settle.restart();
            }
        }
    }
    Timer { id: settle; interval: 6000; onTriggered: lookup.finish() }
    Timer { interval: 20000; running: true; onTriggered: lookup.finish() }
}
