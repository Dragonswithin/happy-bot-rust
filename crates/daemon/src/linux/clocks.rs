//! Saved world clocks use the same city resolution as instant answers.
use super::{
    Session, answers,
    api::{Fault, Input, Result},
};
use chrono::{Local, Offset};
use chrono_tz::Tz;
use serde_json::json;
const LIMIT: usize = 4;
pub(super) fn route(s: &Session, r: &Input) -> Result {
    if r.method == axum::http::Method::POST {
        s.profile().change(|v| {
            let zones = v["ui"]["clock_zones"]
                .as_array_mut()
                .ok_or_else(|| Fault::invalid("No world clock list."))?;
            let remove = r.arg("remove");
            if !remove.is_empty() {
                zones.retain(|v| v != remove)
            } else {
                let zone = answers::zone(r.arg("place")).ok_or_else(|| {
                    Fault::invalid("Choose a city with a time zone, such as Tokyo or New York.")
                })?;
                if !zones.iter().any(|v| v == zone.name()) {
                    if zones.len() >= LIMIT {
                        return Err(Fault::invalid("Up to 4 world clocks. Remove one first."));
                    }
                    zones.push(json!(zone.name()))
                }
            }
            Ok(())
        })?;
    }
    let now = Local::now();
    let clocks=s.settings().value.ui.clock_zones.iter().filter_map(|zone|{
        let there=now.with_timezone(&zone.parse::<Tz>().ok()?);
        let secs=there.offset().fix().local_minus_utc()-now.offset().local_minus_utc();
        Some(json!({"zone":zone,"label":zone.rsplit('/').next()?.replace('_'," "),"time":there.format("%H:%M").to_string(),"day":there.format("%A").to_string(),"offset":format!("{:+}",secs as f64/3600.)}))
    }).collect::<Vec<_>>();
    Ok(json!({"ok":true,"clocks":clocks,"limit":LIMIT}))
}
