//! iCalendar and vCard subset used by the assistant. DAV expands recurrences.
//! Keep date-only boundaries separate from instants, including on a DST change.
use super::{Fault, Result, Value, json};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use regex::Regex;
use std::sync::LazyLock;

fn unfold(input: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for line in input.lines() {
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest)
        } else {
            lines.push(line.to_owned())
        }
    }
    lines
}
fn property(line: &str) -> Option<(String, &str, &str)> {
    let (name, v) = line.split_once(':')?;
    let (key, params) = name.split_once(';').unwrap_or((name, ""));
    Some((key.rsplit('.').next()?.to_ascii_uppercase(), params, v))
}
fn param<'a>(params: &'a str, wanted: &str) -> Option<&'a str> {
    params
        .split(';')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(wanted))
        .map(|(_, v)| v.trim_matches('"'))
}
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            out.push(match chars.next() {
                Some('n' | 'N') => '\n',
                Some(c) => c,
                None => '\\',
            })
        } else {
            out.push(ch)
        }
    }
    out
}
fn escape(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}
pub(super) fn stamp(dt: DateTime<Utc>) -> String {
    dt.format("%Y%m%dT%H%M%SZ").to_string()
}
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Moment {
    Day(NaiveDate),
    At(DateTime<Utc>),
}
fn invalid() -> Fault {
    Fault::invalid("Choose a valid date or a date and time.")
}
impl Moment {
    fn ical(value: &str, p: &str) -> Option<Self> {
        if value.len() == 8 {
            return NaiveDate::parse_from_str(value, "%Y%m%d")
                .ok()
                .map(Self::Day);
        }
        let date =
            NaiveDateTime::parse_from_str(value.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
        let utc = if value.ends_with('Z') {
            date.and_utc()
        } else if let Some(tz) = param(p, "TZID") {
            let zone = tz.trim_start_matches('/').parse::<Tz>().ok()?;
            zone.from_local_datetime(&date)
                .earliest()?
                .with_timezone(&Utc)
        } else {
            Local
                .from_local_datetime(&date)
                .earliest()?
                .with_timezone(&Utc)
        };
        Some(Self::At(utc))
    }
    fn parse(raw: &str) -> Result<Self> {
        let s = raw.trim();
        if s.len() == 10 {
            return NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map(Self::Day)
                .map_err(|_| invalid());
        }
        if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
            return Ok(Self::At(dt.with_timezone(&Utc)));
        }
        let s = s.replace(' ', "T");
        if let Ok(dt) = DateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M%:z") {
            return Ok(Self::At(dt.with_timezone(&Utc)));
        }
        let dt = ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"]
            .into_iter()
            .find_map(|f| NaiveDateTime::parse_from_str(&s, f).ok())
            .ok_or_else(invalid)?;
        Ok(Self::At(
            Local
                .from_local_datetime(&dt)
                .earliest()
                .ok_or_else(invalid)?
                .with_timezone(&Utc),
        ))
    }
    fn iso(self) -> String {
        match self {
            Self::Day(d) => d.to_string(),
            Self::At(t) => t
                .with_timezone(&Local)
                .format("%Y-%m-%dT%H:%M%:z")
                .to_string(),
        }
    }
    fn line(self, key: &str) -> String {
        match self {
            Self::Day(d) => format!("{key};VALUE=DATE:{}", d.format("%Y%m%d")),
            Self::At(dt) => format!("{key}:{}", stamp(dt)),
        }
    }
    fn plus(self, delta: Duration) -> Option<Self> {
        match self {
            Self::Day(d) => d.checked_add_signed(delta).map(Self::Day),
            Self::At(t) => t.checked_add_signed(delta).map(Self::At),
        }
    }
    fn since(self, first: Self) -> Option<Duration> {
        match (self, first) {
            (Self::Day(end), Self::Day(start)) => Some(end - start),
            (Self::At(end), Self::At(start)) => Some(end - start),
            _ => None,
        }
    }
}
fn duration(raw: &str) -> Option<Duration> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^\+?P(?:([0-9]+)W)?(?:([0-9]+)D)?(?:T(?:([0-9]+)H)?(?:([0-9]+)M)?(?:([0-9]+)S)?)?$",
        )
        .unwrap()
    });
    let m = RE.captures(raw)?;
    let mut total = 0i64;
    for (i, factor) in [604800, 86400, 3600, 60, 1].iter().enumerate() {
        if let Some(n) = m.get(i + 1) {
            total = total.checked_add(n.as_str().parse::<i64>().ok()?.checked_mul(*factor)?)?
        }
    }
    Duration::try_seconds(total)
}
pub(super) struct Event {
    pub uid: String,
    pub title: String,
    location: String,
    notes: String,
    start: Moment,
    end: Moment,
    repeated: bool,
    cancelled: bool,
    extra: Vec<String>,
}
fn parse_events(text: &str) -> Vec<Event> {
    let mut found = vec![];
    let mut depth = 0usize;
    let mut raw = Vec::new();
    for line in unfold(text) {
        let Some((key, _, v)) = property(&line) else {
            continue;
        };
        if key == "BEGIN" && v.eq_ignore_ascii_case("VEVENT") {
            depth = 1;
            raw.clear();
            continue;
        }
        if depth == 0 {
            continue;
        }
        match key.as_str() {
            "BEGIN" => depth += 1,
            "END" => depth -= 1,
            _ => (),
        }
        if depth == 0 {
            if v.eq_ignore_ascii_case("VEVENT")
                && let Some(e) = event(&raw)
            {
                found.push(e)
            }
        } else {
            raw.push(line)
        }
    }
    found
}
fn event(lines: &[String]) -> Option<Event> {
    let (mut start, mut end, mut length) = (None, None, None);
    let (mut uid, mut title, mut notes, mut location) =
        (String::new(), String::new(), String::new(), String::new());
    let (mut depth, mut repeated, mut extra) = (0usize, false, Vec::new());
    let mut cancelled = false;
    for line in lines {
        let (key, params, v) = property(line)?;
        if key == "BEGIN" {
            depth += 1
        }
        if depth > 0 {
            if key == "END" {
                depth -= 1
            }
            extra.push(line.clone());
            continue;
        }
        match key.as_str() {
            "UID" => uid = plain(v),
            "SUMMARY" => title = plain(v),
            "DESCRIPTION" => notes = plain(v),
            "LOCATION" => location = plain(v),
            "DTSTART" => start = Moment::ical(v, params),
            "DTEND" => end = Moment::ical(v, params),
            "DURATION" => length = duration(v),
            "STATUS" => {
                cancelled |= v.trim().eq_ignore_ascii_case("CANCELLED");
                extra.push(line.clone());
            }
            "RRULE" | "RDATE" | "RECURRENCE-ID" | "EXDATE" => repeated = true,
            "DTSTAMP" | "LAST-MODIFIED" => (),
            _ => extra.push(line.clone()),
        }
    }
    let start = start?;
    let end = end
        .or_else(|| length.and_then(|d| start.plus(d)))
        .or_else(|| match start {
            Moment::Day(_) => start.plus(Duration::days(1)),
            _ => Some(start),
        })?;
    end.since(start)?;
    Some(Event {
        uid,
        title,
        location,
        notes,
        start,
        end,
        repeated,
        cancelled,
        extra,
    })
}
pub(super) fn events(text: &str, id: &str) -> Vec<Value> {
    parse_events(text)
        .into_iter()
        .filter(|v| !v.cancelled)
        .map(|v| {
            json!({
                "id": id,
                "title": if v.title.is_empty() { "(no title)" } else { &v.title },
                "start": v.start.iso(),
                "end": v.end.iso(),
                "all_day": matches!(v.start, Moment::Day(_)),
                "location": v.location
            })
        })
        .collect()
}
pub(super) fn editable(text: &str) -> Result<Event> {
    let mut items = parse_events(text);
    if items.iter().any(|v| v.cancelled) {
        return Err(Fault::invalid(
            "This event has been cancelled. Refresh your calendar.",
        ));
    }
    if items.len() != 1 || items[0].repeated || items[0].uid.is_empty() {
        return Err(Fault::invalid(
            "Use your calendar application to edit a repeating or complex event.",
        ));
    }
    Ok(items.remove(0))
}
fn folded(lines: Vec<String>) -> String {
    let mut out = String::new();
    for line in lines {
        let mut width = 0;
        for c in line.chars() {
            if width + c.len_utf8() > 75 {
                out.push_str("\r\n ");
                width = 1
            }
            out.push(c);
            width += c.len_utf8();
        }
        out.push_str("\r\n")
    }
    out
}
pub(super) fn update(args: &Value, old: Option<&Event>, uid: &str) -> Result<String> {
    let field = |key: &str| args[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let title = field("title")
        .or_else(|| old.map(|v| v.title.as_str()))
        .ok_or_else(|| Fault::invalid("Give the event a title."))?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let start = field("start")
        .map(Moment::parse)
        .transpose()?
        .or_else(|| old.map(|v| v.start))
        .ok_or_else(invalid)?;
    let ends: Vec<_> = ["last_day", "end_time", "end"]
        .iter()
        .filter_map(|k| field(k).map(|v| (*k, v)))
        .collect();
    let end = match ends.as_slice() {
        [("last_day", value)] => {
            let Moment::Day(day) = Moment::parse(value)? else {
                return Err(invalid());
            };
            Moment::Day(day.succ_opt().ok_or_else(invalid)?)
        }
        [(key, value)] => {
            let v = Moment::parse(value)?;
            if *key == "end_time" && matches!(v, Moment::Day(_)) {
                return Err(invalid());
            }
            v
        }
        [] => {
            let delta = if let Some(n) = args.get("minutes") {
                Duration::try_minutes(n.as_i64().ok_or_else(invalid)?).ok_or_else(invalid)?
            } else if let Some(e) = old {
                e.end.since(e.start).ok_or_else(invalid)?
            } else if matches!(start, Moment::Day(_)) {
                Duration::days(1)
            } else {
                Duration::hours(1)
            };
            start.plus(delta).ok_or_else(invalid)?
        }
        _ => return Err(Fault::invalid("Choose a single event ending.")),
    };
    if end.since(start).is_none_or(|v| v <= Duration::zero()) {
        return Err(Fault::invalid(
            "The ending must follow the start. Use two dates or two times.",
        ));
    }
    let location = args["location"]
        .as_str()
        .or_else(|| old.map(|v| v.location.as_str()))
        .unwrap_or_default();
    let description = args["notes"]
        .as_str()
        .or_else(|| old.map(|v| v.notes.as_str()))
        .unwrap_or_default();
    let mut lines = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//Happy Bot//EN".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{}", escape(uid)),
        format!("DTSTAMP:{}", stamp(Utc::now())),
        start.line("DTSTART"),
        end.line("DTEND"),
        format!("SUMMARY:{}", escape(&title)),
    ];
    if !location.is_empty() {
        lines.push(format!("LOCATION:{}", escape(location)))
    }
    if !description.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape(description)))
    }
    if let Some(v) = old {
        lines.extend(v.extra.iter().cloned())
    }
    lines.extend(["END:VEVENT".into(), "END:VCALENDAR".into()]);
    Ok(folded(lines))
}
pub(super) fn contacts(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut card = Value::Null;
    for line in unfold(text) {
        let Some((key, p, v)) = property(&line) else {
            continue;
        };
        match key.as_str() {
            "BEGIN" if v.eq_ignore_ascii_case("VCARD") => {
                card = json!({"name":"","emails":[],"phones":[],"addresses":[],"birthday":"","organisation":""})
            }
            "END" if v.eq_ignore_ascii_case("VCARD") && !card.is_null() => out.push(card.take()),
            _ if card.is_null() => (),
            "FN" => card["name"] = plain(v).into(),
            "N" if card["name"] == "" => {
                let parts = v.split(';').take(2).map(plain).collect::<Vec<_>>();
                card["name"] = parts
                    .iter()
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .into()
            }
            "EMAIL" => card["emails"].as_array_mut().unwrap().push(plain(v).into()),
            "TEL" => {
                let kind = param(p, "TYPE")
                    .map(|t| format!(" ({})", t.to_lowercase()))
                    .unwrap_or_default();
                card["phones"]
                    .as_array_mut()
                    .unwrap()
                    .push(format!("{v}{kind}").into())
            }
            "ADR" => card["addresses"].as_array_mut().unwrap().push(
                v.split(';')
                    .filter(|s| !s.is_empty())
                    .map(plain)
                    .collect::<Vec<_>>()
                    .join(", ")
                    .into(),
            ),
            "BDAY" => card["birthday"] = v.into(),
            "ORG" => {
                card["organisation"] = plain(v).replace(';', ", ").trim_matches([',', ' ']).into()
            }
            _ => (),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inclusive_last_day_and_foreign_properties() {
        let original=update(&json!({"title":"Trip, 待ち合わせ","start":"2028-02-29","last_day":"2028-03-01","notes":"a\nb"}),None,"abc").unwrap().replace("END:VEVENT","BEGIN:VALARM\r\nSUMMARY:Alarm\r\nEND:VALARM\r\nEND:VEVENT");
        let current = editable(&original).unwrap();
        assert_eq!(current.title, "Trip, 待ち合わせ");
        assert_eq!(current.end.iso(), "2028-03-02");
        let changed = update(&json!({"start":"2028-03-01"}), Some(&current), "abc").unwrap();
        assert!(changed.contains("SUMMARY:Alarm"));
        let item = editable(&changed).unwrap();
        assert_eq!(item.end.iso(), "2028-03-03");
        assert_eq!(item.notes, "a\nb");
        assert!(
            editable(&original.replace("END:VEVENT", "RRULE:FREQ=DAILY\r\nEND:VEVENT")).is_err()
        );
        assert!(
            update(
                &json!({"title":"Bad","start":"2028-03-02","last_day":"2028-03-01"}),
                None,
                "abc"
            )
            .is_err()
        );
    }
    #[test]
    fn timezone_folded_text_duration_and_vcard() {
        let text = "BEGIN:VEVENT\nUID:item\nDTSTART;TZID=Asia/Tokyo:20260601T210000\nDURATION:PT45M\nSUMMARY:Test\\, \n one\nEND:VEVENT";
        let item = editable(text).unwrap();
        assert_eq!(item.title, "Test, one");
        assert_eq!(item.start.line("DTSTART"), "DTSTART:20260601T120000Z");
        assert_eq!(item.end.line("DTEND"), "DTEND:20260601T124500Z");
        let long = "Antarctica 見る".repeat(40);
        let written = update(&json!({"title":long}), Some(&item), "item").unwrap();
        assert!(written.lines().all(|s| s.len() <= 75));
        assert_eq!(editable(&written).unwrap().title, long);
        let cards = contacts(
            "BEGIN:VCARD\nN:Bot;Happy;;;\nitem1.EMAIL:happy@example.invalid\nTEL;TYPE=HOME:123\nEND:VCARD",
        );
        assert_eq!(cards[0]["name"], "Happy Bot");
        assert_eq!(cards[0]["phones"][0], "123 (home)");
        assert_eq!(cards[0]["emails"][0], "happy@example.invalid");
    }
}
