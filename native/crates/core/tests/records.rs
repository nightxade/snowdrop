//! Versioned records, against what the TypeScript loads and writes, and the store binding.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde::Deserialize;
use snowdrop_core::records::{
    Json, MemoryRecords, Records, Rejected, Schema, backup_key, bind, load, save,
};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind, Result, Store};

#[derive(Clone, Debug, PartialEq)]
struct Data {
    name: String,
    size: f64,
}

struct Test;

impl Schema for Test {
    type Data = Data;

    fn key(&self) -> &'static str {
        "test"
    }

    fn version(&self) -> u32 {
        2
    }

    fn defaults(&self) -> Data {
        data("default", 10.0)
    }

    fn migrate(&self, to: u32, old: Json) -> Json {
        match old.as_object() {
            Some(fields) if to == 2 => Json::object(
                fields
                    .get("title")
                    .map(|title| ("name", title.clone()))
                    .into_iter()
                    .chain([("size", Json::from(12))]),
            ),
            _ => old,
        }
    }

    fn parse(&self, stored: Json) -> Option<Data> {
        Some(data(
            stored.get("name")?.as_str()?,
            stored.get("size")?.as_f64()?,
        ))
    }

    fn write(&self, data: &Data) -> Json {
        Json::object([
            ("name", Json::from(data.name.as_str())),
            ("size", Json::from(data.size)),
        ])
    }
}

fn data(name: &str, size: f64) -> Data {
    Data {
        name: name.to_owned(),
        size,
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Loaded {
    written: String,
    backed_up: bool,
}

#[test]
fn records_load_and_write_as_the_typescript_ones_do() {
    common::replay("stores_records", |stored: &Option<String>| {
        let records = MemoryRecords::default();
        if let Some(stored) = stored {
            records.set("test", stored).expect("room");
        }
        let loaded = load(&records, &Test);
        let backup = records.get(&backup_key("test"));
        assert_eq!(backup.is_some(), loaded.rejected.is_some());
        if backup.is_some() {
            assert_eq!(&backup, stored, "the copy is the record as it was");
        }
        save(&records, &Test, &loaded.data).expect("room");
        Loaded {
            written: records.get("test").expect("written"),
            backed_up: backup.is_some(),
        }
    });
}

/// Half a surrogate pair cannot be held in a Rust string: it reads as U+FFFD.
#[test]
fn half_a_surrogate_pair_does_not_lose_the_record() {
    let records = MemoryRecords::from([("test", r#"{"v":2,"data":{"name":"a\ud800","size":1}}"#)]);
    let loaded = load(&records, &Test);
    assert_eq!(loaded.data, data("a\u{fffd}", 1.0));
    assert_eq!(loaded.rejected, None);
    let kept = MemoryRecords::from([(
        "test",
        r#"{"v":2,"data":{"name":"\\ud800 \ud83d\ude00","size":1}}"#,
    )]);
    assert_eq!(load(&kept, &Test).data, data("\\ud800 \u{1f600}", 1.0));
}

#[test]
fn what_was_refused_is_named() {
    let why = |stored: &str| load(&MemoryRecords::from([("test", stored)]), &Test).rejected;
    assert_eq!(why("{nope"), Some(Rejected::Syntax));
    assert_eq!(why("[]"), Some(Rejected::Unrecognised));
    assert_eq!(why(r#"{"v":9,"data":{}}"#), Some(Rejected::Newer(9)));
    assert_eq!(why(r#"{"v":2,"data":{}}"#), Some(Rejected::Invalid));
    assert_eq!(why(r#"{"v":2,"data":{"name":"a","size":1}}"#), None);
}

#[test]
fn unknown_values_keep_their_order_and_form() {
    let text = r#"{"b":1,"a":[1.5,-2,"é\u0001",true,null],"c":{"z":0,"y":1e-7}}"#;
    let value = Json::parse(text).expect("json");
    assert_eq!(value.to_string(), text);
}

/// Records that refuse every write while `full`.
#[derive(Default)]
struct Quota {
    held: MemoryRecords,
    full: Cell<bool>,
    writes: Cell<u32>,
}

impl Records for Quota {
    fn get(&self, key: &str) -> Option<String> {
        self.held.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        if self.full.get() {
            return Err(Error::new(ErrorKind::Io, "full"));
        }
        self.writes.set(self.writes.get() + 1);
        self.held.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.held.remove(key)
    }

    fn keys(&self) -> Vec<String> {
        self.held.keys()
    }
}

struct Bound {
    records: Rc<Quota>,
    store: Store<(Data, u32)>,
    failures: Rc<RefCell<Vec<ErrorKind>>>,
}

fn bound() -> (
    Bound,
    impl Fn(Option<&TestRuntime>) -> snowdrop_core::records::Binding,
) {
    let bound = Bound {
        records: Rc::default(),
        store: Store::new((data("a", 1.0), 0)),
        failures: Rc::default(),
    };
    let (records, store, failures) = (
        Rc::clone(&bound.records),
        bound.store.clone(),
        Rc::clone(&bound.failures),
    );
    let binding = move |debounce: Option<&TestRuntime>| {
        let failures = Rc::clone(&failures);
        bind(
            &store,
            Rc::clone(&records) as Rc<dyn Records>,
            Test,
            |state| state.0.clone(),
            debounce.map(|t| (t.runtime.clone(), Duration::from_millis(300))),
            move |e| failures.borrow_mut().push(e.kind),
        )
    };
    (bound, binding)
}

impl Bound {
    fn name(&self, name: &str) {
        self.store.update(|s| name.clone_into(&mut s.0.name));
    }

    fn stored(&self) -> Option<String> {
        self.records.get("test")?;
        Some(load(&*self.records, &Test).data.name)
    }
}

#[test]
fn a_store_is_written_only_when_its_record_changes_and_not_after_the_binding_goes() {
    let (bound, bind) = bound();
    let binding = bind(None);
    bound.store.update(|s| s.1 = 1);
    assert_eq!(bound.records.writes.get(), 0);
    bound.name("b");
    assert_eq!(bound.records.writes.get(), 1);
    drop(binding);
    bound.name("c");
    assert_eq!(bound.stored().as_deref(), Some("b"));
}

#[test]
fn bursts_are_one_write_and_dropping_the_binding_flushes() {
    let mut time = TestRuntime::starting_at(0);
    let (bound, bind) = bound();
    let binding = bind(Some(&time));
    for name in ["n0", "n1", "n2"] {
        bound.name(name);
        time.advance(Duration::from_millis(200));
    }
    assert_eq!(
        bound.records.writes.get(),
        0,
        "each change starts the wait over"
    );
    time.advance(Duration::from_millis(100));
    assert_eq!(bound.records.writes.get(), 1);
    assert_eq!(bound.stored().as_deref(), Some("n2"));
    bound.name("last");
    drop(binding);
    assert_eq!(bound.stored().as_deref(), Some("last"));
    time.advance(Duration::from_secs(1));
    assert_eq!(bound.records.writes.get(), 2);
}

#[test]
fn a_refused_write_is_reported_and_kept_for_the_next_flush() {
    let (bound, bind) = bound();
    let binding = bind(None);
    bound.records.full.set(true);
    bound.name("old");
    bound.name("new");
    assert_eq!(*bound.failures.borrow(), [ErrorKind::Io, ErrorKind::Io]);
    assert_eq!(binding.flush().map_err(|e| e.kind), Err(ErrorKind::Io));
    bound.records.full.set(false);
    assert!(binding.flush().is_ok());
    assert_eq!(bound.stored().as_deref(), Some("new"));
    assert!(binding.flush().is_ok());
    assert_eq!(bound.records.writes.get(), 1);
    bound.records.full.set(true);
    bound.name("never");
    drop(binding);
    assert_eq!(bound.failures.borrow().len(), 4);
}
