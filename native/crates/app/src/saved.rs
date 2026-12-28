//! What is kept between runs: the settings, and the spaces and local state of the account in use.
//! The one owner of what writes them, so that signing out and erasing can stop every writer.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_core::error::{Error, Result};
use snowdrop_core::records::{self, Binding, Records, Schema, bind, load};
use snowdrop_core::services::Stores;
use snowdrop_core::stores::local::{Local, LocalSchema};
use snowdrop_core::stores::settings::SettingsSchema;
use snowdrop_core::stores::settings::{Connection, PluginEntry, Settings};
use snowdrop_core::stores::settings_tiers::PrivateSettingsSchema;
use snowdrop_core::stores::spaces::{Spaces, SpacesData, SpacesSchema};
use snowdrop_core::stores::ui::{NewToast, ToastKind};
use snowdrop_core::{Runtime, Store, Subscription};

use crate::scope::{Scope, Scoped, hand_over};

/// Drafts change with every key, so that writes wait for a pause.
const PAUSE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saving {
    On,
    /// The account's own data was removed. It can be undone while the app runs.
    SignedOut,
    /// Everything is being erased, or the app is closing.
    Ended,
}

struct Inner {
    runtime: Runtime,
    records: Rc<dyn Records>,
    stores: Stores,
    spaces: Store<Spaces>,
    scope: RefCell<Scope>,
    saving: Cell<Saving>,
    writing_settings: RefCell<Option<Binding>>,
    writing_spaces: RefCell<Option<Binding>>,
    writing_local: RefCell<Option<Binding>>,
    /// The user was told that storage refuses writes. Once is enough: everything goes on working
    /// in memory, and with drafts it would be said at every key.
    told: Cell<bool>,
    late_failures: RefCell<Option<Subscription>>,
}

#[derive(Clone)]
pub struct Saved(Rc<Inner>);

impl fmt::Debug for Saved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Saved")
            .field("scope", &self.0.scope)
            .field("saving", &self.0.saving)
            .finish_non_exhaustive()
    }
}

/// Whose data to use. The account in the desktop settings is a hint for before the connection
/// tells the real one.
pub fn scope_of(kind: &str, connection: &Connection) -> Scope {
    let account = connection.account.as_deref();
    Scope::new(kind, account.or(Some(&connection.desktop.account)))
}

/// The half of the settings that is not in the config files, so that a change to the other half
/// writes nothing here.
fn private_half(settings: &Settings) -> Settings {
    let plugins = settings.plugins.iter();
    Settings {
        connection: settings.connection.clone(),
        plugins: plugins
            .filter(|(_, entry)| !entry.settings.is_empty())
            .map(|(id, entry)| {
                let own = entry.settings.clone();
                let entry = PluginEntry {
                    enabled: None,
                    settings: own,
                };
                (id.clone(), entry)
            })
            .collect(),
        ..Settings::default()
    }
}

/// The spaces and local state of `scope`, as stored.
pub fn read(records: &dyn Records, scope: &Scope) -> (SpacesData, Local) {
    let spaces = load(records, &Scoped::new(SpacesSchema, scope)).data;
    let local = load(records, &Scoped::new(LocalSchema, scope)).data;
    (spaces, local)
}

impl Saved {
    /// Keeps the stores, which hold what is stored for `scope`, in step with `records`. With
    /// `has_files` their half of the settings is not among the records.
    pub fn new(
        runtime: Runtime,
        records: Rc<dyn Records>,
        stores: &Stores,
        spaces: Store<Spaces>,
        settings: SettingsSchema,
        has_files: bool,
        scope: Scope,
    ) -> Self {
        let this = Self(Rc::new(Inner {
            runtime,
            records,
            stores: stores.clone(),
            spaces,
            scope: RefCell::new(scope),
            saving: Cell::new(Saving::On),
            writing_settings: RefCell::default(),
            writing_spaces: RefCell::default(),
            writing_local: RefCell::default(),
            told: Cell::default(),
            late_failures: RefCell::default(),
        }));
        let inner = &this.0;
        let told = inner.when_refused();
        let failures = inner.records.failures();
        let late = failures.map(|failures| failures.subscribe(told));
        inner.late_failures.replace(late);
        let (records, told) = (Rc::clone(&inner.records), inner.when_refused());
        let writing = if has_files {
            let settings = PrivateSettingsSchema(settings);
            bind(
                &stores.settings,
                records,
                settings,
                private_half,
                None,
                told,
            )
        } else {
            bind(
                &stores.settings,
                records,
                settings,
                Settings::clone,
                None,
                told,
            )
        };
        inner.writing_settings.replace(Some(writing));
        inner.write_spaces();
        inner.write_local();
        this
    }

    pub fn is_saving(&self) -> bool {
        self.0.saving.get() == Saving::On
    }

    /// The connection says which account it is. Nothing written before it was known is lost.
    pub fn use_scope(&self, next: &Scope) {
        let inner = &self.0;
        if !self.is_saving() || *inner.scope.borrow() == *next {
            return;
        }
        // Each writes what it holds under the old name and is gone before that name is dropped.
        drop(inner.writing_spaces.take());
        drop(inner.writing_local.take());
        let previous = inner.scope.replace(next.clone());
        let names = (&previous, next);
        let records = &*inner.records;
        let held = inner.spaces.get().data().clone();
        let spaces = hand_over(records, SpacesSchema, names, held, SpacesData::merge);
        let held = inner.stores.local.get().clone();
        let local = hand_over(records, LocalSchema, names, held, Local::merge);
        inner.save_now(&Scoped::new(SpacesSchema, next), &spaces);
        inner.save_now(&Scoped::new(LocalSchema, next), &local);
        inner.spaces.update(|s| s.replace(spaces));
        inner.stores.local.update(|l| *l = local);
        if previous.is_pending() {
            for base in [SpacesSchema.key(), LocalSchema.key()] {
                if let Err(error) = records.remove(&previous.key(base)) {
                    log::warn!("could not remove a placeholder record: {:?}", error.kind);
                }
            }
        }
        inner.write_spaces();
        inner.write_local();
    }

    /// Hands every change over to the records now. What they refuse stays to be written; the first
    /// refusal is the answer.
    pub fn write_out(&self) -> Result<()> {
        let inner = &self.0;
        let all = [
            &inner.writing_settings,
            &inner.writing_spaces,
            &inner.writing_local,
        ];
        let written = all.map(|writing| writing.borrow().as_ref().map_or(Ok(()), Binding::flush));
        written.into_iter().collect()
    }

    /// As [`Saved::write_out`], for when nothing waits for the answer: the user is told.
    pub fn flush(&self) {
        if self.write_out().is_err() {
            self.0.tell_refused();
        }
    }

    /// Resolves once every change is stored.
    pub async fn persist(&self) -> Result<()> {
        self.write_out()?;
        self.0.records.stored().await
    }

    /// Signing out: removes what is kept of this account but its spaces, and saves no more of it.
    pub async fn clear_account(&self) -> Result<()> {
        let inner = &self.0;
        if self.is_saving() {
            inner.saving.set(Saving::SignedOut);
        }
        // It writes a last time, and what it writes is removed.
        drop(inner.writing_local.take());
        let own = inner.scope.borrow().records_to_clear(&inner.records.keys());
        for key in own {
            inner.records.remove(&key)?;
        }
        inner.records.stored().await
    }

    /// Signing out went wrong and the app goes on: what is in memory is saved again from the next
    /// change on.
    pub fn resume(&self) {
        if self.0.saving.get() == Saving::SignedOut {
            self.0.saving.set(Saving::On);
            self.0.write_local();
        }
    }

    /// Writes what is left, and never again.
    pub fn end(&self) {
        let inner = &self.0;
        inner.saving.set(Saving::Ended);
        drop(inner.writing_settings.take());
        drop(inner.writing_spaces.take());
        drop(inner.writing_local.take());
    }
}

impl Inner {
    fn write_spaces(self: &Rc<Self>) {
        let writing = bind(
            &self.spaces,
            Rc::clone(&self.records),
            Scoped::new(SpacesSchema, &self.scope.borrow()),
            |spaces: &Spaces| spaces.data().clone(),
            None,
            self.when_refused(),
        );
        self.writing_spaces.replace(Some(writing));
    }

    fn write_local(self: &Rc<Self>) {
        let writing = bind(
            &self.stores.local,
            Rc::clone(&self.records),
            Scoped::new(LocalSchema, &self.scope.borrow()),
            Local::clone,
            Some((self.runtime.clone(), PAUSE)),
            self.when_refused(),
        );
        self.writing_local.replace(Some(writing));
    }

    fn save_now<S: Schema>(&self, schema: &S, data: &S::Data) {
        if records::save(&*self.records, schema, data).is_err() {
            self.tell_refused();
        }
    }

    fn when_refused(self: &Rc<Self>) -> impl Fn(&Error) + 'static {
        let this: Weak<Self> = Rc::downgrade(self);
        move |_| {
            if let Some(this) = this.upgrade() {
                this.tell_refused();
            }
        }
    }

    fn tell_refused(&self) {
        if self.told.replace(true) {
            return;
        }
        let message = "Couldn’t save your changes: storage is full or blocked.";
        let toast = NewToast::new(ToastKind::Error, message);
        self.stores.ui.update(|ui| ui.push_toast(toast));
    }
}
