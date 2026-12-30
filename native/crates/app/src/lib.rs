//! Puts Snowdrop together. This is the only place that knows which connection is in use; all else
//! is given what it works with. There is no window here: that sits on top.

pub mod actions;
pub mod arrange;
pub mod commands;
pub mod connections;
pub mod failures;
pub mod messages;
pub mod old_app;
pub mod scope;
pub mod unread;

mod chats;
mod follow;
mod saved;
mod scan;
mod wiring;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_core::archive::Archive;
use snowdrop_core::backend::Feature;
use snowdrop_core::commands::Commands;
use snowdrop_core::computer::Computer;
use snowdrop_core::config::{ConfigFiles, ConfigSync};
use snowdrop_core::error::Result;
use snowdrop_core::records::{Records, load};
use snowdrop_core::services::groups::GroupService;
use snowdrop_core::services::history::HistoryService;
use snowdrop_core::services::history_import::HistoryImportService;
use snowdrop_core::services::identities::IdentityService;
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_core::services::message_requests::MessageRequestService;
use snowdrop_core::services::notifications::{Desktop, NotificationService};
use snowdrop_core::services::profile::ProfileService;
use snowdrop_core::services::send::SendService;
use snowdrop_core::services::sync::Sync;
use snowdrop_core::services::{App, Stores};
use snowdrop_core::signal_cli::SignalCliCare;
use snowdrop_core::storage::Storage;
use snowdrop_core::stores::settings::SettingsSchema;
use snowdrop_core::stores::spaces::Spaces;
use snowdrop_core::stores::ui::{NewToast, ToastKind};
use snowdrop_core::{Closing, Runtime, Store, Subscription};
use snowdrop_domain::ids::Millis;
use snowdrop_history::{Dropped, History, Usage};
use snowdrop_plugins::{Plugins, Slots};

use actions::LastArchived;
use commands::add_core_commands;
use connections::{Connection, Environment, choose};
use saved::{Saved, scope_of};
use scan::scan;
use scope::Scope;
use wiring::Wiring;

/// How long quitting waits for sends that were cut short to record that they may have gone out.
const SETTLE: Duration = Duration::from_millis(500);

/// Set when signing out could not clear the history: the next start does, before it connects, so
/// that what it holds is never shown under another account.
const PENDING_HISTORY_CLEAR: &str = "snowdrop.pendingHistoryClear";

/// Shows what went wrong as a toast.
fn complain(stores: &Stores) -> impl Fn(String) + use<> {
    let ui = stores.ui.clone();
    move |message| {
        let toast = NewToast::new(ToastKind::Error, message);
        ui.update(|ui| ui.push_toast(toast));
    }
}

/// The log says as much as the settings ask for.
fn log_as_set(computer: &Rc<dyn Computer>, stores: &Stores) -> Subscription {
    let computer = Rc::clone(computer);
    stores.settings.watch(
        |settings| settings.behaviour.verbose_logging,
        move |verbose| computer.log_verbosely(*verbose),
    )
}

/// What the app is made of that is not its own.
pub struct Parts {
    pub runtime: Runtime,
    pub records: Rc<dyn Records>,
    /// The settings that are plain files. Without a folder for them they are records, too.
    pub config: Option<Rc<dyn ConfigFiles>>,
    /// In the order the settings list them. The first is used until the user has chosen.
    pub connections: Rc<[Box<dyn Connection>]>,
    /// Shows notifications.
    pub desktop: Rc<dyn Desktop>,
    /// Previews of the links the user writes, where they can be made.
    pub link_previews: Option<Rc<dyn LinkPreviews>>,
    /// What keeps the data on this computer encrypted, where something does.
    pub storage: Option<Rc<dyn Storage>>,
    /// The computer it runs on.
    pub computer: Option<Rc<dyn Computer>>,
    /// The signal-cli of this computer.
    pub signal_cli: Option<Rc<dyn SignalCliCare>>,
    /// No plugin starts, so that one that breaks the app can be switched off.
    pub is_safe: bool,
    /// Where the history does its work.
    pub archive: fn(History) -> Result<Archive>,
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts").finish_non_exhaustive()
    }
}

impl Parts {
    /// Without link previews and encryption, and the history on a thread of its own.
    pub fn new(
        runtime: Runtime,
        records: Rc<dyn Records>,
        config: Option<Rc<dyn ConfigFiles>>,
        connections: Rc<[Box<dyn Connection>]>,
        desktop: Rc<dyn Desktop>,
    ) -> Self {
        Self {
            runtime,
            records,
            config,
            connections,
            desktop,
            link_previews: None,
            storage: None,
            computer: None,
            signal_cli: None,
            is_safe: false,
            archive: Archive::on_a_thread,
        }
    }
}

/// The running app, without its window.
pub struct Snowdrop {
    pub stores: Stores,
    /// How the user arranged their chats.
    pub spaces: Store<Spaces>,
    pub commands: Commands,
    /// What it can run on, for the settings.
    pub connections: Rc<[Box<dyn Connection>]>,

    pub sync: Sync,
    pub send: Rc<SendService>,
    pub history: HistoryService,
    pub import: HistoryImportService,
    pub requests: MessageRequestService,
    pub groups: GroupService,
    pub identities: IdentityService,
    pub profile: ProfileService,
    pub notifications: Rc<NotificationService>,
    pub link_previews: Option<Rc<dyn LinkPreviews>>,
    pub storage: Option<Rc<dyn Storage>>,
    pub computer: Option<Rc<dyn Computer>>,
    pub signal_cli: Option<Rc<dyn SignalCliCare>>,
    pub plugins: Plugins,

    app: Rc<App>,
    records: Rc<dyn Records>,
    saved: Saved,
    /// Until nothing more is to be saved.
    config: RefCell<Option<ConfigSync>>,
    /// When the user last pressed a key or a button.
    last_input: Rc<Cell<Option<Millis>>>,
    archived: LastArchived,
    /// What the connection keeps going beside itself.
    beside: Rc<RefCell<Vec<Subscription>>>,
    _watching: Vec<Subscription>,
}

impl fmt::Debug for Snowdrop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snowdrop")
            .field("sync", &self.sync)
            .field("saved", &self.saved)
            .finish_non_exhaustive()
    }
}

/// Safe mode looks like a mistake to who does not know of it.
fn tell_what_is_off(stores: &Stores) {
    let what_is_off = "Safe mode: imported themes, Custom CSS and plugins are off until you open \
                       Snowdrop normally again.";
    let toast = NewToast::new(ToastKind::Info, what_is_off);
    stores.ui.update(|ui| ui.push_toast(toast));
}

/// How the settings are stored. A connection this app does not have cannot be chosen.
fn settings_schema(connections: &[Box<dyn Connection>]) -> SettingsSchema {
    let kinds: Vec<_> = connections.iter().map(|c| c.kind()).collect();
    SettingsSchema::new(Rc::new(move |kind| kinds.contains(&kind)))
}

/// A name nothing else has.
fn unique(what: &str) -> String {
    format!("{what}-{:032x}", fastrand::u128(..))
}

impl Snowdrop {
    /// Everything in place, with the settings and spaces of the last run, and nothing started.
    pub fn new(parts: Parts) -> Result<Self> {
        let Parts {
            runtime,
            records,
            config,
            connections,
            desktop,
            link_previews,
            storage,
            computer,
            signal_cli,
            is_safe,
            archive,
        } = parts;
        let schema = settings_schema(&connections);
        let settings = load(&*records, &schema).data;
        let connection = choose(&connections, settings.connection.backend.as_deref())?;
        let kind = connection.kind();
        let scope = scope_of(kind, &settings.connection);
        let (spaces, local) = saved::read(&*records, &scope);
        let stores = Stores {
            settings: Store::new(settings),
            local: Store::new(local),
            ..Stores::default()
        };
        // Before anything reads the settings.
        let config = config
            .map(|files| ConfigSync::new(&runtime, &stores.settings, files, complain(&stores)));
        let spaces = Store::new(Spaces::new(spaces, Box::new(unique)));
        let saved = Saved::new(
            runtime.clone(),
            Rc::clone(&records),
            &stores,
            spaces.clone(),
            schema,
            config.is_some(),
            scope,
        );
        let history = Rc::<OnceCell<Archive>>::default();
        let opened = connection.open(Environment {
            runtime: runtime.clone(),
            records: Rc::clone(&records),
            settings: stores.settings.get().connection.clone(),
            on_account: on_account(kind, &stores, &saved, &records, &history),
        })?;
        let kept = archive(opened.history)?;
        let app = Rc::new(App {
            runtime: runtime.clone(),
            backend: opened.backend,
            archive: history.get_or_init(|| kept).clone(),
            stores: stores.clone(),
            closing: Closing::default(),
        });
        let slots = Slots::default();
        let services = Wiring {
            app: &app,
            records: &records,
            spaces: &spaces,
            saved: &saved,
            kind,
        }
        .services(&slots, desktop);
        let commands = Commands::new(runtime.clone());
        let added = add_core_commands(&commands, &stores, &spaces, services.sync.reads(), kind);
        debug_assert!(added.is_ok(), "a command is there twice");
        let news = services.sync.news();
        let plugins = Plugins::start(slots, &stores, news, &commands, &runtime, is_safe);
        services.add_steps(opened.after_connect);
        let last_input = Rc::default();
        let mut watching = services.watch(&last_input);
        watching.extend(computer.as_ref().map(|c| log_as_set(c, &stores)));
        if is_safe {
            tell_what_is_off(&stores);
        }
        Ok(Self {
            stores,
            spaces,
            commands,
            connections,
            sync: services.sync,
            send: services.send,
            history: services.history,
            import: services.import,
            requests: services.requests,
            groups: GroupService::new(Rc::clone(&app)),
            identities: services.identities,
            profile: ProfileService::new(Rc::clone(&app)),
            notifications: services.notifications,
            link_previews,
            storage,
            computer,
            signal_cli,
            plugins,
            beside: services.beside,
            app,
            records,
            saved,
            config: RefCell::new(config),
            last_input,
            archived: LastArchived::default(),
            _watching: watching,
        })
    }

    /// The backend and what else the services share.
    pub fn app(&self) -> &Rc<App> {
        &self.app
    }

    /// The user pressed a key or a button. A dialog that would open by itself does not get in
    /// their way then.
    pub fn note_input(&self) {
        self.last_input.set(Some(self.app.runtime.now()));
    }

    // Starting and stopping

    /// Connects, syncs and does what follows. While that is so it does nothing; after a failure
    /// it can be tried again.
    pub async fn start(&self) -> Result<()> {
        if self.records.get(PENDING_HISTORY_CLEAR).is_some() {
            let cleared = async {
                self.clear_history().await?;
                self.set_pending_history_clear(false).await
            };
            // It stays to be done at the next start. That is no reason not to start.
            if let Err(error) = cleared.await {
                log::error!("clearing the history left by a sign-out failed: {error}");
            }
        }
        self.sync.start().await?;
        self.sync.settled().await;
        Ok(())
    }

    /// Starts over on the link just made again.
    pub async fn relinked(&self) -> Result<()> {
        self.sync.stop().await;
        self.sync.start().await?;
        self.sync.settled().await;
        Ok(())
    }

    /// The app is quitting: waits no more for sends, history pages and downloads, but shortly for
    /// the sends to record that they may have gone out. Final.
    pub async fn stop_waiting(&self) {
        self.app.closing.close();
        let settled = self.send.settled();
        self.app.runtime.timeout(SETTLE, settled).await;
    }

    /// Stops everything and disconnects. Final.
    pub async fn close(&self) {
        self.saved.flush();
        self.app.closing.close();
        self.notifications.stop();
        self.import.stop().await;
        self.sync.stop().await;
        self.beside.take();
        // What the last events changed is saved too.
        self.flush_config().await;
        self.config.take();
        self.saved.end();
    }

    // What is stored

    /// Hands over what waits to be written. The user is told if storage refuses it.
    pub fn flush(&self) {
        self.saved.flush();
        drop(self.flush_config());
    }

    fn flush_config(&self) -> impl Future<Output = ()> + use<> {
        let written = self.config.borrow().as_ref().map(ConfigSync::flush);
        async move {
            if let Some(written) = written {
                written.await;
            }
        }
    }

    /// Resolves once every change is stored.
    pub async fn persist(&self) -> Result<()> {
        self.flush_config().await;
        self.saved.persist().await
    }

    /// Signing out: removes what is kept of this account but its spaces, and saves no more of it.
    pub async fn clear_account_data(&self) -> Result<()> {
        self.saved.clear_account().await
    }

    /// Signing out went wrong and the app goes on: local state is saved again. Not after
    /// [`Snowdrop::stop_saving`].
    pub fn resume_saving(&self) {
        self.saved.resume();
    }

    /// Whether changes are still saved.
    pub fn is_saving(&self) -> bool {
        self.saved.is_saving()
    }

    /// Everything is about to be erased, or just was: writes what is left, and never again.
    pub fn stop_saving(&self) {
        self.config.take();
        self.saved.end();
    }

    /// Removes every stored message. An archive the backend has can be imported again.
    pub async fn clear_history(&self) -> Result<()> {
        self.app.archive.run(History::clear_messages).await?;
        self.import.reset();
        Ok(())
    }

    /// Whether the next start is to clear the history first.
    pub async fn set_pending_history_clear(&self, pending: bool) -> Result<()> {
        if pending {
            self.records.set(PENDING_HISTORY_CLEAR, "1")?;
        } else {
            self.records.remove(PENDING_HISTORY_CLEAR)?;
        }
        self.records.stored().await
    }

    /// The space that the originals of sent photos take: all, or of those sent before `older_than`,
    /// which takes a look at each message. `on_progress` hears the percents of that.
    pub fn sent_originals_usage(
        &self,
        older_than: Option<Millis>,
        on_progress: impl FnMut(u8) + 'static,
    ) -> LocalBoxFuture<'static, Result<Usage>> {
        scan(&self.app.archive, on_progress, move |history, scan| {
            history.sent_originals_usage(older_than, scan)
        })
    }

    /// Removes the originals of sent photos: all, or of those sent before `older_than`. Dropping
    /// it stops it.
    pub async fn drop_sent_originals(
        &self,
        older_than: Option<Millis>,
        on_progress: impl FnMut(u8) + 'static,
    ) -> Result<Dropped> {
        let older_than = older_than.unwrap_or(Millis::MAX);
        let dropped = scan(&self.app.archive, on_progress, move |history, scan| {
            history.drop_sent_originals(older_than, scan)
        })
        .await?;
        if !dropped.attachment_ids.is_empty() {
            let gone: HashSet<_> = dropped.attachment_ids.iter().map(String::as_str).collect();
            self.stores.messages.update(|m| m.forget_originals(&gone));
        }
        Ok(dropped)
    }

    /// Asks the phone for contacts and groups again, where the backend can. They arrive as events.
    pub async fn sync_contacts(&self) -> Result<()> {
        if self.app.can(Feature::ContactSync) {
            self.app.backend.sync_contacts().await?;
        }
        Ok(())
    }
}

/// The connection found out which account it is for: that is remembered, and what is stored for it
/// is used from now on.
fn on_account(
    kind: &'static str,
    stores: &Stores,
    saved: &Saved,
    records: &Rc<dyn Records>,
    history: &Rc<OnceCell<Archive>>,
) -> Rc<dyn Fn(&str)> {
    let (settings, saved) = (stores.settings.clone(), saved.clone());
    let (records, history) = (Rc::clone(records), Rc::clone(history));
    Rc::new(move |account| {
        // The demo has messages of its own.
        if !matches!(Scope::new(kind, None), Scope::Demo) {
            old_app::connected_to(account, &*records, history.get());
        }
        settings.update(|s| s.connection.account = Some(account.to_owned()));
        let scope = scope_of(kind, &settings.get().connection);
        saved.use_scope(&scope);
    })
}
