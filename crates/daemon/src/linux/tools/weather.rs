//! Weather station lookup for the Plasma Weather Report widget
//! (`org.kde.plasma.weather`), used by the widget tools.
//!
//! The widget shows one station, a provider plus that provider's source
//! `<provider>|weather|<station name>[|<station id>]`. `stations` runs the
//! bundled `weather_stations.qml` with Qt's `qml` program offscreen (at most
//! 30 seconds) from a private temporary directory; it asks Plasma's own weather
//! engine, which sends only the town name to its providers. `best` picks a
//! station automatically only when its name starts with the town asked for,
//! preferring one that also names the state or country, then national services
//! (`PREFERENCE`). With Local Only on, or when nothing clearly fits, nothing is
//! looked up or chosen and the widget's settings open for the user. A chosen
//! station is written to the widget and its provider read back.
use super::super::{api::Result, process};
use super::widgets::{open_settings, read_settings, write_settings};
use super::windows::{failure, text};
use happy_bot_platform as platform;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const WEATHER_GROUP: &str = "WeatherStation";
const PREFERENCE: &[&str] = &["noaa", "envcan", "dwd", "bbcukmet", "wettercom"];
const STATIONS_QML: &str = include_str!("weather_stations.qml");
/// Stations from one lookup's answers, `{"provider","name","source"}`, in preference order.
fn parse(answers: &Map<String, Value>) -> Vec<Value> {
    let mut providers: Vec<&String> = answers.keys().collect();
    providers.sort_by_key(|p| {
        PREFERENCE
            .iter()
            .position(|x| x == p)
            .unwrap_or(PREFERENCE.len())
    });
    let mut out = vec![];
    for provider in providers {
        let raw = text(&answers[provider]);
        let parts: Vec<&str> = raw.split('|').collect();
        if parts.len() < 5 || parts[1] != "valid" {
            continue;
        }
        let fields = &parts[3..];
        let mut i = 0;
        while i + 1 < fields.len() {
            if fields[i] != "place" {
                i += 1;
                continue;
            }
            let name = fields[i + 1].trim();
            let extra = if i + 3 < fields.len() && fields[i + 2] == "extra" {
                fields[i + 3]
            } else {
                ""
            };
            if !name.is_empty() {
                let mut source = vec![provider.as_str(), "weather", name];
                if !extra.is_empty() {
                    source.push(extra);
                }
                out.push(json!({"provider": provider, "name": name, "source": source.join("|")}));
            }
            i += if extra.is_empty() { 2 } else { 4 };
        }
    }
    out
}
fn town(t: &str) -> String {
    t.split(',')
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn best(place: &str, stations: &[Value]) -> Option<Value> {
    let wanted = town(place);
    let words = |s: &str| -> Vec<String> {
        s.split(',')
            .skip(1)
            .flat_map(|p| {
                p.to_lowercase()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let hints = words(place);
    let matches: Vec<&Value> = stations
        .iter()
        .filter(|s| !wanted.is_empty() && town(&text(&s["name"])) == wanted)
        .collect();
    let named = matches
        .iter()
        .find(|s| words(&text(&s["name"])).iter().any(|w| hints.contains(w)));
    named.or(matches.first()).map(|s| (*s).clone())
}
async fn stations(place: &str) -> Vec<Value> {
    let Some(program) = ["/usr/lib/qt6/bin/qml", "qml6", "qml"]
        .iter()
        .find_map(|p| {
            if p.starts_with('/') {
                std::path::Path::new(p).is_file().then(|| PathBuf::from(p))
            } else {
                platform::files::program(p)
            }
        })
    else {
        return vec![];
    };
    let townname = place
        .split(',')
        .next()
        .unwrap_or_default()
        .replace('|', " ")
        .trim()
        .to_owned();
    if townname.is_empty() {
        return vec![];
    }
    let Ok(dir) = tempfile::tempdir() else {
        return vec![];
    };
    let script = dir.path().join("weather_stations.qml");
    if std::fs::write(&script, STATIONS_QML).is_err() {
        return vec![];
    }
    let mut cmd = tokio::process::Command::new(program);
    cmd.arg(&script)
        .arg("--")
        .arg(&townname)
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_FORCE_STDERR_LOGGING", "1");
    let Ok(out) = process::run(&mut cmd, &[], 1024 * 1024, 30).await else {
        return vec![];
    };
    let all = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    for line in all.lines() {
        if let Some(at) = line.find("STATIONS ") {
            let found: Value = serde_json::from_str(&line[at + 9..]).unwrap_or_default();
            return found["answers"].as_object().map(parse).unwrap_or_default();
        }
    }
    vec![]
}
pub(super) async fn place(id: i64, place: &str, local_only: bool) -> Result<String> {
    if local_only {
        open_settings(id).await?;
        return Ok("The \"local only\" setting is on, so no weather service was asked about the place; its settings are open for the user to choose a location.".into());
    }
    let found = stations(place).await;
    let Some(station) = best(place, &found) else {
        open_settings(id).await?;
        let names = found
            .iter()
            .take(5)
            .map(|s| text(&s["name"]))
            .collect::<Vec<_>>()
            .join("; ");
        return Ok(format!(
            "No weather station clearly matches '{place}'{}; its settings are open for the user to choose a location.",
            if names.is_empty() {
                String::new()
            } else {
                format!(" (found: {names})")
            }
        ));
    };
    let g = WEATHER_GROUP;
    let mut settings = Map::new();
    settings.insert(format!("{g}/provider"), station["provider"].clone());
    settings.insert(format!("{g}/placeInfo"), station["source"].clone());
    settings.insert(format!("{g}/placeDisplayName"), station["name"].clone());
    settings.insert(format!("{g}/source"), json!(""));
    write_settings(id, &settings).await?;
    let key = format!("{g}/provider");
    if read_settings(id, &[&key]).await?[&key] != station["provider"] {
        return Err(failure("Plasma did not keep the weather station"));
    }
    Ok(format!(
        "Its location is {} ({}).",
        text(&station["name"]),
        text(&station["provider"])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stations_are_parsed_and_chosen_like_the_reference() {
        let answers = json!({"bbcukmet":"bbcukmet|valid|multiple|place|Portland, ME, US|extra|123|place|Portland, OR, US|extra|456","noaa":"noaa|valid|single|place|Portland, OR"});
        let found = parse(answers.as_object().unwrap());
        assert_eq!(found[0]["source"], "noaa|weather|Portland, OR");
        assert_eq!(found[1]["source"], "bbcukmet|weather|Portland, ME, US|123");
        assert_eq!(
            best("Portland, ME", &found).unwrap()["name"],
            "Portland, ME, US"
        );
    }
}
