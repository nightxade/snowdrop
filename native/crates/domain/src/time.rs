//! Times as people read them.
//!
//! Clock times are written by hand, so that 12 and 24 hour output is the same everywhere. Dates
//! (names and their order) follow a locale. The time zone and the locale are always handed in.
//! Every formatter is total: a value outside the range of dates gives an empty string.

use std::fmt;

use icu_calendar::types::RataDie;
use icu_calendar::{Date, Iso};
use icu_datetime::DateTimeFormatter;
use icu_datetime::fieldsets::{YM, YMD, YMDE};
use icu_datetime::options::YearStyle;
use icu_locale_core::Locale;
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};

use crate::ids::Millis;

pub const MINUTE: Millis = 60_000;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

/// The furthest instant either side of the epoch that has a date.
const MAX_INSTANT: Millis = 8_640_000_000_000_000;

/// The Gregorian calendar, weekdays and time zone rules repeat every 400 years.
const CYCLE: Millis = 146_097 * DAY;

/// The day 1970-01-01, counted from the start of the year 1.
const EPOCH_RATA_DIE: i64 = 719_163;

pub fn is_valid_timestamp(ts: Millis) -> bool {
    (-MAX_INSTANT..=MAX_INSTANT).contains(&ts)
}

/// Whether a sender's claim can be the time a message was sent.
pub fn is_sent_time(ts: Millis) -> bool {
    ts > 0 && ts <= MAX_INSTANT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    H12,
    H24,
}

/// How many cycles to take off an instant to bring it where the time zone library reaches.
fn cycles(ts: Millis) -> i64 {
    // About the year 6000, and well short of the year 10000.
    const LIMIT: Millis = 127_000_000_000_000;
    if ts > LIMIT {
        (ts - LIMIT) / CYCLE + 1
    } else {
        0
    }
}

/// The instant as a clock on the wall in `zone` shows it, in milliseconds since a local epoch.
fn wall_time(ts: Millis, zone: &TimeZone) -> Option<Millis> {
    if !is_valid_timestamp(ts) {
        return None;
    }
    let near = (ts - cycles(ts) * CYCLE).max(Timestamp::MIN.as_millisecond());
    let offset = zone.to_offset(Timestamp::from_millisecond(near).ok()?);
    Some(ts + Millis::from(offset.seconds()) * 1000)
}

/// The local calendar day, counted from the epoch.
fn local_day(ts: Millis, zone: &TimeZone) -> Option<i64> {
    wall_time(ts, zone).map(|wall| wall.div_euclid(DAY))
}

fn date_of_day(day: i64) -> Date<Iso> {
    Date::from_rata_die(RataDie::new(day + EPOCH_RATA_DIE), Iso)
}

/// Year, month (from 1) and day of the month.
pub(crate) fn local_date(ts: Millis, zone: &TimeZone) -> Option<(i32, u8, u8)> {
    let date = date_of_day(local_day(ts, zone)?);
    Some((
        date.year().extended_year(),
        date.month().ordinal,
        date.day_of_month().0,
    ))
}

/// The first instant of a local day. Where the clocks skip midnight, the day starts after the gap.
fn start_of_local_day(day: i64, zone: &TimeZone) -> Option<Millis> {
    let wall = day.checked_mul(DAY)?;
    let shift = cycles(wall) * CYCLE;
    let as_utc = Timestamp::from_millisecond(wall - shift).ok()?;
    let start = zone
        .to_ambiguous_timestamp(Offset::UTC.to_datetime(as_utc))
        .compatible()
        .ok()?;
    Some(start.as_millisecond() + shift)
}

/// The first instant of the local day `ts` is in.
pub fn start_of_day(ts: Millis, zone: &TimeZone) -> Option<Millis> {
    start_of_local_day(local_day(ts, zone)?, zone)
}

/// The first instant of the local month `ts` is in.
pub(crate) fn start_of_month(ts: Millis, zone: &TimeZone) -> Option<Millis> {
    let day = local_day(ts, zone)?;
    let into_month = i64::from(date_of_day(day).day_of_month().0) - 1;
    start_of_local_day(day - into_month, zone)
}

/// `14:02` or `2:02 PM`.
pub fn format_clock(ts: Millis, clock: Clock, zone: &TimeZone) -> String {
    let Some(wall) = wall_time(ts, zone) else {
        return String::new();
    };
    let minutes = wall.rem_euclid(DAY) / MINUTE;
    let (hour, minute) = (minutes / 60, minutes % 60);
    match clock {
        Clock::H24 => format!("{hour:02}:{minute:02}"),
        Clock::H12 => {
            let of_twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
            let half = if hour < 12 { "AM" } else { "PM" };
            format!("{of_twelve}:{minute:02} {half}")
        }
    }
}

/// The local day as `YYYY-MM-DD`, for grouping by day.
pub fn day_key(ts: Millis, zone: &TimeZone) -> String {
    local_date(ts, zone).map_or_else(String::new, |(year, month, day)| {
        format!("{year}-{month:02}-{day:02}")
    })
}

pub fn is_same_day(a: Millis, b: Millis, zone: &TimeZone) -> bool {
    day_key(a, zone) == day_key(b, zone)
}

/// Whole calendar days between two instants, whatever the clocks did in between.
pub fn calendar_days_between(from: Millis, to: Millis, zone: &TimeZone) -> Option<i64> {
    let span = start_of_day(to, zone)? - start_of_day(from, zone)?;
    Some((span + DAY / 2).div_euclid(DAY))
}

#[derive(Debug)]
pub enum DateFormatError {
    UnknownLocale,
    /// No date data for it.
    Unsupported,
}

impl fmt::Display for DateFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownLocale => "not a locale name",
            Self::Unsupported => "no date formats for this locale",
        })
    }
}

impl std::error::Error for DateFormatError {}

/// The dates of one locale in one zone. Building one costs far more than using it.
pub struct DateFormat {
    zone: TimeZone,
    divider: DateTimeFormatter<YMDE>,
    numeric: DateTimeFormatter<YMD>,
    short: DateTimeFormatter<YMD>,
    month: DateTimeFormatter<YM>,
}

impl fmt::Debug for DateFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DateFormat")
            .field("zone", &self.zone)
            .finish_non_exhaustive()
    }
}

impl DateFormat {
    pub fn new(zone: TimeZone, locale: &str) -> Result<Self, DateFormatError> {
        let locale = Locale::try_from_str(locale).map_err(|_| DateFormatError::UnknownLocale)?;
        let unsupported = |_| DateFormatError::Unsupported;
        Ok(Self {
            zone,
            divider: DateTimeFormatter::try_new((&locale).into(), YMDE::long())
                .map_err(unsupported)?,
            numeric: DateTimeFormatter::try_new(
                (&locale).into(),
                YMD::short().with_year_style(YearStyle::Full),
            )
            .map_err(unsupported)?,
            short: DateTimeFormatter::try_new((&locale).into(), YMD::medium())
                .map_err(unsupported)?,
            month: DateTimeFormatter::try_new((&locale).into(), YM::long()).map_err(unsupported)?,
        })
    }

    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }

    fn date(&self, ts: Millis) -> Option<Date<Iso>> {
        local_day(ts, &self.zone).map(date_of_day)
    }

    /// "Tuesday, 29 September 2026" in en-GB.
    pub fn day_divider(&self, ts: Millis) -> String {
        self.date(ts)
            .map_or_else(String::new, |d| self.divider.format(&d).to_string())
    }

    /// The divider's date and the clock, for a tooltip.
    pub fn full(&self, ts: Millis, clock: Clock) -> String {
        if !is_valid_timestamp(ts) {
            return String::new();
        }
        let time = format_clock(ts, clock, &self.zone);
        format!("{} at {time}", self.day_divider(ts))
    }

    /// "Today at 14:02", "Yesterday at 2:02 PM", or "29/09/2026 14:02" in en-GB.
    pub fn message(&self, ts: Millis, now: Millis, clock: Clock) -> String {
        let Some(date) = self.date(ts) else {
            return String::new();
        };
        let time = format_clock(ts, clock, &self.zone);
        match calendar_days_between(ts, now, &self.zone) {
            Some(0) => format!("Today at {time}"),
            Some(1) => format!("Yesterday at {time}"),
            _ => format!("{} {time}", self.numeric.format(&date)),
        }
    }

    /// "just now", "3m ago", "2h ago", "4d ago", then a date.
    pub fn relative(&self, ts: Millis, now: Millis) -> String {
        if !is_valid_timestamp(ts) || !is_valid_timestamp(now) {
            return String::new();
        }
        let ago = now.saturating_sub(ts).max(0);
        match ago {
            _ if ago < MINUTE => "just now".to_owned(),
            _ if ago < HOUR => format!("{}m ago", ago / MINUTE),
            _ if ago < DAY => format!("{}h ago", ago / HOUR),
            _ if ago < 7 * DAY => format!("{}d ago", ago / DAY),
            _ => self
                .date(ts)
                .map_or_else(String::new, |d| self.short.format(&d).to_string()),
        }
    }

    /// "September 2026".
    pub fn month_heading(&self, ts: Millis) -> String {
        self.date(ts)
            .map_or_else(String::new, |d| self.month.format(&d).to_string())
    }
}

fn counted(count: i64, unit: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}

/// How long is left, in its two largest units: "1 week 1 day". Empty when nothing is.
pub fn format_remaining(ms: Millis) -> String {
    const UNITS: [(Millis, &str); 5] = [
        (7 * DAY, "week"),
        (DAY, "day"),
        (HOUR, "hour"),
        (MINUTE, "minute"),
        (1000, "second"),
    ];
    let Some(first) = UNITS.iter().position(|&(size, _)| ms >= size) else {
        return String::new();
    };
    let mut left = ms;
    UNITS
        .iter()
        .skip(first)
        .take(2)
        .filter_map(|&(size, unit)| {
            let count = left / size;
            left %= size;
            (count > 0).then(|| counted(count, unit))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A disappearing-message timer: "1 week", "30 seconds".
pub fn format_duration(seconds: i64) -> String {
    const UNITS: [(i64, &str); 5] = [
        (7 * 86_400, "week"),
        (86_400, "day"),
        (3_600, "hour"),
        (60, "minute"),
        (1, "second"),
    ];
    if seconds <= 0 {
        return "Off".to_owned();
    }
    UNITS
        .iter()
        .find(|&&(size, _)| seconds % size == 0)
        .map_or_else(String::new, |&(size, unit)| counted(seconds / size, unit))
}
