//! Spending is checked one model at a time. A missing month or alias is new usage.
//! A present but malformed record cannot establish the remaining allowance.
use serde_json::{Map, Value};

pub struct MonthlyCosts(Option<Map<String, Value>>);

impl MonthlyCosts {
    pub fn empty() -> Self {
        Self(Some(Map::new()))
    }
    pub fn unavailable() -> Self {
        Self(None)
    }
    pub fn read(bytes: &[u8], month: &str) -> Self {
        let Ok(Value::Object(mut ledger)) = serde_json::from_slice(bytes) else {
            return Self::unavailable();
        };
        match ledger.remove(month) {
            None => Self::empty(),
            Some(Value::Object(entries)) => Self(Some(entries)),
            _ => Self::unavailable(),
        }
    }
    pub fn cost(&self, name: &str) -> Option<f64> {
        let Some(record) = self.0.as_ref()?.get(name) else {
            return Some(0.0);
        };
        if record
            .get("unreported_requests")
            .is_some_and(|n| n.as_u64() != Some(0))
        {
            return None;
        }
        let cost = record
            .get("cost")?
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.)?;
        // Scaling by 1e6 first changes which side of a decimal tie a binary float
        // falls on. Round the original float directly, like Python round(cost, 6).
        format!("{cost:.6}").parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_unrelated_corruption_and_rolls_over() {
        let bytes = br#"{"2026-11":false,"2026-12":{"bad":{"cost":"oops"},"good":{"cost":2.0}}}"#;
        let month = MonthlyCosts::read(bytes, "2026-12");
        assert_eq!(month.cost("good"), Some(2.0));
        assert_eq!(month.cost("bad"), None);
        assert_eq!(month.cost("new"), Some(0.0));
        assert_eq!(MonthlyCosts::read(bytes, "2026-11").cost("good"), None);
        assert_eq!(MonthlyCosts::read(bytes, "2027-01").cost("good"), Some(0.0));
    }
    #[test]
    fn unreported_requests_keep_a_known_subtotal_from_becoming_the_limit_check() {
        let month = MonthlyCosts::read(br#"{"now":{"pending":{"cost":0.02,"unreported_requests":1},"zero":{"cost":0,"unreported_requests":0}}}"#, "now");
        assert_eq!(month.cost("pending"), None);
        assert_eq!(month.cost("zero"), Some(0.0));
    }
    #[test]
    fn matches_python_six_decimal_rounding() {
        for (input, expected) in [
            ("0.0000005", 0.),
            ("0.0000025", 0.000003),
            ("0.1234565", 0.123456),
            ("0.9999985", 0.999999),
            ("0.9999995", 1.),
            ("1.0000005", 1.000001),
        ] {
            let json = format!(r#"{{"month":{{"model":{{"cost":{input}}}}}}}"#);
            assert_eq!(
                MonthlyCosts::read(json.as_bytes(), "month").cost("model"),
                Some(expected),
                "{input}"
            );
        }
    }
}
