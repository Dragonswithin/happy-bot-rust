//! Read-only compatibility model for existing settings and desktop HTTP clients.
mod models;
mod settings;
use serde_json::{Value, json};
pub use settings::Settings;

pub const SCHEMA: &str = "happy_bot_daemon.v1";
pub fn defaults() -> Value {
    serde_json::from_str(include_str!("defaults.json")).expect("bundled settings")
}
pub fn error(message: &str) -> Value {
    json!({"ok":false,"error":message})
}

impl Settings {
    pub fn response(&self, folders: Value, terminals: Vec<&str>) -> Value {
        json!({
            "ok": true,
            "settings": self.redacted(),
            "ranked_models": models::ranked(&self.value),
            "effective_folders": folders,
            "terminals": terminals,
            "suggested_instructions": defaults()["agent"]["instructions"]
        })
    }
    pub fn health(&self, mut state: Value, costs: &Value) -> Value {
        let s = &self.value;
        let names = models::ranked(s);
        let mut items = Vec::with_capacity(names.len());
        for name in &names {
            let model = &s["models"][name];
            let online = !models::private(model);
            let mut item = json!({
                "name": name,
                "online": online,
                "own_server": model["own_server"],
                "vision": model["vision"],
                "context_window": model["context_window"]
            });
            let cap = model["monthly_cap"].as_f64().unwrap_or_default();
            let priced = ["input_price", "output_price"]
                .iter()
                .any(|key| model[key].as_f64().unwrap_or_default() > 0.0);
            let cost = costs[name]["cost"].as_f64().unwrap_or_default();
            let over_cap = priced && cap > 0.0 && (cost * 1e6).round_ties_even() / 1e6 >= cap;
            if over_cap || (online && s["agent"]["local_only"] == true) {
                item["unavailable"] = true.into();
            }
            items.push(item);
        }
        state["models"] = items.into();
        state["setup"] = json!({
            "file_search": s["roles"].get("file_search").is_some(),
            "web_search": s["roles"].get("web_search").is_some(),
            "model": !names.is_empty()
        });
        state["ui"] = s["ui"].clone();
        let voice = &s["voice"];
        state["voice"] = json!({"enabled":voice["enabled"]==true && (voice["input_engine"]!="service" || voice["base_url"]!=""),"listening":false});
        state["library"] = json!(
            s["library"]["books"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
                && s["tool_servers"][s["library"]["server"].as_str().unwrap_or("")]["enabled"]
                    == true
        );
        state["skynet"] = s["skynet_mode"].clone();
        state["photos"] = s["photos"]["enabled"].clone();
        state["settings_error"] = json!(self.error);
        state
    }
}
