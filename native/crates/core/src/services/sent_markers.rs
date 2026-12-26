//! Sends the backend acknowledged and the history could not record, kept apart from the history:
//! the failure this covers would usually take a marker there too. A message with a marker is
//! completed on the next start and never sent again.

use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use snowdrop_domain::ids::Millis;

use crate::records::{self, Json, Records, Schema};

/// The record is `{SENT_MARKERS_KEY_PREFIX}:{scope}`.
pub const SENT_MARKERS_KEY_PREFIX: &str = "snowdrop.sentMarkers";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SentMarker {
    pub sent_at: Millis,
    pub expires_at: Option<Millis>,
}

/// Nonce to marker.
type Markers = IndexMap<String, SentMarker>;

struct Record(String);

impl Schema for Record {
    type Data = Markers;

    fn key(&self) -> &str {
        &self.0
    }

    fn version(&self) -> u32 {
        1
    }

    fn defaults(&self) -> Markers {
        Markers::new()
    }

    fn parse(&self, data: Json) -> Option<Markers> {
        let time = |value: &Json, key| value.get(key).and_then(Json::as_f64).map(millis);
        let markers = data.as_object()?.iter().filter_map(|(nonce, value)| {
            let marker = SentMarker {
                sent_at: time(value, "sentAt")?,
                expires_at: time(value, "expiresAt"),
            };
            Some((nonce.clone(), marker))
        });
        Some(markers.collect())
    }

    fn write(&self, markers: &Markers) -> Json {
        Json::object(markers.iter().map(|(nonce, marker)| {
            let mut fields = vec![("sentAt", Json::from(marker.sent_at))];
            if let Some(at) = marker.expires_at {
                fields.push(("expiresAt", Json::from(at)));
            }
            (nonce.clone(), Json::object(fields))
        }))
    }
}

/// A stored time; what is not whole was never written by the app.
#[allow(
    clippy::cast_possible_truncation,
    reason = "milliseconds fit, and a fraction is not a time"
)]
fn millis(value: f64) -> Millis {
    value as Millis
}

#[derive(Clone)]
pub struct SentMarkers {
    records: Rc<dyn Records>,
    scope: Rc<dyn Fn() -> String>,
}

impl fmt::Debug for SentMarkers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentMarkers").finish_non_exhaustive()
    }
}

impl SentMarkers {
    pub fn new(records: Rc<dyn Records>, scope: impl Fn() -> String + 'static) -> Self {
        Self {
            records,
            scope: Rc::new(scope),
        }
    }

    fn record(&self) -> Record {
        Record(format!("{SENT_MARKERS_KEY_PREFIX}:{}", (self.scope)()))
    }

    fn load(&self, record: &Record) -> Markers {
        records::load(&*self.records, record).data
    }

    fn save(&self, record: &Record, markers: &Markers) {
        if let Err(error) = records::save(&*self.records, record, markers) {
            log::warn!("could not save the sent markers: {:?}", error.kind);
        }
    }

    pub fn get(&self, nonce: &str) -> Option<SentMarker> {
        self.load(&self.record()).get(nonce).copied()
    }

    pub fn set(&self, nonce: &str, marker: SentMarker) {
        let record = self.record();
        let mut all = self.load(&record);
        all.insert(nonce.to_owned(), marker);
        self.save(&record, &all);
    }

    pub fn clear(&self, nonce: &str) {
        let record = self.record();
        let mut all = self.load(&record);
        if all.shift_remove(nonce).is_none() {
            return;
        }
        if !all.is_empty() {
            self.save(&record, &all);
        } else if let Err(error) = self.records.remove(record.key()) {
            log::warn!("could not remove the sent markers: {:?}", error.kind);
        }
    }
}
