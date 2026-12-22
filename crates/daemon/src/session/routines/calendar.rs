//! When a schedule comes round next, for systems without systemd.
//!
//! Routines keep systemd's calendar syntax everywhere. `oncalendar` checks and
//! normalizes the text, as in the settings. This module reads that normalized
//! form, whose few shapes are `*`, `a`, `a/step`, `a..b` and `a..b/step`, and
//! finds the next time in it. Times are whole seconds. An hour that the clock
//! skips has no times, and one that it repeats counts once, as in systemd.
//! Pure computation: a schedule that never comes round costs one look at each
//! month until `LAST_YEAR`.
use chrono::{
    DateTime, Datelike, Days, Local, LocalResult, Months, NaiveDate, NaiveDateTime, TimeZone, Utc,
};
use chrono_tz::Tz;

/// The last year that systemd considers.
const LAST_YEAR: i32 = 2199;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The values of one part of a time: first, last and step of each group.
struct Field(Vec<(u32, u32, u32)>);
impl Field {
    /// `backwards` is for days counted from the end of the month, where a step
    /// leads towards the last day, which is 1.
    fn read(text: &str, most: u32, backwards: bool) -> Option<Self> {
        let whole = |v: &str| v.split('.').next()?.parse::<u32>().ok();
        text.split(',')
            .map(|item| {
                if item == "*" {
                    return Some((0, most, 1));
                }
                let (range, step) = match item.split_once('/') {
                    Some((range, step)) => (range, Some(whole(step)?.max(1))),
                    None => (item, None),
                };
                Some(match (range.split_once(".."), step) {
                    (Some((first, last)), step) => (whole(first)?, whole(last)?, step.unwrap_or(1)),
                    (None, None) => (whole(range)?, whole(range)?, 1),
                    (None, Some(step)) if backwards => {
                        let start = whole(range)?;
                        (start.checked_sub(1)? % step + 1, start, step)
                    }
                    (None, Some(step)) => (whole(range)?, most, step),
                })
            })
            .collect::<Option<_>>()
            .map(Self)
    }
    fn has(&self, value: u32) -> bool {
        self.0.iter().any(|(first, last, step)| {
            (*first..=*last).contains(&value) && (value - first).is_multiple_of(*step)
        })
    }
    fn of(&self, most: u32) -> impl Iterator<Item = u32> {
        (0..=most).filter(|value| self.has(*value))
    }
}

pub(super) struct Calendar {
    days: [bool; 7],
    year: Field,
    month: Field,
    day: Field,
    from_end: bool,
    time: [Field; 3],
    zone: Option<Tz>,
}
impl Calendar {
    /// `None` for a text that is no schedule or names an unknown time zone.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.parse::<oncalendar::CalendarEvent>().ok()?.to_string();
        let mut parts = text.split(' ').peekable();
        let named = |part: &&str| part.starts_with(|c: char| c.is_ascii_alphabetic());
        let days = parts.next_if(named).map_or(Some([true; 7]), weekdays)?;
        let date = parts.next()?;
        let time: Vec<&str> = parts.next()?.split(':').collect();
        let zone = match parts.next() {
            Some(name) => Some(name.parse().ok()?),
            None => None,
        };
        let (year, rest) = date.split_once('-')?;
        let from_end = rest.contains('~');
        let (month, day) = rest.split_once(['-', '~'])?;
        let [hour, minute, second] = time[..] else {
            return None;
        };
        Some(Self {
            days,
            year: Field::read(year, LAST_YEAR as u32, false)?,
            month: Field::read(month, 12, false)?,
            day: Field::read(day, 31, from_end)?,
            from_end,
            time: [
                Field::read(hour, 23, false)?,
                Field::read(minute, 59, false)?,
                Field::read(second, 59, false)?,
            ],
            zone,
        })
    }
    /// The first time later than `after`.
    pub fn next(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match &self.zone {
            Some(zone) => self.search(zone, after),
            None => self.search(&Local, after),
        }
    }
    fn search<Z: TimeZone>(&self, zone: &Z, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let start = after.with_timezone(zone).naive_local();
        let mut date = start.date();
        while date.year() <= LAST_YEAR {
            if !self.year.has(date.year() as u32) || !self.month.has(date.month()) {
                date = date.with_day(1)?.checked_add_months(Months::new(1))?;
                continue;
            }
            if self.on(date) {
                let found = self
                    .times(date)
                    .filter(|time| *time > start)
                    .find_map(|time| instant(zone, time, after));
                if found.is_some() {
                    return found;
                }
            }
            date = date.checked_add_days(Days::new(1))?;
        }
        None
    }
    fn on(&self, date: NaiveDate) -> bool {
        let day = if self.from_end {
            u32::from(date.num_days_in_month()) - date.day() + 1
        } else {
            date.day()
        };
        self.days[date.weekday().num_days_from_monday() as usize] && self.day.has(day)
    }
    fn times(&self, date: NaiveDate) -> impl Iterator<Item = NaiveDateTime> {
        let [hours, minutes, seconds] = &self.time;
        hours.of(23).flat_map(move |hour| {
            minutes.of(59).flat_map(move |minute| {
                seconds
                    .of(59)
                    .filter_map(move |second| date.and_hms_opt(hour, minute, second))
            })
        })
    }
}
fn weekdays(text: &str) -> Option<[bool; 7]> {
    let mut days = [false; 7];
    let place = |name: &str| DAYS.iter().position(|day| *day == name);
    for part in text.split(',') {
        let (first, last) = part.split_once("..").unwrap_or((part, part));
        days.get_mut(place(first)?..=place(last)?)?.fill(true);
    }
    Some(days)
}
fn instant<Z: TimeZone>(
    zone: &Z,
    time: NaiveDateTime,
    after: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let found = match zone.from_local_datetime(&time) {
        LocalResult::None => return None,
        LocalResult::Single(t) => vec![t.to_utc()],
        LocalResult::Ambiguous(a, b) => vec![a.to_utc(), b.to_utc()],
    };
    found.into_iter().filter(|t| *t > after).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected times are those of `systemd-analyze calendar --base-time`.
    #[test]
    fn the_next_times_are_those_of_systemd() {
        for (schedule, base, expected) in [
            ("daily UTC", "2026-12-22 21:00", "2026-12-23 00:00"),
            ("*-*-* 07:30 UTC", "2026-12-22 07:30", "2026-12-23 07:30"),
            ("Mon..Fri 08:30 UTC", "2026-12-25 09:00", "2026-12-28 08:30"),
            ("Sat,Sun *:0/20 UTC", "2026-12-27 23:45", "2027-01-02 00:00"),
            ("*-*-01 09:00 UTC", "2026-12-22 00:00", "2027-01-01 09:00"),
            ("Mon *-05~07/1 UTC", "2026-12-22 00:00", "2027-05-31 00:00"),
            ("*-02~01 12:00 UTC", "2027-03-01 00:00", "2028-02-29 12:00"),
            ("*-02-29 UTC", "2026-12-22 00:00", "2028-02-29 00:00"),
            ("8..16/4:15 UTC", "2026-12-22 12:15", "2026-12-22 16:15"),
            ("quarterly UTC", "2026-12-22 00:00", "2027-01-01 00:00"),
            // The clock skips this hour on 14 March 2027 and repeats it on 7 November.
            (
                "02:30 America/Chicago",
                "2027-03-13 09:00",
                "2027-03-15 07:30",
            ),
            (
                "01:30 America/Chicago",
                "2027-11-07 00:00",
                "2027-11-07 06:30",
            ),
            (
                "01:30 America/Chicago",
                "2027-11-07 06:30",
                "2027-11-08 07:30",
            ),
        ] {
            let at = |text: &str| {
                let time = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
                time.and_utc()
            };
            let calendar = Calendar::read(schedule).unwrap();
            assert_eq!(calendar.next(at(base)), Some(at(expected)), "{schedule}");
        }
    }
    #[test]
    fn a_schedule_without_a_next_time_ends() {
        let now = Utc::now();
        let past = Calendar::read("2020-01-01 UTC").unwrap();
        let never = Calendar::read("*-02-30 UTC").unwrap();
        assert!(past.next(now).is_none() && never.next(now).is_none());
        assert!(Calendar::read("whenever").is_none());
        assert!(Calendar::read("daily Nowhere/Bogus").is_none());
        // Without a zone the clock of this computer counts.
        let next = Calendar::read("*:*").unwrap().next(now).unwrap();
        assert!(next > now && (next - now).num_seconds() <= 60);
    }
}
