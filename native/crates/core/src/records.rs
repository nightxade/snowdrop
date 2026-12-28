//! Small state kept as versioned JSON records: `{"v": 2, "data": ...}` under a key.
//!
//! The text is exactly what the old app wrote, so that its data can be moved over. Old versions
//! are migrated one step at a time. A record that cannot be used gives the defaults, and a copy of
//! it is kept so that a downgrade or a fix can recover it.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexMap;

use crate::emitter::{Emitter, Subscription};
use crate::error::{Error, Result};
use crate::runtime::{Runtime, Timer};
use crate::store::Store;

mod json;
mod kept;

pub use json::Json;
pub use kept::KeptRecords;

/// Where records are held: memory that something else fills at start and writes through.
pub trait Records {
    fn get(&self, key: &str) -> Option<String>;
    /// Fails when storage refuses the write.
    fn set(&self, key: &str, value: &str) -> Result<()>;
    fn remove(&self, key: &str) -> Result<()>;
    /// In the order first written.
    fn keys(&self) -> Vec<String>;
    /// Waits until everything set so far is really stored, where that takes time.
    fn stored(&self) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(ready(Ok(())))
    }
    /// Tells of writes that failed after [`Records::set`] had taken them, if there can be any.
    fn failures(&self) -> Option<&Emitter<Error>> {
        None
    }
}

/// Records that only last as long as the process.
#[derive(Default)]
pub struct MemoryRecords(RefCell<IndexMap<String, String>>);

impl fmt::Debug for MemoryRecords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryRecords").finish_non_exhaustive()
    }
}

impl<const N: usize> From<[(&str, &str); N]> for MemoryRecords {
    fn from(records: [(&str, &str); N]) -> Self {
        Self(RefCell::new(
            records
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        ))
    }
}

impl Records for MemoryRecords {
    fn get(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.0.borrow_mut().insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.0.borrow_mut().shift_remove(key);
        Ok(())
    }

    fn keys(&self) -> Vec<String> {
        self.0.borrow().keys().cloned().collect()
    }
}

/// How one kind of record is read and written.
pub trait Schema {
    type Data;

    fn key(&self) -> &str;
    fn version(&self) -> u32;
    fn defaults(&self) -> Self::Data;

    /// Upgrades data of version `to - 1` to version `to`.
    fn migrate(&self, _to: u32, data: Json) -> Json {
        data
    }

    /// Reads migrated data, repairing what it can; `None` rejects it.
    fn parse(&self, data: Json) -> Option<Self::Data>;

    fn write(&self, data: &Self::Data) -> Json;
}

/// Why a stored record was not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// Not JSON.
    Syntax,
    /// JSON, but not a record.
    Unrecognised,
    /// Written by a newer version of the app.
    Newer(u64),
    /// The schema would not take it.
    Invalid,
}

#[derive(Debug)]
pub struct Loaded<T> {
    pub data: T,
    /// Set when the defaults stand in for a record, which is then under [`backup_key`].
    pub rejected: Option<Rejected>,
}

/// Where a record that could not be used is kept.
pub fn backup_key(key: &str) -> String {
    format!("{key}.backup")
}

pub fn load<S: Schema>(records: &dyn Records, schema: &S) -> Loaded<S::Data> {
    let Some(raw) = records.get(schema.key()) else {
        return Loaded {
            data: schema.defaults(),
            rejected: None,
        };
    };
    match decode(schema, &raw) {
        Ok(data) => Loaded {
            data,
            rejected: None,
        },
        Err(rejected) => {
            // With no room for the copy there is nothing safer left to do.
            let _ = records.set(&backup_key(schema.key()), &raw);
            Loaded {
                data: schema.defaults(),
                rejected: Some(rejected),
            }
        }
    }
}

/// The largest whole number the old app kept exact.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn decode<S: Schema>(schema: &S, raw: &str) -> Result<S::Data, Rejected> {
    let envelope = Json::parse(raw).ok_or(Rejected::Syntax)?;
    let (mut envelope, version) = match envelope {
        Json::Object(fields) => {
            let version = fields.get("v").and_then(Json::as_f64);
            (fields, version)
        }
        _ => return Err(Rejected::Unrecognised),
    };
    // Anything but a whole number from 0 is corrupt, and would upset the migration loop.
    let version = version
        .filter(|v| v.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(v))
        .ok_or(Rejected::Unrecognised)?;
    let mut data = envelope
        .shift_remove("data")
        .ok_or(Rejected::Unrecognised)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole and in range, checked above"
    )]
    let version = version as u64;
    if version > u64::from(schema.version()) {
        return Err(Rejected::Newer(version));
    }
    let first = u32::try_from(version).map_err(|_| Rejected::Unrecognised)?;
    for to in first + 1..=schema.version() {
        data = schema.migrate(to, data);
    }
    schema.parse(data).ok_or(Rejected::Invalid)
}

/// The text of a record.
pub fn encode<S: Schema>(schema: &S, data: &S::Data) -> String {
    Json::object([
        ("v", Json::from(schema.version())),
        ("data", schema.write(data)),
    ])
    .to_string()
}

pub fn save<S: Schema>(records: &dyn Records, schema: &S, data: &S::Data) -> Result<()> {
    records.set(schema.key(), &encode(schema, data))
}

struct Bound<S: Schema> {
    records: Rc<dyn Records>,
    schema: S,
    /// The change not yet written.
    pending: RefCell<Option<S::Data>>,
    timer: RefCell<Option<Timer>>,
    debounce: Option<(Runtime, Duration)>,
    on_error: Box<dyn Fn(&Error)>,
}

trait Flush {
    fn flush(&self) -> Result<()>;
    fn flush_quietly(&self);
}

impl<S: Schema> Flush for Bound<S> {
    fn flush(&self) -> Result<()> {
        self.timer.take();
        let Some(data) = self.pending.take() else {
            return Ok(());
        };
        let written = save(&*self.records, &self.schema, &data);
        if written.is_err() {
            // Kept for the next flush, unless a newer change has come in meanwhile.
            self.pending.borrow_mut().get_or_insert(data);
        }
        written
    }

    fn flush_quietly(&self) {
        if let Err(error) = self.flush() {
            (self.on_error)(&error);
        }
    }
}

impl<S: Schema + 'static> Bound<S> {
    fn changed(this: &Rc<Self>, data: S::Data) {
        this.pending.replace(Some(data));
        match &this.debounce {
            None => this.flush_quietly(),
            Some((runtime, wait)) => {
                let weak: Weak<Self> = Rc::downgrade(this);
                let timer = runtime.after(*wait, move || {
                    if let Some(bound) = weak.upgrade() {
                        bound.flush_quietly();
                    }
                });
                this.timer.replace(Some(timer));
            }
        }
    }
}

/// Keeps a record in step with a store until dropped, which writes what is left.
#[must_use = "dropping it stops the writing"]
pub struct Binding {
    watch: Option<Subscription>,
    bound: Rc<dyn Flush>,
}

impl fmt::Debug for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Binding").finish_non_exhaustive()
    }
}

impl Binding {
    /// Writes a pending change now. When storage refuses it, it stays pending.
    pub fn flush(&self) -> Result<()> {
        self.bound.flush()
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.watch.take();
        self.bound.flush_quietly();
    }
}

/// Writes `select(state)` whenever it changes. With `debounce`, a burst of changes (typing, a
/// slider) is one write. Writes the binding makes by itself report a refusal to `on_error`.
///
/// `select` runs on every change and its result is compared, so it should be cheap to clone and
/// compare: share large parts with `Rc`.
pub fn bind<T: 'static, S>(
    store: &Store<T>,
    records: Rc<dyn Records>,
    schema: S,
    select: impl Fn(&T) -> S::Data + 'static,
    debounce: Option<(Runtime, Duration)>,
    on_error: impl Fn(&Error) + 'static,
) -> Binding
where
    S: Schema + 'static,
    S::Data: Clone + PartialEq + 'static,
{
    let bound = Rc::new(Bound {
        records,
        schema,
        pending: RefCell::default(),
        timer: RefCell::default(),
        debounce,
        on_error: Box::new(on_error),
    });
    let changes = Rc::clone(&bound);
    let started = std::cell::Cell::new(false);
    let watch = store.watch(select, move |data| {
        // The first call is what is there already.
        if started.replace(true) {
            Bound::changed(&changes, data.clone());
        }
    });
    Binding {
        watch: Some(watch),
        bound,
    }
}
