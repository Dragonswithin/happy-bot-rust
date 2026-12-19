//! Places, directions and weather from public services. Port of the KDE reference's
//! `tools/maps.py` and `tools/weather.py`.
//!
//! `find_place` asks Nominatim (OpenStreetMap's place search) and returns each place's full
//! address and a map link. `directions` geocodes both ends, asks the FOSSGIS router that
//! openstreetmap.org uses, and returns distance and time with a route link and a route card
//! (RouteCard.qml). `weather` geocodes the place with Open-Meteo and returns now and the next
//! days in the place's time zone, with a weather card (WeatherCard.qml). Cards are read back
//! from the result text (`route_card`, `weather_card`), so the text format and its reader live
//! together here as in the reference.
//!
//! Only the places asked about are sent. Requests go through `public::get` to each fixed
//! service origin, never following a redirect elsewhere. Map requests carry `USER_AGENT` and
//! are spaced `SPACING` apart (Nominatim's usage policy) by a shared async lock. The tools are
//! not offered, and refuse to run, while Local Only is on (`tools::registry`, `tools::invoke`).
use super::{Fault, Result, Value, public};
use regex::Regex;
use serde_json::json;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use url::Url;

pub(super) const NAMES: &[&str] = &["find_place", "directions", "weather"];
const NOMINATIM: &str = "https://nominatim.openstreetmap.org/search";
const ROUTER: &str = "https://routing.openstreetmap.de";
const OSM_DIRECTIONS: &str = "https://www.openstreetmap.org/directions";
const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";
const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
const USER_AGENT: &str = "HappyBot/1.0 (KDE Plasma desktop assistant)";
const SPACING: Duration = Duration::from_millis(1100);
static LAST: Mutex<Option<Instant>> = Mutex::const_new(None);

/// A tool's text and the card the popup draws under it.
pub(super) struct Placed {
    pub text: String,
    pub card: Option<Value>,
}

fn py(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn with_query(base: &str, pairs: &[(&str, String)]) -> String {
    let mut url = Url::parse(&public::service(base)).expect("fixed service address");
    url.query_pairs_mut().extend_pairs(pairs);
    url.into()
}

async fn map_get(url: &str) -> Result<Value> {
    {
        let mut last = LAST.lock().await;
        if let Some(at) = *last {
            let wait = (at + SPACING).saturating_duration_since(Instant::now());
            tokio::time::sleep(wait).await;
        }
        *last = Some(Instant::now());
    }
    let failed = |e: String| Fault::failed(format!("the map service could not be reached: {e}"));
    let doc = public::get(
        url,
        &[("User-Agent", USER_AGENT), ("Accept-Language", "en")],
        2_000_000,
        15,
        false,
    )
    .await
    .map_err(failed)?;
    serde_json::from_slice(&doc.data).map_err(|e| failed(e.to_string()))
}

async fn places(query: &str, limit: usize) -> Result<Vec<Value>> {
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if query.is_empty() || query.chars().count() > 200 {
        return Err(Fault::failed("a place name or address is required"));
    }
    let url = with_query(
        NOMINATIM,
        &[
            ("q", query),
            ("format", "jsonv2".into()),
            ("limit", limit.to_string()),
        ],
    );
    let truthy = |v: &Value| !matches!(v, Value::Null | Value::Bool(false)) && *v != "" && *v != 0;
    Ok(map_get(&url)
        .await?
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item.is_object() && truthy(&item["lat"]) && truthy(&item["lon"]))
        .cloned()
        .collect())
}

fn map_link(place: &Value) -> String {
    let (lat, lon) = (py(&place["lat"]), py(&place["lon"]));
    format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=16/{lat}/{lon}")
}

async fn find_place(query: &str) -> Result<String> {
    let found = places(query, 5).await?;
    if found.is_empty() {
        return Ok(format!("No place matches '{query}'."));
    }
    Ok(found
        .iter()
        .map(|item| {
            let kind = item.get("type").map_or("place".into(), py);
            format!(
                "- {} ({kind}): {}",
                py(&item["display_name"]),
                map_link(item)
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn duration(seconds: f64) -> String {
    let minutes = ((seconds / 60.0).round_ties_even() as i64).max(1);
    if minutes >= 60 {
        format!("{} h {} min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

async fn directions(args: &Value) -> Result<String> {
    let destination = args["destination"].as_str().unwrap_or_default().trim();
    let start = args["start"].as_str().unwrap_or_default().trim();
    if destination.is_empty() {
        return Err(Fault::failed("'destination' is required"));
    }
    if start.is_empty() {
        return Err(Fault::failed(
            "where from? Ask the user where they are starting (or where they live) and pass it as 'start'",
        ));
    }
    let mode = args["mode"].as_str().unwrap_or("drive").to_lowercase();
    let (profile, engine, verb) = match mode.as_str() {
        "drive" => ("car", "fossgis_osrm_car", "Driving"),
        "walk" => ("foot", "fossgis_osrm_foot", "Walking"),
        "cycle" => ("bike", "fossgis_osrm_bike", "Cycling"),
        _ => return Err(Fault::failed("'mode' must be one of drive, walk, cycle")),
    };
    let mut ends = Vec::new();
    for query in [start, destination] {
        let found = places(query, 1).await?;
        ends.push(found.into_iter().next().ok_or_else(|| {
            Fault::failed(format!(
                "no place called '{query}' was found; add the town or country"
            ))
        })?);
    }
    let (origin, target) = (&ends[0], &ends[1]);
    let coords = |p: &Value| format!("{},{}", py(&p["lon"]), py(&p["lat"]));
    let route = map_get(&format!(
        "{}/routed-{profile}/route/v1/driving/{};{}?overview=false",
        public::service(ROUTER).trim_end_matches('/'),
        coords(origin),
        coords(target)
    ))
    .await?;
    let first = &route["routes"][0];
    let (Some(metres), Some(seconds)) = (first["distance"].as_f64(), first["duration"].as_f64())
    else {
        return Err(Fault::failed(format!(
            "no {mode} route was found from {} to {}",
            py(&origin["display_name"]),
            py(&target["display_name"])
        )));
    };
    if route["code"] != "Ok" {
        return Err(Fault::failed(format!(
            "no {mode} route was found from {} to {}",
            py(&origin["display_name"]),
            py(&target["display_name"])
        )));
    }
    let mut link = Url::parse(OSM_DIRECTIONS).expect("fixed address");
    link.query_pairs_mut()
        .append_pair("engine", engine)
        .append_pair(
            "route",
            &format!(
                "{},{};{},{}",
                py(&origin["lat"]),
                py(&origin["lon"]),
                py(&target["lat"]),
                py(&target["lon"])
            ),
        );
    Ok(format!(
        "{verb} from {} to {}: {:.1} km ({:.1} mi), about {} without traffic.\nRoute: {link}",
        py(&origin["display_name"]),
        py(&target["display_name"]),
        metres / 1000.0,
        metres / 1609.344,
        duration(seconds)
    ))
}

/// The route card for a `directions` result, read back from its text.
pub(super) fn route_card(text: &str) -> Option<Value> {
    static ROUTE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?P<verb>Driving|Walking|Cycling) from (?P<start>.+) to (?P<end>.+): (?P<km>[\d.]+) km \((?P<mi>[\d.]+) mi\), about (?P<time>.+) without traffic\.\nRoute: (?P<url>https://\S+)$",
        )
        .unwrap()
    });
    let m = ROUTE.captures(text.trim())?;
    let mode = match &m["verb"] {
        "Driving" => "drive",
        "Walking" => "walk",
        _ => "cycle",
    };
    let first = |s: &str| s.split(',').next().unwrap_or_default().to_owned();
    Some(
        json!({"kind":"route","mode":mode,"start":first(&m["start"]),"end":first(&m["end"]),
        "km":&m["km"],"miles":&m["mi"],"duration":&m["time"],"url":&m["url"]}),
    )
}

fn condition(code: &Value) -> &'static str {
    let code = code.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64);
    match code {
        Some(0) => "clear",
        Some(1) => "mostly clear",
        Some(2) => "partly cloudy",
        Some(3) => "overcast",
        Some(45) => "fog",
        Some(48) => "freezing fog",
        Some(51) => "light drizzle",
        Some(53) => "drizzle",
        Some(55) => "heavy drizzle",
        Some(56 | 57) => "freezing drizzle",
        Some(61) => "light rain",
        Some(63) => "rain",
        Some(65) => "heavy rain",
        Some(66 | 67) => "freezing rain",
        Some(71) => "light snow",
        Some(73) => "snow",
        Some(75) => "heavy snow",
        Some(77) => "snow grains",
        Some(80) => "light showers",
        Some(81) => "showers",
        Some(82) => "heavy showers",
        Some(85) => "snow showers",
        Some(86) => "heavy snow showers",
        Some(95) => "thunderstorm",
        Some(96 | 99) => "thunderstorm with hail",
        _ => "unknown",
    }
}

async fn weather_get(base: &str, pairs: &[(&str, String)]) -> Result<Value> {
    let failed =
        |e: String| Fault::failed(format!("the weather service could not be reached: {e}"));
    let doc = public::get(
        &with_query(base, pairs),
        &[("User-Agent", "happy-bot")],
        2_000_000,
        10,
        false,
    )
    .await
    .map_err(failed)?;
    serde_json::from_slice(&doc.data).map_err(|e| failed(e.to_string()))
}

async fn weather(args: &Value) -> Result<String> {
    let place = args["place"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if place.is_empty() || place.chars().count() > 100 {
        return Err(Fault::failed("'place' is required: a city or town name"));
    }
    let days = match &args["days"] {
        Value::Null => 3,
        v => v
            .as_i64()
            .filter(|d| (1..=7).contains(d))
            .ok_or_else(|| Fault::failed("'days' must be a whole number from 1 to 7"))?,
    };
    let name = place.split(',').next().unwrap_or_default().to_owned();
    let geo = weather_get(
        GEOCODING,
        &[
            ("name", name),
            ("count", "5".into()),
            ("format", "json".into()),
        ],
    )
    .await?;
    let mut found: Vec<&Value> = geo["results"].as_array().into_iter().flatten().collect();
    if let Some(hint) = place.split(',').nth(1).map(|h| h.trim().to_lowercase())
        && !hint.is_empty()
    {
        let field = |item: &Value, key: &str| item.get(key).map_or(String::new(), py);
        let narrowed: Vec<&Value> = found
            .iter()
            .copied()
            .filter(|item| {
                format!(
                    "{} {} {}",
                    field(item, "country"),
                    field(item, "admin1"),
                    field(item, "country_code")
                )
                .to_lowercase()
                .contains(&hint)
            })
            .collect();
        if !narrowed.is_empty() {
            found = narrowed;
        }
    }
    let Some(spot) = found.first() else {
        return Err(Fault::failed(format!(
            "no place called '{place}' was found; add the country, for example 'Paris, France'"
        )));
    };
    let data = weather_get(
        FORECAST,
        &[
            ("latitude", py(&spot["latitude"])),
            ("longitude", py(&spot["longitude"])),
            ("timezone", "auto".into()),
            ("forecast_days", days.to_string()),
            (
                "current",
                "temperature_2m,apparent_temperature,weather_code,wind_speed_10m".into(),
            ),
            (
                "daily",
                "temperature_2m_max,temperature_2m_min,precipitation_probability_max,weather_code,sunrise,sunset"
                    .into(),
            ),
        ],
    )
    .await?;
    let now = &data["current"];
    let daily = &data["daily"];
    let label = ["name", "admin1", "country"]
        .iter()
        .filter_map(|k| spot[*k].as_str().filter(|s| !s.is_empty()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = vec![format!(
        "{label}: now {}°C (feels {}°C), {}, wind {} km/h",
        py(&now["temperature_2m"]),
        py(&now["apparent_temperature"]),
        condition(&now["weather_code"]),
        py(&now["wind_speed_10m"])
    )];
    for (index, day) in daily["time"].as_array().into_iter().flatten().enumerate() {
        let value = |key: &str| daily[key].get(index).map_or("?".into(), py);
        let tail = |key: &str| {
            let v = value(key);
            let chars: Vec<char> = v.chars().collect();
            chars[chars.len().saturating_sub(5)..]
                .iter()
                .collect::<String>()
        };
        lines.push(format!(
            "{}: {}–{}°C, {}, rain {}%, sunrise {}, sunset {}",
            py(day),
            value("temperature_2m_min"),
            value("temperature_2m_max"),
            condition(&daily["weather_code"][index]),
            value("precipitation_probability_max"),
            tail("sunrise"),
            tail("sunset")
        ));
    }
    Ok(format!("{}\n(Open-Meteo)", lines.join("\n")))
}

/// The weather card for `weather`'s text, or None if the text is not in its format.
pub(super) fn weather_card(text: &str) -> Option<Value> {
    static NOW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?P<place>.+): now (?P<temperature>-?[\d.]+)°C \(feels (?P<feels>-?[\d.]+)°C\), (?P<conditions>[^,]+), wind (?P<wind>[\d.]+) km/h$").unwrap()
    });
    static DAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?P<date>\d{4}-\d{2}-\d{2}): (?P<low>-?[\d.]+)–(?P<high>-?[\d.]+)°C, (?P<conditions>[^,]+), rain (?P<rain>[\d?]+)%, sunrise (?P<sunrise>[\d:?]+), sunset (?P<sunset>[\d:?]+)$").unwrap()
    });
    let mut lines = text.lines();
    let now = NOW.captures(lines.next()?)?;
    let days: Vec<Value> = lines
        .filter_map(|l| DAY.captures(l))
        .map(|d| {
            json!({"date":&d["date"],"low":&d["low"],"high":&d["high"],"conditions":&d["conditions"],
                "rain":&d["rain"],"sunrise":&d["sunrise"],"sunset":&d["sunset"]})
        })
        .collect();
    Some(
        json!({"kind":"weather","place":&now["place"],"now":{"temperature":&now["temperature"],
        "feels":&now["feels"],"conditions":&now["conditions"],"wind":&now["wind"]},"days":days}),
    )
}

pub(super) async fn run(name: &str, args: &Value) -> Result<Placed> {
    let (text, card): (String, fn(&str) -> Option<Value>) = match name {
        "find_place" => (
            find_place(args["query"].as_str().unwrap_or_default()).await?,
            |_| None,
        ),
        "directions" => (directions(args).await?, route_card),
        "weather" => (weather(args).await?, weather_card),
        _ => return Err(Fault::invalid("That tool is unavailable.")),
    };
    let card = card(&text);
    Ok(Placed { text, card })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_read_back_the_text() {
        let text = "Paris, Île-de-France, France: now 5.3°C (feels 2.0°C), overcast, wind 11.2 km/h\n\
                    2026-12-18: 1.5–6.0°C, light rain, rain 80%, sunrise 08:40, sunset 16:56\n(Open-Meteo)";
        let card = weather_card(text).unwrap();
        assert_eq!(card["place"], "Paris, Île-de-France, France");
        assert_eq!(card["now"]["conditions"], "overcast");
        assert_eq!(card["days"][0]["rain"], "80");
        let route = "Walking from Town Hall, Berlin to Zoo, Berlin: 2.5 km (1.6 mi), about 31 min without \
                     traffic.\nRoute: https://www.openstreetmap.org/directions?engine=x";
        let card = route_card(route).unwrap();
        assert_eq!(card["mode"], "walk");
        assert_eq!(card["start"], "Town Hall");
        assert_eq!(duration(90.0), "2 min");
        assert_eq!(duration(150.0), "2 min");
        assert_eq!(duration(3.0 * 3600.0 + 61.0), "3 h 1 min");
        assert_eq!(condition(&json!(3.0)), "overcast");
        assert_eq!(py(&json!(null)), "None");
    }
}
