//! Search: what matches, in what order, and how a long scan behaves.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::*;
use serde_json::json;
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{ContactId, Message};
use snowdrop_history::{Batch, History, HistoryError, Progress, Scan, Search};

fn find(h: &mut History, query: &str, in_chat: Option<&str>, limit: usize) -> Vec<Message> {
    let c = in_chat.map(chat);
    let search = Search {
        conversation: c.as_ref(),
        limit,
        name_for: None,
    };
    h.search(query, search, &mut Scan::default()).unwrap()
}

#[test]
fn searches_bodies_newest_first_optionally_in_one_chat() {
    let mut h = History::in_memory().unwrap();
    add(
        &mut h,
        vec![
            text(B, "y", 77, "Lunch at noon?"),
            text(A, "y", 78, "lunch was great"),
        ],
    );
    assert_eq!(
        bodies(&find(&mut h, "LUNCH", None, 10)),
        ["lunch was great", "Lunch at noon?"]
    );
    assert_eq!(
        bodies(&find(&mut h, "lunch noon", None, 10)),
        ["Lunch at noon?"]
    );
    assert_eq!(
        bodies(&find(&mut h, "lunch", Some(B), 10)),
        ["Lunch at noon?"]
    );
    assert!(find(&mut h, "  ", None, 10).is_empty());
    assert!(find(&mut h, "lunch", None, 0).is_empty());
}

#[test]
fn ignores_case_diacritics_and_composition() {
    let mut h = History::in_memory().unwrap();
    add(
        &mut h,
        vec![
            text(A, "y", 81, "Caf\u{e9} and r\u{e9}sum\u{e9}"),
            text(B, "y", 82, "cafe\u{301} with re\u{301}sume\u{301}"),
        ],
    );
    for query in [
        "cafe",
        "CAF\u{c9}",
        "cafe\u{301}",
        "resume",
        "r\u{e9}sum\u{e9}",
    ] {
        assert_eq!(sent(&find(&mut h, query, None, 5)), [82, 81], "{query}");
    }
    assert!(find(&mut h, "caff", None, 5).is_empty());
}

#[test]
fn finds_a_mention_by_the_name_it_shows() {
    let mut h = History::in_memory().unwrap();
    let fields = json!({ "body": "hey \u{fffc} about lunchtime",
        "ranges": [{ "start": 4, "length": 1, "mentionId": "jun" }] });
    add(&mut h, vec![msg(A, "y", 80, fields)]);
    let name = |id: &ContactId| {
        if id.as_str() == "jun" {
            "Juniper Hale".to_owned()
        } else {
            id.to_string()
        }
    };
    let a = chat(A);
    for query in ["juniper", "@Juniper", "hale lunchtime", "@juniper hale"] {
        for conversation in [None, Some(&a)] {
            let search = Search {
                conversation,
                limit: 5,
                name_for: Some(&name),
            };
            let found = h.search(query, search, &mut Scan::default()).unwrap();
            assert_eq!(sent(&found), [80], "{query}");
        }
    }
    assert!(find(&mut h, "juniper", None, 5).is_empty());
    assert_eq!(sent(&find(&mut h, "lunchtime", None, 5)), [80]);
}

#[test]
fn orders_across_chats_by_send_time_and_within_one_by_arrival() {
    let mut h = History::in_memory().unwrap();
    put(&mut h, text(A, "y", 500, "old needle"));
    put(&mut h, text(B, "y", 900, "recent needle"));
    put(&mut h, text(A, "y", 100, "older needle"));
    assert_eq!(sent(&find(&mut h, "needle", None, 10)), [900, 500, 100]);
    assert_eq!(sent(&find(&mut h, "needle", None, 2)), [900, 500]);
    assert_eq!(sent(&find(&mut h, "needle", Some(A), 10)), [100, 500]);
}

#[test]
fn matches_a_polls_question_not_its_options() {
    let mut h = History::in_memory().unwrap();
    let poll = json!({ "question": "Where shall we eat?", "options": ["Pizzeria", "Noodles"],
        "allowMultiple": false, "votes": [] });
    add(&mut h, vec![msg(B, "y", 79, json!({ "poll": poll }))]);
    assert_eq!(find(&mut h, "eat", None, 5).len(), 1);
    assert!(find(&mut h, "pizzeria", None, 5).is_empty());
}

#[test]
fn leaves_out_deleted_messages_and_system_lines() {
    let mut h = History::in_memory().unwrap();
    add(
        &mut h,
        vec![
            msg(A, "y", 1, json!({ "body": "needle", "deleted": true })),
            msg(A, "y", 2, json!({ "body": "needle", "kind": "system" })),
        ],
    );
    assert!(find(&mut h, "needle", None, 5).is_empty());
}

/// `count` messages over four chats, every `every`th holding the needle.
fn many(count: i64, every: i64) -> History {
    let mut h = History::in_memory().unwrap();
    let batch = (0..count)
        .map(|i| {
            let word = if i % every == 0 { "needle" } else { "filler" };
            text(
                &format!("group:c{}", i % 4),
                "z",
                1000 + i,
                &format!("{word} {i}"),
            )
        })
        .collect();
    add(&mut h, batch);
    h
}

fn reported(h: &mut History, query: &str, search: Search<'_>) -> (Vec<Message>, Vec<Vec<String>>) {
    let mut partials = Vec::new();
    let mut scan = Scan::default().on_progress(|p| {
        if let Progress::Matches(found) = p {
            partials.push(found.iter().map(|m| m.body.clone()).collect());
        }
    });
    let found = h.search(query, search, &mut scan).unwrap();
    drop(scan);
    (found, partials)
}

#[test]
fn streams_matches_as_slices_finish() {
    let mut h = many(1500, 600);
    let search = Search {
        limit: 2,
        ..Search::default()
    };
    let (found, partials) = reported(&mut h, "needle", search);
    assert_eq!(bodies(&found), ["needle 1200", "needle 600"]);
    // The newest match sits in the first slice: reported before the scan ends.
    assert_eq!(partials[0], ["needle 1200"]);
    assert_eq!(
        partials.len(),
        3,
        "one for each slice with a match, as the TypeScript does"
    );
}

#[test]
fn keeps_a_later_sent_match_from_an_older_slice() {
    let mut h = many(1500, 10_000);
    let late = text("group:c1", "z", 9_999_999, "needle imported late");
    h.upsert_many(vec![late], Batch::Older, merge_duplicate)
        .unwrap();
    for i in 1..=3 {
        put(
            &mut h,
            text("group:c1", "z", 5000 + i, &format!("needle recent {i}")),
        );
    }
    assert_eq!(
        bodies(&find(&mut h, "needle", None, 2)),
        ["needle imported late", "needle recent 3"]
    );
}

#[test]
fn a_scoped_search_stops_at_its_limit_and_stays_ordered() {
    let mut h = many(1500, 300);
    let found = find(&mut h, "needle", Some("group:c0"), 10);
    assert_eq!(
        bodies(&found),
        [
            "needle 1200",
            "needle 900",
            "needle 600",
            "needle 300",
            "needle 0"
        ]
    );
    let c = chat("group:c0");
    let search = Search {
        conversation: Some(&c),
        limit: 2,
        name_for: None,
    };
    let (found, partials) = reported(&mut h, "needle", search);
    assert_eq!(bodies(&found), ["needle 1200", "needle 900"]);
    assert!(partials.is_empty(), "the first slice already had both");
}

#[test]
fn abandons_a_scan_when_asked_before_or_during_it() {
    let mut h = many(1500, 600);
    let flag = Arc::new(AtomicBool::new(true));
    let search = Search {
        limit: 10,
        ..Search::default()
    };
    let result = h.search("absent", search, &mut Scan::new(flag.clone()));
    assert!(matches!(result, Err(HistoryError::Cancelled)));

    flag.store(false, Ordering::Relaxed);
    let mut reports = 0;
    let from_elsewhere = flag.clone();
    let mut scan = Scan::new(flag.clone()).on_progress(|_| {
        reports += 1;
        let flag = from_elsewhere.clone();
        std::thread::spawn(move || flag.store(true, Ordering::Relaxed))
            .join()
            .unwrap();
    });
    let result = h.search("needle", search, &mut scan);
    assert!(matches!(result, Err(HistoryError::Cancelled)));
    drop(scan);
    assert_eq!(reports, 1);
}
