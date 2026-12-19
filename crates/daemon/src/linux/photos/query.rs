//! What a search of Happy Bot's own photo index asks for: dates and words
//! (reference `photo_query.py`). Pure functions, no state.
//!
//! - `ranges`: date spans `[start, end)` as ISO dates, any of which may
//!   match: a year, a month or season with its year (northern seasons;
//!   "winter 2023" is January, February and December of 2023), and "today",
//!   "yesterday", "this/last week|month|year" counted from `today`;
//! - `months`: months of any year ("may" counts only before a year);
//! - `video`: true when videos are asked for;
//! - `words`: everything else that is not a filler word, each matched
//!   against the start of a word of the place, camera, folders and name.
//!
//! `words_of` is the normalization both sides use: lower case, accents
//! removed, split on anything that is not a letter or digit.
use chrono::{Datelike, Days, NaiveDate};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MONTHS: [&[&str]; 12] = [
    &["january", "jan"],
    &["february", "feb"],
    &["march", "mar"],
    &["april", "apr"],
    &["may"],
    &["june", "jun"],
    &["july", "jul"],
    &["august", "aug"],
    &["september", "sep", "sept"],
    &["october", "oct"],
    &["november", "nov"],
    &["december", "dec"],
];
const SEASONS: [(&str, [u32; 3]); 5] = [
    ("spring", [3, 4, 5]),
    ("summer", [6, 7, 8]),
    ("autumn", [9, 10, 11]),
    ("fall", [9, 10, 11]),
    ("winter", [1, 2, 12]),
];
const VIDEO: [&str; 8] = [
    "video", "videos", "movie", "movies", "clip", "clips", "film", "films",
];
const FILLER: &[&str] = &[
    "photo", "photos", "picture", "pictures", "pic", "pics", "image", "images", "shot", "shots",
    "snap", "snaps", "of", "from", "in", "at", "on", "to", "by", "taken", "with", "my", "me",
    "our", "us", "we", "i", "show", "find", "search", "get", "the", "a", "an", "and", "or",
    "during", "near", "around", "all", "some", "any", "that", "these", "those", "were", "was",
    "when", "where", "had", "have", "this", "last", "past",
];

#[derive(Default, Debug, PartialEq)]
pub(super) struct Query {
    pub ranges: Vec<(String, String)>,
    pub months: Vec<u32>,
    pub video: bool,
    pub words: Vec<String>,
}
pub(super) fn words_of(text: &str) -> Vec<String> {
    let plain: String = text.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    plain
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}
fn month_span(year: i32, month: u32) -> (String, String) {
    let start = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default();
    let end = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .unwrap_or_default();
    (start.to_string(), end.to_string())
}
fn year(token: &str, today: NaiveDate) -> Option<i32> {
    let y: i32 = token.parse().ok()?;
    (token.len() == 4
        && token.bytes().all(|b| b.is_ascii_digit())
        && (1900..=today.year() + 1).contains(&y))
    .then_some(y)
}
fn relative(last: bool, unit: &str, today: NaiveDate) -> (String, String) {
    match unit {
        "week" => {
            let back = today.weekday().num_days_from_monday() as u64 + if last { 7 } else { 0 };
            let start = today - Days::new(back);
            (start.to_string(), (start + Days::new(7)).to_string())
        }
        "month" => {
            if last {
                if today.month() == 1 {
                    month_span(today.year() - 1, 12)
                } else {
                    month_span(today.year(), today.month() - 1)
                }
            } else {
                month_span(today.year(), today.month())
            }
        }
        _ => {
            let y = today.year() - i32::from(last);
            (format!("{y}-01-01"), format!("{}-01-01", y + 1))
        }
    }
}
pub(super) fn parse(text: &str, today: NaiveDate) -> Query {
    let tokens = words_of(text);
    let mut q = Query::default();
    let mut n = 0;
    while n < tokens.len() {
        let token = tokens[n].as_str();
        let following = tokens.get(n + 1).map_or("", String::as_str);
        let year_after = year(following, today);
        let month = MONTHS.iter().position(|names| names.contains(&token));
        let season = SEASONS
            .iter()
            .find(|(s, _)| *s == token)
            .map(|(_, m)| m.to_vec());
        if token == "today" || token == "yesterday" {
            let day = today - Days::new(u64::from(token == "yesterday"));
            q.ranges
                .push((day.to_string(), (day + Days::new(1)).to_string()));
        } else if matches!(token, "this" | "last" | "past")
            && matches!(following, "week" | "month" | "year")
        {
            q.ranges.push(relative(token != "this", following, today));
            n += 1;
        } else if month.is_some() || season.is_some() {
            let months = season.unwrap_or_else(|| vec![month.unwrap() as u32 + 1]);
            if token == "may" && year_after.is_none() {
                n += 1;
                continue;
            }
            if let Some(y) = year_after {
                q.ranges.extend(months.iter().map(|m| month_span(y, *m)));
                n += 1;
            } else {
                for m in months {
                    if !q.months.contains(&m) {
                        q.months.push(m);
                    }
                }
            }
        } else if let Some(y) = year(token, today) {
            q.ranges
                .push((format!("{y}-01-01"), format!("{}-01-01", y + 1)));
        } else if VIDEO.contains(&token) {
            q.video = true;
        } else if !FILLER.contains(&token) {
            q.words.push(token.to_owned());
        }
        n += 1;
    }
    q.months.sort();
    q
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_places_and_videos() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let q = parse("Photos from Île-de-France in July 2023", today);
        assert_eq!(q.words, ["ile", "de", "france"]);
        assert_eq!(q.ranges, [("2023-07-01".into(), "2023-08-01".into())]);
        let q = parse("beach videos last summer may", today);
        assert!(q.video);
        assert_eq!(q.months, [6, 7, 8]);
        assert_eq!(q.words, ["beach"]);
        let q = parse("winter 2023", today);
        assert_eq!(q.ranges.len(), 3);
        assert_eq!(q.ranges[2], ("2023-12-01".into(), "2024-01-01".into()));
        assert_eq!(
            parse("last month", today).ranges,
            [("2026-11-01".into(), "2026-12-01".into())]
        );
        assert_eq!(
            parse("this week", today).ranges,
            [("2026-12-14".into(), "2026-12-21".into())]
        );
        assert_eq!(
            parse("yesterday", today).ranges,
            [("2026-12-17".into(), "2026-12-18".into())]
        );
    }
}
