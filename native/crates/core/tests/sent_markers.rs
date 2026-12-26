//! Sends the backend took and the history could not record.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::sent_markers::{SENT_MARKERS_KEY_PREFIX, SentMarker, SentMarkers};

fn markers(records: &Rc<MemoryRecords>) -> SentMarkers {
    SentMarkers::new(Rc::clone(records) as Rc<dyn Records>, || "demo".into())
}

#[test]
fn a_marker_is_remembered_until_cleared_and_the_last_takes_the_record_with_it() {
    let records = Rc::new(MemoryRecords::default());
    let markers = markers(&records);
    let marker = SentMarker {
        sent_at: 5,
        expires_at: None,
    };
    markers.set("n1", marker);
    assert_eq!(markers.get("n1"), Some(marker));
    markers.clear("n1");
    assert_eq!(markers.get("n1"), None);
    assert_eq!(
        records.get(&format!("{SENT_MARKERS_KEY_PREFIX}:demo")),
        None
    );
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Op {
    nonce: String,
    sent_at: Option<i64>,
    expires_at: Option<i64>,
    #[serde(default)]
    clear: bool,
}

#[derive(Debug, Deserialize)]
struct Given {
    start: Option<String>,
    ops: Vec<Op>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    sent_at: i64,
    expires_at: Option<i64>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    stored: Option<String>,
    read: Option<Read>,
}

#[test]
fn the_record_is_the_old_apps_byte_for_byte() {
    let key = format!("{SENT_MARKERS_KEY_PREFIX}:demo");
    common::replay("sent_markers", |given: &Given| -> Vec<After> {
        let records = Rc::new(MemoryRecords::default());
        if let Some(start) = &given.start {
            records.set(&key, start).unwrap();
        }
        let markers = markers(&records);
        let after = |op: &Op| {
            match op.sent_at {
                Some(sent_at) if !op.clear => markers.set(
                    &op.nonce,
                    SentMarker {
                        sent_at,
                        expires_at: op.expires_at,
                    },
                ),
                _ => markers.clear(&op.nonce),
            }
            After {
                stored: records.get(&key),
                read: markers.get(&op.nonce).map(|m| Read {
                    sent_at: m.sent_at,
                    expires_at: m.expires_at,
                }),
            }
        };
        given.ops.iter().map(after).collect()
    });
}
