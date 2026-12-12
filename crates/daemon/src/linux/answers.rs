//! Instant answers shared by the panel, Calculate page and assistant.
//! Typing never contacts a provider or refreshes an exchange rate.
mod arithmetic;
mod units;

use super::api::{Fault, Result};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Utc, Weekday};
use chrono_tz::{TZ_VARIANTS, Tz};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

fn percent(text: &str) -> Option<String> {
    static OF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9.]+)\s*%\s*of\s*([0-9.]+)$").unwrap());
    static CHANGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9.]+)\s*([+-])\s*([0-9.]+)\s*%$").unwrap());
    if let Some(m) = OF.captures(text) {
        return arithmetic::number(m[1].parse::<f64>().ok()? / 100. * m[2].parse::<f64>().ok()?);
    }
    let m = CHANGE.captures(text)?;
    let base = m[1].parse::<f64>().ok()?;
    let change = m[3].parse::<f64>().ok()? / 100.;
    arithmetic::number(
        base * (if &m[2] == "+" {
            1. + change
        } else {
            1. - change
        }),
    )
}

fn dates(text: &str, today: NaiveDate) -> Option<(String, String)> {
    let words: Vec<_> = text.split_whitespace().collect();
    if let ["days", "until" | "till" | "to", target] = &words[..] {
        let date = NaiveDate::parse_from_str(target, "%Y-%m-%d").ok()?;
        return Some((
            format!("{} days", (date - today).num_days()),
            format!("until {}", date.format("%A %d %B %Y")),
        ));
    }
    let [n, unit, rest @ ..] = &words[..] else {
        return None;
    };
    let span = Days::new(n.parse::<u64>().ok()?.checked_mul(match *unit {
        "day" | "days" => 1,
        "week" | "weeks" => 7,
        _ => return None,
    })?);
    let date = match rest {
        ["ago"] => today.checked_sub_days(span)?,
        ["after" | "from", start] => {
            let offset = match *start {
                "today" | "now" => 0,
                "tomorrow" => 1,
                name => {
                    let weekday: Weekday = name.parse().ok()?;
                    let days = weekday.days_since(today.weekday());
                    if days == 0 { 7 } else { days as u64 }
                }
            };
            today
                .checked_add_days(Days::new(offset))?
                .checked_add_days(span)?
        }
        _ => return None,
    };
    Some((date.format("%A %d %B %Y").to_string(), text.into()))
}
pub(super) fn zone(place: &str) -> Option<Tz> {
    let wanted = place.split_whitespace().collect::<Vec<_>>().join("_");
    wanted.parse().ok().or_else(|| {
        TZ_VARIANTS
            .iter()
            .copied()
            .filter(|z| {
                z.name()
                    .rsplit('/')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
            })
            .min_by_key(|z| z.name())
    })
}
fn world(text: &str, now: DateTime<Utc>) -> Option<(String, String)> {
    let place = text
        .strip_prefix("time in ")
        .or_else(|| text.strip_prefix("clock in "))?;
    let zone = zone(place)?;
    Some((
        now.with_timezone(&zone).format("%H:%M, %A").to_string(),
        zone.name().replace('_', " "),
    ))
}
fn exact(text: &str) -> Option<(String, String)> {
    let said = text
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    percent(&said)
        .map(|v| (v, said.clone()))
        .or_else(|| dates(&said, Local::now().date_naive()))
        .or_else(|| world(&said, Utc::now()))
}
pub(super) async fn row(text: &str) -> Option<Value> {
    if text.len() > 1024 {
        return None;
    }
    let (title, subtitle, value) = if let Some((v, s)) = exact(text) {
        (v.clone(), s, v)
    } else if let Some(v) = arithmetic::calculate(text) {
        (format!("= {v}"), text.trim().to_owned(), v)
    } else {
        let (v, s) = units::convert(text).await?;
        (v.clone(), s, v)
    };
    Some(
        json!({"kind":"quick","title":title,"subtitle":subtitle,"icon":"accessories-calculator","action":{"type":"copy","target":value}}),
    )
}

pub(super) async fn tool(input: &str, offline: bool) -> Result<String> {
    let text = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.len() > 500 || text.is_empty() {
        return Err(Fault::invalid("Enter an expression up to 500 characters."));
    }
    if let Some((v, s)) = exact(&text) {
        return Ok(format!("Result: {v}\n({s})"));
    }
    let note = units::refresh(&text, offline).await;
    if let Some((v, s)) = units::convert(&text).await {
        return Ok(format!("Result: {v}\n({s}){note}"));
    }
    match units::evaluate(&text).await {
        Ok(result) => Ok(format!("{result}{note}")),
        Err(e) => arithmetic::calculate(&text)
            .map(|v| format!("Result: {v}\n({text})"))
            .ok_or(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    #[test]
    fn relative_dates_and_zones() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
        for (s, v) in [
            ("3 weeks from friday", "Friday 18 December 2026"),
            ("10 days ago", "Friday 13 November 2026"),
            ("2 days from tomorrow", "Thursday 26 November 2026"),
            ("days until 2026-12-25", "32 days"),
        ] {
            assert_eq!(dates(s, today).unwrap().0, v)
        }
        assert!(dates("18446744073709551615 weeks ago", today).is_none());
        let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
        assert_eq!(
            world("time in tokyo", now).unwrap(),
            ("21:00, Monday".into(), "Asia/Tokyo".into())
        );
        assert_eq!(
            world("time in new york", now).unwrap().1,
            "America/New York"
        );
        assert!(world("time in atlantis", now).is_none());
    }
    #[tokio::test]
    async fn instant_answers() {
        for (q, r) in [
            ("6*7", "= 42"),
            ("15% of 80", "12"),
            ("80 + 15%", "92"),
            ("100 - 10%", "90"),
        ] {
            let item = row(q).await.unwrap();
            assert_eq!(item["title"], r);
            assert_eq!(item["action"]["target"], r.trim_start_matches("= "));
        }
        for q in [
            "tax return 2025 pdf",
            "1/0",
            "1..2% of 1",
            "2025",
            "time in Atlantis",
            "open(1)",
        ] {
            assert!(row(q).await.is_none())
        }
    }
}
