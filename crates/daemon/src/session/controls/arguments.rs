//! The values a person or a model gives to `controls`, checked the same everywhere.
use super::{Fault, Result, Value, undo};

pub(super) fn text<'a>(a: &'a Value, key: &str) -> Result<&'a str> {
    a[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() < 4096 && !s.contains('\0'))
        .ok_or_else(|| Fault::invalid(format!("Enter a valid {key}.")))
}
pub(super) fn boolean(a: &Value, key: &str) -> Result<bool> {
    a[key]
        .as_bool()
        .ok_or_else(|| Fault::invalid("This setting is on or off."))
}
pub(super) fn percent(a: &Value, lo: i32, hi: i32) -> Result<i32> {
    a["percent"]
        .as_f64()
        .filter(|n| *n >= lo as f64 && *n <= hi as f64)
        .map(|n| n.round_ties_even() as i32)
        .ok_or_else(|| Fault::invalid(format!("Choose a percentage between {lo} and {hi}.")))
}
pub(super) fn remember(record: bool, name: &str, summary: &str, value: Value) -> String {
    if record && undo::record(name, summary, value).is_err() {
        format!("{summary} Undo could not be saved.")
    } else {
        summary.to_owned()
    }
}
