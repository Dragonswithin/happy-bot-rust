//! Monthly model and image usage, compatible with the per-user spending ledger.
use super::{
    api::{Fault, Result},
    platform,
    provider::Usage,
    store,
};
use happy_bot_core::schema::{Model, Pictures};
use serde_json::{Number, Value, json};
use std::{collections::BTreeSet, path::PathBuf, sync::Mutex};

static LEDGER: Mutex<()> = Mutex::new(());
static ACTIVE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Only one capped request per alias may use the last known balance.
/// Keep the slot through the ledger write even if the client disconnects.
struct Slot(String);
impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
fn busy() -> Fault {
    Fault::new(
        "busy",
        "This model is still accounting for a previous request. Please try again shortly.",
    )
}

pub(super) struct Charge {
    name: String,
    // A paid request with a cap must stay unknown across cancellation, a
    // daemon crash, or a failed final ledger write. Reserve in the same file
    // as the balance and settle in that month, even across midnight.
    reservation: Option<(Slot, String)>,
    uncertain: bool,
    priced: bool,
}
impl Charge {
    pub async fn begin(name: &str, model: &Model) -> Result<Self> {
        Self::start(
            name,
            model.priced(),
            model.monthly_cap.as_f64().unwrap_or_default(),
        )
        .await
    }
    pub async fn begin_picture(name: &str, pictures: &Pictures) -> Result<Self> {
        if pictures.own_server {
            check_limit(name, pictures.monthly_cap)?;
        }
        Self::start(name, !pictures.own_server, pictures.monthly_cap).await
    }
    async fn start(name: &str, priced: bool, limit: f64) -> Result<Self> {
        let mut charge = Self {
            name: name.into(),
            reservation: None,
            uncertain: false,
            priced,
        };
        if !priced || limit <= 0. {
            return Ok(charge);
        }
        tokio::task::spawn_blocking(move || {
            if !ACTIVE
                .lock()
                .map_err(|_| bad())?
                .insert(charge.name.clone())
            {
                return Err(busy());
            }
            let slot = Slot(charge.name.clone());
            check_limit(&charge.name, limit)?;
            let month = write(&charge.name, None, Entry::Unknown)?;
            charge.reservation = Some((slot, month));
            Ok(charge)
        })
        .await
        .map_err(|_| bad())?
    }
    pub fn dispatched(&mut self) {
        self.uncertain = true;
    }
    pub async fn rejected(&mut self) -> Result<()> {
        self.uncertain = false;
        if let Some((slot, month)) = self.reservation.take() {
            tokio::task::spawn_blocking(move || {
                write(&slot.0, Some(&month), Entry::Rejected).map(|_| ())
            })
            .await
            .map_err(|_| bad())??;
        }
        Ok(())
    }
    pub async fn finish(self, model: &Model, usage: Usage) -> Result<Option<f64>> {
        let unknown = self.priced && !(usage.input_reported && usage.output_reported);
        let cost = (!unknown).then(|| price(model, usage));
        self.settle(cost.map(|amount| Entry::Model(amount, usage)))
            .await?;
        Ok(cost)
    }
    pub async fn finish_pictures(self, costs: &[Option<f64>]) -> Result<()> {
        if !self.priced {
            return Ok(());
        }
        let total: Option<f64> = costs.iter().copied().sum();
        self.settle(total.map(|cost| Entry::Pictures(cost, costs.len() as u64)))
            .await
    }
    async fn settle(mut self, entry: Option<Entry>) -> Result<()> {
        self.uncertain = false;
        let reservation = self.reservation.take();
        tokio::task::spawn_blocking(move || {
            let month = reservation.as_ref().map(|(_, m)| m.as_str());
            match entry {
                Some(entry) => {
                    write(&self.name, month, entry)?;
                }
                None if month.is_none() => {
                    write(&self.name, None, Entry::Unknown)?;
                }
                None => {} // The durable reservation already records the missing usage.
            }
            Ok(())
        })
        .await
        .map_err(|_| bad())?
    }
}
impl Drop for Charge {
    fn drop(&mut self) {
        if let Some((slot, month)) = self.reservation.take() {
            if !self.uncertain {
                // Cancelled during preparation, before a request was sent.
                tokio::task::spawn_blocking(move || {
                    let _ = write(&slot.0, Some(&month), Entry::Rejected);
                });
            }
        } else if self.priced && self.uncertain {
            // Uncapped paid requests have no reservation. Still record a
            // lost stream so a later limit sees incomplete spending.
            let name = std::mem::take(&mut self.name);
            tokio::task::spawn_blocking(move || {
                let _ = write(&name, None, Entry::Unknown);
            });
        }
    }
}
fn bad() -> Fault {
    Fault::new(
        "storage",
        "Could not read usage. Check the spending ledger before sending a paid request.",
    )
}
fn read() -> Result<(PathBuf, String, Value)> {
    let path = platform::accounting_path().map_err(|_| bad())?;
    let month = platform::local_month().ok_or_else(bad)?;
    let mut ledger = store::json(&path, json!({}))?;
    let this = ledger
        .as_object_mut()
        .ok_or_else(bad)?
        .entry(&month)
        .or_insert_with(|| json!({}));
    if !this.is_object() {
        return Err(bad());
    }
    Ok((path, month, ledger))
}
fn amount(record: &Value) -> Result<f64> {
    record["cost"].as_f64().filter(|n| *n >= 0.).ok_or_else(bad)
}
fn round(cost: f64, decimals: usize) -> Result<f64> {
    if !cost.is_finite() || cost < 0. {
        return Err(bad());
    }
    format!("{cost:.decimals$}").parse().map_err(|_| bad())
}

pub(super) fn check(name: &str, model: &Model) -> Result<()> {
    if model.capped() {
        if ACTIVE.lock().map_err(|_| bad())?.contains(name) {
            return Err(busy());
        }
        check_limit(name, model.monthly_cap.as_f64().unwrap_or_default())?;
    }
    Ok(())
}
pub(super) fn check_limit(name: &str, limit: f64) -> Result<()> {
    if limit <= 0. {
        return Ok(());
    }
    let cost = platform::monthly_costs().cost(name).ok_or_else(bad)?;
    if cost >= limit {
        return Err(Fault::new(
            "budget",
            format!("{name} has reached its monthly spending limit."),
        ));
    }
    Ok(())
}
fn price(m: &Model, u: Usage) -> f64 {
    let base = m.input_price.as_f64().unwrap_or_default();
    let uncached = u
        .input_tokens
        .saturating_sub(u.cache_read_tokens)
        .saturating_sub(u.cache_write_tokens);
    (base * uncached as f64
        + m.output_price.as_f64().unwrap_or_default() * u.output_tokens as f64
        + m.cache_read_price
            .as_ref()
            .and_then(Number::as_f64)
            .unwrap_or(base)
            * u.cache_read_tokens as f64
        + m.cache_write_price
            .as_ref()
            .and_then(Number::as_f64)
            .unwrap_or(base)
            * u.cache_write_tokens as f64)
        / 1e6
}
enum Entry {
    Model(f64, Usage),
    Pictures(f64, u64),
    Unknown,
    Rejected,
}
fn write(name: &str, reserved_month: Option<&str>, entry: Entry) -> Result<String> {
    let _guard = LEDGER.lock().map_err(|_| bad())?;
    let (path, current_month, mut ledger) = read()?;
    let month = reserved_month.unwrap_or(&current_month);
    let row = ledger[month]
        .as_object_mut()
        .ok_or_else(bad)?
        .entry(name)
        .or_insert_with(|| json!({"input_tokens":0,"output_tokens":0,"cost":0.0}));
    if reserved_month.is_some() {
        let pending = row["unreported_requests"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(bad)?;
        if pending == 1 {
            row.as_object_mut()
                .ok_or_else(bad)?
                .remove("unreported_requests");
        } else {
            row["unreported_requests"] = (pending - 1).into();
        }
    }
    let cost = match entry {
        Entry::Pictures(amount, _) | Entry::Model(amount, _) => amount,
        Entry::Rejected | Entry::Unknown => 0.,
    };
    row["cost"] = round(amount(row)? + cost, 6)?.into();
    let mut count = |key: &str, value: u64| -> Result<()> {
        let old = row
            .get(key)
            .map_or(Some(0), Value::as_u64)
            .ok_or_else(bad)?;
        row[key] = old.checked_add(value).ok_or_else(bad)?.into();
        Ok(())
    };
    match entry {
        Entry::Unknown => count("unreported_requests", 1)?,
        Entry::Pictures(_, n) => count("pictures", n)?,
        Entry::Model(_, u) => {
            count("input_tokens", u.input_tokens)?;
            count("output_tokens", u.output_tokens)?;
            if u.cache_read_tokens > 0 || u.cache_write_tokens > 0 {
                count("cache_read_tokens", u.cache_read_tokens)?;
                count("cache_write_tokens", u.cache_write_tokens)?;
            }
        }
        Entry::Rejected => {}
    }
    let mut months: Vec<_> = ledger
        .as_object()
        .ok_or_else(bad)?
        .keys()
        .filter(|s| valid_month(s) && s.as_str() <= current_month.as_str())
        .cloned()
        .collect();
    months.sort();
    for key in months.iter().rev().skip(24) {
        ledger.as_object_mut().ok_or_else(bad)?.remove(key);
    }
    store::save(&path, &ledger)?;
    Ok(month.to_owned())
}
fn valid_month(key: &str) -> bool {
    let Some((year, month)) = key.split_once('-') else {
        return false;
    };
    year.len() == 4
        && year.bytes().all(|v| v.is_ascii_digit())
        && month.len() == 2
        && month.bytes().all(|v| v.is_ascii_digit())
        && matches!(month.parse::<u8>(), Ok(1..=12))
}
pub(super) fn summary() -> Result {
    let (_, month, mut ledger) = read()?;
    let models = &mut ledger[&month];
    let mut total = 0.;
    let mut complete = true;
    for entry in models.as_object_mut().ok_or_else(bad)?.values_mut() {
        total += amount(entry)?;
        if entry
            .get("unreported_requests")
            .is_some_and(|v| v.as_u64() != Some(0))
        {
            complete = false;
            entry["known_cost"] = entry["cost"].take();
            entry["cost"] = Value::Null;
        }
    }
    Ok(
        json!({"ok":true,"month":month,"total_cost":complete.then_some(round(total,4)?),"models":models}),
    )
}
pub(super) fn clear_past() -> Result {
    let _guard = LEDGER.lock().map_err(|_| bad())?;
    let (path, month, mut ledger) = read()?;
    if path.exists() {
        ledger
            .as_object_mut()
            .ok_or_else(bad)?
            .retain(|key, _| !valid_month(key) || key >= &month);
        store::save(&path, &ledger)?;
    }
    Ok(super::api::ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_tokens_are_already_part_of_input() {
        let m = Model {
            input_price: 4.into(),
            output_price: 6.into(),
            cache_read_price: Some(1.into()),
            cache_write_price: Some(8.into()),
            ..Default::default()
        };
        assert_eq!(
            price(
                &m,
                Usage {
                    input_tokens: 1_000_000,
                    cache_read_tokens: 400_000,
                    cache_write_tokens: 100_000,
                    output_tokens: 250_000,
                    ..Default::default()
                }
            ),
            4.7
        );
        assert!(valid_month("2026-12") && !valid_month("2026-13") && !valid_month("backup"));
    }
}
