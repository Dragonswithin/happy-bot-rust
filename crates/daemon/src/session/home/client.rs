//! A small REST client for the user's Home Assistant, and finding its
//! devices by the user's words (reference `home_assistant.py`).
//!
//! `Client` sends the long-lived access token as a bearer credential to the
//! one configured origin only: `network::client` never follows redirects or
//! uses a proxy. `check` proves the address and token (`/api/`,
//! `/api/config`), `entities` reads every state and each entity's area in one
//! template request, and `call` runs a service. Every request has
//! `TIMEOUT`; failures are `Fault`s with a plain reason (a 401 says the token
//! was not accepted). Answers are bounded to `LIMIT` bytes.
//!
//! `find` turns "living room lights" or "upstairs temperature" into entities
//! by area, name and id, where a word naming a kind of device keeps only that
//! kind. `is_security` marks locks, alarm panels and garage doors, gates and
//! doors, which always need approval.
use super::super::{
    api::{Fault, Result},
    network,
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{sync::LazyLock, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(15);
const LIMIT: usize = 16 * 1024 * 1024;
const SECURITY_DOMAINS: [&str; 2] = ["lock", "alarm_control_panel"];
const SECURITY_CLASSES: [&str; 3] = ["garage", "gate", "door"];
pub(super) const KIND_WORDS: &[(&str, &[&str])] = &[
    ("light", &["light", "lights", "lamp", "lamps"]),
    (
        "switch",
        &["switches", "plug", "plugs", "outlet", "outlets"],
    ),
    ("fan", &["fan", "fans"]),
    (
        "climate",
        &[
            "thermostat",
            "heating",
            "heater",
            "ac",
            "air conditioning",
            "climate",
        ],
    ),
    (
        "cover",
        &[
            "blind", "blinds", "shade", "shades", "curtain", "curtains", "garage", "cover",
        ],
    ),
    ("lock", &["lock", "locks", "door lock"]),
    ("scene", &["scene", "scenes"]),
    ("media_player", &["tv", "speaker", "player"]),
    ("sensor", &["temperature", "humidity", "sensor", "sensors"]),
];
const FILLER: [&str; 20] = [
    "the", "a", "an", "my", "in", "on", "of", "all", "turn", "off", "switch", "set", "to", "is",
    "what", "whats", "how", "warm", "hot", "cold",
];

#[derive(Clone, Debug)]
pub(super) struct Entity {
    pub id: String,
    pub name: String,
    pub area: String,
    pub state: String,
    pub attributes: Map<String, Value>,
}
impl Entity {
    pub fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }
}

pub(super) struct Client {
    url: String,
    token: String,
}
impl Client {
    pub fn new(url: &str, token: &str) -> Self {
        Self {
            url: url.trim_end_matches('/').into(),
            token: token.into(),
        }
    }
    async fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Vec<u8>> {
        let address = network::endpoint(&format!("{}{path}", self.url))?;
        let client = network::client(&address, TIMEOUT)?;
        let mut request = if method == "POST" {
            client.post(address)
        } else {
            client.get(address)
        };
        request = request
            .bearer_auth(&self.token)
            .header("User-Agent", "Happy Bot");
        if let Some(body) = body {
            request = request.json(body);
        }
        let unanswered = || {
            Fault::new(
                "unavailable",
                format!("Home Assistant at {} did not answer.", self.url),
            )
        };
        let response = request.send().await.map_err(|_| unanswered())?;
        let status = response.status();
        if status.as_u16() == 401 {
            return Err(Fault::new(
                "denied",
                "Home Assistant did not accept the access token.",
            ));
        }
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            let detail: String = detail.chars().take(200).collect();
            return Err(Fault::failed(format!(
                "Home Assistant answered {} for {path}: {detail}",
                status.as_u16()
            )));
        }
        network::read(response, LIMIT)
            .await
            .map_err(|_| unanswered())
    }
    async fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Result {
        let bytes = self.request(method, path, body).await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| Fault::failed("Home Assistant's answer could not be read."))
    }
    /// `{"name","version"}` after proving the address and token work.
    pub async fn check(&self) -> Result {
        self.json("GET", "/api/", None).await?;
        let config = self.json("GET", "/api/config", None).await?;
        let name = config["location_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Home");
        Ok(json!({"name":name,"version":config["version"].as_str().unwrap_or_default()}))
    }
    pub async fn entities(&self) -> Result<Vec<Entity>> {
        let states = self.json("GET", "/api/states", None).await?;
        let template = "{% for s in states %}{{ s.entity_id }}\t{{ area_name(s.entity_id) or '' }}\n{% endfor %}";
        let mut areas = std::collections::HashMap::new();
        // An older Home Assistant without area_name: names alone still match.
        if let Ok(text) = self
            .request("POST", "/api/template", Some(&json!({"template":template})))
            .await
        {
            for line in String::from_utf8_lossy(&text).lines() {
                let (id, area) = line.split_once('\t').unwrap_or((line, ""));
                areas.insert(id.trim().to_owned(), area.trim().to_owned());
            }
        }
        Ok(states
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let id = item["entity_id"].as_str().filter(|s| !s.is_empty())?;
                let attributes = item["attributes"].as_object().cloned().unwrap_or_default();
                Some(Entity {
                    id: id.into(),
                    name: attributes
                        .get("friendly_name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id)
                        .into(),
                    area: areas.get(id).cloned().unwrap_or_default(),
                    state: match &item["state"] {
                        Value::String(s) => s.clone(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    },
                    attributes,
                })
            })
            .collect())
    }
    pub async fn call(&self, domain: &str, service: &str, data: &Value) -> Result {
        self.json(
            "POST",
            &format!("/api/services/{domain}/{service}"),
            Some(data),
        )
        .await
    }
}

fn words(text: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z0-9_]+").unwrap());
    let lower = text.to_lowercase().replace('\'', "");
    WORD.find_iter(&lower)
        .map(|m| m.as_str().to_owned())
        .filter(|w| !FILLER.contains(&w.as_str()))
        .collect()
}
fn names_word(text: &str, name: &str) -> bool {
    Regex::new(&format!(r"\b{}\b", regex::escape(name))).is_ok_and(|r| r.is_match(text))
}
/// The entities `words` names; an exact entity id wins.
pub(super) fn find(entities: &[Entity], text: &str) -> Vec<Entity> {
    let text = text.trim().to_lowercase();
    let exact: Vec<_> = entities.iter().filter(|e| e.id == text).cloned().collect();
    if !exact.is_empty() {
        return exact;
    }
    let kinds: Vec<&str> = KIND_WORDS
        .iter()
        .filter(|(_, names)| names.iter().any(|n| names_word(&text, n)))
        .map(|(domain, _)| *domain)
        .collect();
    let named: Vec<String> = words(&text)
        .into_iter()
        .filter(|w| !KIND_WORDS.iter().any(|(_, n)| n.contains(&w.as_str())))
        .collect();
    let mut found: Vec<Entity> = entities
        .iter()
        .filter(|e| {
            let hay = format!("{} {} {}", e.area, e.name, e.id.replace('_', " ")).to_lowercase();
            if !kinds.is_empty()
                && !kinds.contains(&e.domain())
                && !(kinds.contains(&"sensor") && matches!(e.domain(), "sensor" | "climate"))
            {
                return false;
            }
            named.iter().all(|w| hay.contains(w.as_str()))
                && (!named.is_empty() || !kinds.is_empty())
        })
        .cloned()
        .collect();
    if text.contains("temperature") {
        let temperature: Vec<_> = found
            .iter()
            .filter(|e| {
                e.attributes.get("device_class") == Some(&json!("temperature"))
                    || e.domain() == "climate"
            })
            .cloned()
            .collect();
        if !temperature.is_empty() {
            found = temperature
        }
    }
    found
}
pub(super) fn is_security(e: &Entity) -> bool {
    SECURITY_DOMAINS.contains(&e.domain())
        || e.domain() == "cover"
            && e.attributes
                .get("device_class")
                .and_then(Value::as_str)
                .is_some_and(|c| SECURITY_CLASSES.contains(&c))
}
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
/// One line: name, id and area, state with its unit, useful attributes.
pub(super) fn describe(e: &Entity) -> String {
    let unit = e
        .attributes
        .get("unit_of_measurement")
        .map(plain)
        .unwrap_or_default();
    let area = if e.area.is_empty() {
        String::new()
    } else {
        format!(", {}", e.area)
    };
    let unit = if unit.is_empty() {
        unit
    } else {
        format!(" {unit}")
    };
    let mut parts = vec![format!("{} ({}{area}): {}{unit}", e.name, e.id, e.state)];
    if e.domain() == "light"
        && let Some(b) = e.attributes.get("brightness").and_then(Value::as_f64)
    {
        parts.push(format!(
            "brightness {}%",
            (b * 100.0 / 255.0).round() as i64
        ));
    }
    if e.domain() == "climate" {
        for (key, label) in [
            ("current_temperature", "now"),
            ("temperature", "set to"),
            ("hvac_action", ""),
        ] {
            if let Some(v) = e.attributes.get(key).filter(|v| !v.is_null()) {
                parts.push(format!("{label} {}", plain(v)).trim().to_owned());
            }
        }
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entity(id: &str, name: &str, area: &str, attrs: Value) -> Entity {
        Entity {
            id: id.into(),
            name: name.into(),
            area: area.into(),
            state: "on".into(),
            attributes: attrs.as_object().cloned().unwrap_or_default(),
        }
    }
    #[test]
    fn finds_by_area_name_and_kind() {
        let all = vec![
            entity(
                "light.ceiling",
                "Ceiling",
                "Living Room",
                json!({"brightness":128}),
            ),
            entity("switch.living_fan", "Fan plug", "Living Room", json!({})),
            entity(
                "sensor.up_temp",
                "Upstairs",
                "Upstairs",
                json!({"device_class":"temperature","unit_of_measurement":"°C"}),
            ),
            entity(
                "sensor.up_hum",
                "Upstairs humidity",
                "Upstairs",
                json!({"device_class":"humidity"}),
            ),
            entity("lock.front", "Front door", "Hall", json!({})),
            entity(
                "cover.garage",
                "Garage",
                "",
                json!({"device_class":"garage"}),
            ),
        ];
        let lights = find(&all, "living room lights");
        assert_eq!(lights.len(), 1);
        assert_eq!(lights[0].id, "light.ceiling");
        assert_eq!(find(&all, "upstairs temperature")[0].id, "sensor.up_temp");
        assert_eq!(find(&all, "lock.front")[0].name, "Front door");
        assert!(find(&all, "the").is_empty());
        assert!(is_security(&all[4]) && is_security(&all[5]) && !is_security(&all[0]));
        assert_eq!(
            describe(&all[0]),
            "Ceiling (light.ceiling, Living Room): on, brightness 50%"
        );
        assert_eq!(
            describe(&all[2]),
            "Upstairs (sensor.up_temp, Upstairs): on °C"
        );
    }
}
