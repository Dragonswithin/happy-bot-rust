//! Model display ordering and privacy metadata. These routines never connect to a model.
use serde_json::Value;
use std::net::IpAddr;

pub fn private(m: &Value) -> bool {
    if m["own_server"] == true {
        return true;
    }
    let url = m["base_url"].as_str().unwrap_or("");
    let Ok(uri) = url.parse::<http::Uri>() else {
        return false;
    };
    let Some(a) = uri.authority() else {
        return false;
    };
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || a.as_str().contains(['@', '%', '\\'])
        || a.as_str().ends_with(':')
        || a.port().is_some_and(|p| p.as_u16() == 0)
    {
        return false;
    }
    let host = a.host().trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}
fn score(m: &Value) -> (bool, bool, i32, f64, f64) {
    let profile = &m["routing_profile"];
    let tools = match profile["tools"].as_str() {
        Some("verified") => 0,
        Some("limited") => 2,
        _ => 1,
    };
    let ms = profile["reply_ms"].as_f64().unwrap_or_default();
    let speed = if ms > 0. { ms / (ms + 1000.) } else { 1. };
    let price = (4. * m["input_price"].as_f64().unwrap_or_default()
        + m["output_price"].as_f64().unwrap_or_default())
        / 5.;
    let cost = if price > 0. || m["free_to_use"] == true || private(m) {
        price / (1. + price)
    } else {
        1.
    };
    (
        m["chat_router"] != true,
        profile["answer_failed"] == true,
        tools,
        speed + cost,
        cost,
    )
}
pub fn ranked(s: &Value) -> Vec<&str> {
    let mut names: Vec<_> = s["model_order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if s["auto_rank_models"] == true {
        names.sort_by(|a, b| {
            score(&s["models"][a])
                .partial_cmp(&score(&s["models"][b]))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }
    names
}
