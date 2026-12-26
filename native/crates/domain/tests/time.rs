//! Times, dates, search ranking, colours, grouping and the gallery answer as the TypeScript does.

mod common;

use std::collections::BTreeSet;

use common::replay;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use snowdrop_domain::color::{avatar_hue_index, color_for_id, initials_for};
use snowdrop_domain::fuzzy::{fuzzy_filter, fuzzy_match};
use snowdrop_domain::gallery::{
    GalleryItem, GalleryKind, gallery_items_of, group_gallery_by_date, has_gallery_items,
};
use snowdrop_domain::group_messages::{GroupOptions, group_messages};
use snowdrop_domain::time::{
    Clock, DateFormat, calendar_days_between, day_key, format_clock, format_duration,
    format_remaining, is_same_day, is_sent_time, is_valid_timestamp,
};
use snowdrop_domain::{ContactId, Message, Seq};

fn zone(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn clock(h24: bool) -> Clock {
    if h24 { Clock::H24 } else { Clock::H12 }
}

fn value<T: Serialize>(it: T) -> Value {
    serde_json::to_value(it).expect("plain data")
}

#[derive(Debug, Deserialize)]
struct Moment {
    zone: String,
    ts: i64,
    now: i64,
    h24: bool,
}

#[test]
fn clocks_and_days_are_the_same() {
    replay("clock", |it: &Moment| {
        let zone = zone(&it.zone);
        json!({
            "clock": format_clock(it.ts, clock(it.h24), &zone),
            "day": day_key(it.ts, &zone),
            "same": is_same_day(it.ts, it.now, &zone),
            "days": calendar_days_between(it.ts, it.now, &zone),
        })
    });
}

#[derive(Debug, Deserialize)]
struct Dated {
    zone: String,
    locale: String,
    ts: i64,
    now: i64,
    h24: bool,
}

#[derive(Debug, Deserialize)]
struct Dates {
    divider: String,
    full: String,
    message: String,
    relative: String,
}

/// Where the date data does not give what JavaScript shows. ICU4X chooses a date's pattern by
/// length, JavaScript by the fields asked for, so some locales pad a number, or write a short month
/// as a number. `full` follows `divider`.
const KNOWN_DIFFERENCES: &[(&str, &str)] = &[
    ("ar-EG", "relative"),
    ("ar-SA", "relative"),
    ("cs-CZ", "message"),
    ("da-DK", "divider"),
    ("da-DK", "message"),
    ("de-CH", "message"),
    ("de-CH", "relative"),
    ("de-DE", "message"),
    ("de-DE", "relative"),
    ("en-IN", "message"),
    ("en-IN", "relative"),
    ("es-MX", "message"),
    ("fa-IR", "divider"),
    ("id-ID", "message"),
    ("ja-JP", "message"),
    ("ja-JP", "relative"),
    ("ko-KR", "relative"),
    ("nb-NO", "message"),
    ("nl-NL", "message"),
    ("pl-PL", "message"),
    ("pt-PT", "divider"),
    ("pt-PT", "relative"),
    ("ru-RU", "divider"),
    ("ru-RU", "relative"),
    ("tr-TR", "message"),
    ("uk-UA", "divider"),
    ("uk-UA", "relative"),
    ("vi-VN", "message"),
];

#[test]
fn dates_read_the_same() {
    #[derive(Deserialize)]
    struct Case {
        input: Dated,
        output: Dates,
    }
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("golden/dates.json")).expect("a golden file");
    let mut differing = BTreeSet::new();
    for Case { input: it, output } in &cases {
        let format = DateFormat::new(zone(&it.zone), &it.locale).expect("a locale");
        let got = Dates {
            divider: format.day_divider(it.ts),
            full: format.full(it.ts, clock(it.h24)),
            message: format.message(it.ts, it.now, clock(it.h24)),
            relative: format.relative(it.ts, it.now),
        };
        let fields = [
            ("divider", &got.divider, &output.divider),
            ("full", &got.full, &output.full),
            ("message", &got.message, &output.message),
            ("relative", &got.relative, &output.relative),
        ];
        for (field, got, want) in fields {
            if got == want {
                continue;
            }
            let listed = if field == "full" { "divider" } else { field };
            assert!(
                KNOWN_DIFFERENCES.contains(&(it.locale.as_str(), listed)),
                "{field}: {got:?} is not {want:?} for {it:?}"
            );
            differing.insert((it.locale.as_str(), listed));
        }
    }
    let known: BTreeSet<_> = KNOWN_DIFFERENCES.iter().copied().collect();
    assert_eq!(differing, known, "a listed difference is gone");
}

#[test]
fn spans_of_time_are_the_same() {
    replay("duration", |&seconds: &i64| format_duration(seconds));
    replay("remaining", |&ms: &i64| format_remaining(ms));
    replay(
        "timestamp_checks",
        |&ts: &i64| json!({ "valid": is_valid_timestamp(ts), "sent": is_sent_time(ts) }),
    );
}

#[derive(Debug, PartialEq, Deserialize)]
struct Match {
    score: f64,
    indices: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct Filtering {
    query: String,
    items: Vec<String>,
}

#[test]
fn fuzzy_matching_scores_the_same() {
    replay("fuzzy", |(query, candidate): &(String, String)| {
        fuzzy_match(query, candidate).map(|m| Match {
            score: m.score,
            indices: m.indices,
        })
    });
    replay("fuzzy_filter", |it: &Filtering| {
        fuzzy_filter(&it.query, &it.items, String::as_str)
            .into_iter()
            .map(|(item, _)| item.clone())
            .collect::<Vec<_>>()
    });
}

#[test]
fn colours_and_initials_are_the_same() {
    replay(
        "color",
        |id: &String| json!({ "hue": avatar_hue_index(id), "color": color_for_id(id) }),
    );
    replay("initials", |name: &String| initials_for(name));
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    gap_ms: Option<i64>,
    read_cursor: Option<Seq>,
    self_id: Option<ContactId>,
}

#[derive(Debug, Deserialize)]
struct Timeline {
    zone: String,
    messages: Vec<Message>,
    options: Options,
}

#[test]
fn messages_group_the_same() {
    replay("group_messages", |it: &Timeline| {
        let defaults = GroupOptions::default();
        let options = GroupOptions {
            gap_ms: it.options.gap_ms.unwrap_or(defaults.gap_ms),
            read_cursor: it.options.read_cursor,
            self_id: it.options.self_id.as_ref(),
        };
        value(group_messages(&it.messages, &options, &zone(&it.zone)))
    });
}

#[derive(Debug, Deserialize)]
struct Gallery {
    zone: String,
    now: i64,
    locale: String,
    kind: GalleryKind,
    messages: Vec<Message>,
}

#[test]
fn the_gallery_is_the_same() {
    replay("gallery", |it: &Gallery| {
        let format = DateFormat::new(zone(&it.zone), &it.locale).expect("a locale");
        let items: Vec<GalleryItem<'_>> = it
            .messages
            .iter()
            .flat_map(|m| gallery_items_of(m, it.kind))
            .collect();
        let keys: Vec<String> = items.iter().map(|i| i.key.clone()).collect();
        let sections: Vec<Value> = group_gallery_by_date(items, it.now, &format)
            .into_iter()
            .map(|s| {
                json!({
                    "key": s.key(),
                    "kind": s.kind,
                    "label": s.label,
                    "items": s.items.iter().map(|i| &i.key).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({
            "has": it.messages.iter().map(|m| has_gallery_items(m, it.kind)).collect::<Vec<_>>(),
            "keys": keys,
            "sections": sections,
        })
    });
}
