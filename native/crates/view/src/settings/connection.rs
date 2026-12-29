//! What the app is connected to. A change waits until it is applied, since that starts the app
//! over; it stays while the page is closed.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::{FALLBACK, of_call, of_connection};
use snowdrop_core::backend::Feature;
use snowdrop_core::error::Error;
use snowdrop_core::runtime::Timer;
use snowdrop_core::signal_cli::{Installed, Probed, Program, Source};
use snowdrop_core::stores::settings::{DaemonMode, DesktopConnection};
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::conversation::ConnectionStatus;

const SIGNAL_CLI: &str = "signal-cli";
/// A path is looked up once the user stops typing.
const TYPING: Duration = Duration::from_millis(250);

/// How something that is said is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Plain,
    Good,
    Warning,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub mood: Mood,
    pub text: String,
}

impl Note {
    fn new(mood: Mood, text: impl Into<String>) -> Self {
        Self {
            mood,
            text: text.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sync {
    #[default]
    Idle,
    Busy,
    Done,
}

impl Sync {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Sync now",
            Self::Busy => "Syncing…",
            Self::Done => "Synced",
        }
    }
}

/// The test of a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Test {
    NotYet,
    Busy,
    Done(Note),
}

#[derive(Clone, Default)]
enum Task<T> {
    #[default]
    NotYet,
    Busy,
    Done(Result<T, Error>),
}

#[derive(Default)]
struct State {
    /// What the user chose, until it is applied.
    backend: Option<String>,
    desktop: Option<DesktopConnection>,
    probe: Task<Probed>,
    located: Option<Result<Program, Error>>,
    /// Whether it is known if there is one that Snowdrop downloaded.
    has_looked: bool,
    installed: Option<Installed>,
    download: Task<()>,
    sync: Sync,
    /// Applying stopped the running connection and then failed.
    is_cut_off: bool,
}

/// What the page shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    /// Each connection there is: what the settings call it and its name.
    pub backends: Vec<(String, &'static str)>,
    /// The one that is chosen.
    pub backend: String,
    /// What runs now: its name, how it is, and that in words.
    pub running: (&'static str, ConnectionStatus, &'static str),
    /// As the user typed it. `None` where there is nothing to set.
    pub desktop: Option<DesktopConnection>,
    pub is_changed: bool,
    pub question: &'static str,
    pub probe: Test,
    pub program: Option<Note>,
    pub installed: Option<Note>,
    /// What the button that fetches one says.
    pub download: &'static str,
    pub is_downloading: bool,
    /// Whether the demo can be made to keep quiet.
    pub is_demo: bool,
    /// `None` where there is no phone to ask.
    pub sync: Option<Sync>,
    pub user: Option<String>,
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shown")
            .field("backend", &self.backend)
            .field("is_changed", &self.is_changed)
            .finish_non_exhaustive()
    }
}

impl Shown {
    /// The place of the chosen one among the connections.
    pub fn source(&self) -> usize {
        let is_it = |(kind, _): &(String, _)| *kind == self.backend;
        self.backends.iter().position(is_it).unwrap_or_default()
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    state: Store<State>,
    /// Which question to a signal-cli counts: the answer to an older one is late.
    probing: Cell<u32>,
    locating: Cell<u32>,
    typing: RefCell<Option<Timer>>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct ConnectionEdits(Rc<Inner>);

impl fmt::Debug for ConnectionEdits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionEdits").finish_non_exhaustive()
    }
}

const fn status_text(status: ConnectionStatus) -> &'static str {
    match status {
        ConnectionStatus::Online => "Connected",
        ConnectionStatus::Connecting => "Connecting…",
        ConnectionStatus::Offline => "Offline",
        ConnectionStatus::Error => "Can’t connect",
    }
}

const fn source_text(source: Source) -> &'static str {
    match source {
        Source::PatchedNative => "the history-enabled native build installed for Snowdrop",
        Source::Patched => "the history-enabled Java build installed for Snowdrop",
        Source::Downloaded => "the signal-cli Snowdrop downloaded",
        Source::Bundled => "the copy bundled with Snowdrop",
        Source::Configured => "the path below",
        Source::Path => "the one on your PATH",
    }
}

fn probe_note(probed: &Result<Probed, Error>) -> Note {
    let probed = match probed {
        Ok(probed) => probed,
        Err(error) => return Note::new(Mood::Bad, of_connection(error)),
    };
    let what = probed.version.as_ref().map_or_else(
        || "The daemon is running".to_owned(),
        |version| {
            let source = probed.source.map(source_text);
            let source = source.map(|source| format!(" ({source})"));
            format!("signal-cli {version}{} works", source.unwrap_or_default())
        },
    );
    match probed.accounts {
        None => Note::new(Mood::Good, format!("{what}.")),
        Some(0) => Note::new(
            Mood::Warning,
            format!("{what}, with no account yet: Snowdrop will help you link this computer."),
        ),
        Some(count) => {
            let s = if count == 1 { "" } else { "s" };
            Note::new(Mood::Good, format!("{what}, with {count} account{s}."))
        }
    }
}

fn program_note(located: &Result<Program, Error>) -> Note {
    match located {
        Ok(Program { path, source }) => {
            let what = match source {
                Source::Configured => path,
                source => source_text(*source),
            };
            Note::new(Mood::Plain, format!("Snowdrop will run {what}."))
        }
        Err(error) => Note::new(Mood::Warning, of_connection(error)),
    }
}

fn installed_note(state: &State) -> Option<Note> {
    match (&state.download, &state.installed) {
        (Task::Busy, _) => Some(Note::new(Mood::Plain, "Downloading…")),
        (Task::Done(Err(error)), _) => Some(Note::new(Mood::Bad, of_connection(error))),
        (_, Some(Installed { version, path })) => {
            let version = version.as_deref().unwrap_or_default();
            let text = format!("signal-cli {version} — {path}");
            Some(Note::new(Mood::Good, text))
        }
        (_, None) => state
            .has_looked
            .then(|| Note::new(Mood::Plain, "Not downloaded yet.")),
    }
}

/// As it will be used: spaces around a path, an account or an address mean nothing.
fn tidy(desktop: &DesktopConnection) -> DesktopConnection {
    DesktopConnection {
        mode: desktop.mode,
        binary_path: desktop.binary_path.trim().to_owned(),
        account: desktop.account.trim().to_owned(),
        external_url: desktop.external_url.trim().to_owned(),
    }
}

/// What applying would do.
struct Change {
    backend: String,
    desktop: DesktopConnection,
    is_any: bool,
    /// The messages kept here may belong to another account then.
    is_other_account: bool,
}

impl ConnectionEdits {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        Self(Rc::new(Inner {
            app: Rc::clone(app),
            state: Store::default(),
            probing: Cell::default(),
            locating: Cell::default(),
            typing: RefCell::default(),
        }))
    }

    /// `changed` is called when what [`Self::now`] gives may have changed.
    pub fn on_change(&self, changed: impl Fn() + 'static) -> [Subscription; 3] {
        let changed = Rc::new(changed);
        let (too, also) = (Rc::clone(&changed), Rc::clone(&changed));
        let stores = &self.0.app.stores;
        [
            self.0.state.subscribe(move || changed()),
            stores.settings.subscribe(move || too()),
            stores.session.subscribe(move || also()),
        ]
    }

    fn change(&self) -> Change {
        let running = self.0.app.app().backend.kind();
        let state = self.0.state.get();
        let settings = self.0.app.stores.settings.get();
        let saved = &settings.connection;
        let backend = state.backend.as_deref();
        let backend = backend.or(saved.backend.as_deref()).unwrap_or(running);
        let desktop = tidy(state.desktop.as_ref().unwrap_or(&saved.desktop));
        let runs_signal = backend == SIGNAL_CLI && self.0.app.signal_cli.is_some();
        Change {
            is_any: backend != running || (runs_signal && desktop != saved.desktop),
            is_other_account: runs_signal
                && (desktop.account != saved.desktop.account
                    || desktop.external_url != saved.desktop.external_url),
            backend: backend.to_owned(),
            desktop,
        }
    }

    pub fn now(&self) -> Shown {
        let app = &self.0.app;
        let running = app.app().backend.kind();
        let change = self.change();
        let state = self.0.state.get();
        let session = app.stores.session.get();
        let backends: Vec<_> = app
            .connections
            .iter()
            .map(|one| (one.kind().to_owned(), one.label()))
            .collect();
        let is_signal = change.backend == SIGNAL_CLI && app.signal_cli.is_some();
        let label = backends.iter().find(|(kind, _)| kind == running);
        let is_demo = running == "mock";
        Shown {
            running: (
                if is_demo {
                    "the demo"
                } else {
                    label.map_or(running, |(_, label)| label)
                },
                session.link(),
                status_text(session.link()),
            ),
            desktop: is_signal.then(|| {
                let saved = app.stores.settings.get().connection.desktop.clone();
                state.desktop.clone().unwrap_or(saved)
            }),
            is_changed: change.is_any,
            question: if change.backend == "mock" {
                "Snowdrop will reload into the demo. Your signal-cli history stays stored on this \
                 computer."
            } else if change.is_other_account {
                "Snowdrop will reload and connect to signal-cli. Switching accounts clears this \
                 computer's cached history for the previous one."
            } else {
                "Snowdrop will reload and connect to signal-cli. Unsent drafts are kept."
            },
            probe: match &state.probe {
                Task::Done(probed) => Test::Done(probe_note(probed)),
                Task::NotYet => Test::NotYet,
                Task::Busy => Test::Busy,
            },
            program: state.located.as_ref().map(program_note),
            installed: installed_note(&state),
            download: if state.installed.is_some() {
                "Re-download"
            } else {
                "Download"
            },
            is_downloading: matches!(state.download, Task::Busy),
            is_demo: is_demo && change.backend == "mock",
            sync: (app.app().can(Feature::ContactSync) && session.me.is_some())
                .then_some(state.sync),
            user: session.me.as_ref().map(|me| me.name.clone()),
            backend: change.backend,
            backends,
        }
    }

    /// Applying stopped the running connection, then failed. Only starting over brings it back.
    pub fn is_cut_off(&self) -> bool {
        self.0.state.get().is_cut_off
    }

    /// The page was opened.
    pub fn open(&self) {
        let Some(care) = self.0.app.signal_cli.clone() else {
            return;
        };
        self.locate();
        let state = self.0.state.clone();
        self.spawn(async move {
            let installed = care.installed().await;
            state.update(|state| {
                state.has_looked = true;
                state.installed = installed;
            });
        });
    }

    fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        self.0.app.app().runtime.spawn(work).detach();
    }

    pub fn choose(&self, backend: &str) {
        self.forget_probe();
        self.0
            .state
            .update(|state| state.backend = Some(backend.to_owned()));
    }

    fn edit(&self, edit: impl FnOnce(&mut DesktopConnection)) {
        self.forget_probe();
        let saved = self.0.app.stores.settings.get().connection.desktop.clone();
        self.0
            .state
            .update(|state| edit(state.desktop.get_or_insert(saved)));
    }

    /// Its answer would be about what is not so any more.
    fn forget_probe(&self) {
        self.0.probing.set(self.0.probing.get().wrapping_add(1));
        self.0.state.update(|state| state.probe = Task::NotYet);
    }

    pub fn set_mode(&self, mode: DaemonMode) {
        self.edit(|desktop| desktop.mode = mode);
    }

    pub fn write_path(&self, path: &str) {
        self.edit(|desktop| path.clone_into(&mut desktop.binary_path));
        self.locate_soon();
    }

    pub fn write_account(&self, account: &str) {
        self.edit(|desktop| account.clone_into(&mut desktop.account));
    }

    pub fn write_url(&self, url: &str) {
        self.edit(|desktop| url.clone_into(&mut desktop.external_url));
    }

    pub fn discard(&self) {
        self.forget_probe();
        self.0.state.update(|state| {
            state.backend = None;
            state.desktop = None;
        });
        self.locate_soon();
    }

    fn locate_soon(&self) {
        let this: Weak<Inner> = Rc::downgrade(&self.0);
        let timer = self.0.app.app().runtime.after(TYPING, move || {
            if let Some(this) = this.upgrade() {
                Self(this).locate();
            }
        });
        self.0.typing.replace(Some(timer));
    }

    fn locate(&self) {
        let Some(care) = self.0.app.signal_cli.clone() else {
            return;
        };
        let turn = self.0.locating.get().wrapping_add(1);
        self.0.locating.set(turn);
        let (this, path) = (self.clone(), self.change().desktop.binary_path);
        self.spawn(async move {
            let located = care.locate(&path).await;
            if let Err(error) = &located {
                log::warn!("no signal-cli was found: {:?}", error.kind);
            }
            if this.0.locating.get() == turn {
                this.0.state.update(|state| state.located = Some(located));
            }
        });
    }

    pub fn test(&self) {
        let Some(care) = self.0.app.signal_cli.clone() else {
            return;
        };
        if matches!(self.0.state.get().probe, Task::Busy) {
            return;
        }
        let turn = self.0.probing.get().wrapping_add(1);
        self.0.probing.set(turn);
        self.0.state.update(|state| state.probe = Task::Busy);
        let (this, desktop) = (self.clone(), self.change().desktop);
        self.spawn(async move {
            let probed = care.probe(&desktop).await;
            if let Err(error) = &probed {
                log::warn!("signal-cli failed its test: {:?}", error.kind);
            }
            if this.0.probing.get() == turn {
                this.0
                    .state
                    .update(|state| state.probe = Task::Done(probed));
            }
        });
    }

    pub fn download(&self) {
        let Some(care) = self.0.app.signal_cli.clone() else {
            return;
        };
        if matches!(self.0.state.get().download, Task::Busy) {
            return;
        }
        self.0.state.update(|state| state.download = Task::Busy);
        let this = self.clone();
        self.spawn(async move {
            let done = care.install(Box::new(|_| ())).await;
            this.0.state.update(|state| match done {
                Ok(installed) => {
                    state.installed = Some(installed);
                    state.download = Task::Done(Ok(()));
                }
                Err(error) => {
                    log::warn!("signal-cli was not downloaded: {:?}", error.kind);
                    state.download = Task::Done(Err(error));
                }
            });
            // It may be the one that runs now.
            this.locate();
        });
    }

    pub fn sync(&self) {
        if self.0.state.get().sync == Sync::Busy {
            return;
        }
        self.0.state.update(|state| state.sync = Sync::Busy);
        let this = self.clone();
        self.spawn(async move {
            let done = this.0.app.sync_contacts().await;
            let now = if done.is_ok() { Sync::Done } else { Sync::Idle };
            this.0.state.update(|state| state.sync = now);
            if let Err(error) = done {
                let why = of_call(&error, FALLBACK);
                let app = &this.0.app;
                app.tell(ToastKind::Error, format!("Sync failed: {why}"));
            }
        });
    }

    /// Stores the change. The app has to start over after it.
    ///
    /// The messages of the account before are cleared first: they must never be seen under
    /// another one.
    pub fn apply(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let done = this.store().await;
            done.map_err(|error| {
                let why = of_call(&error, FALLBACK);
                let next = if this.is_cut_off() {
                    " Snowdrop has stopped syncing the current account; try again, or cancel to \
                     reload and reconnect."
                } else {
                    ""
                };
                format!("Couldn’t apply the change: {why}. Nothing was saved.{next}")
            })
        }
    }

    async fn store(&self) -> Result<(), Error> {
        let app = &self.0.app;
        let change = self.change();
        if change.is_other_account {
            // Nothing of the old account may arrive after it was cleared.
            app.sync.stop().await;
            self.0.state.update(|state| state.is_cut_off = true);
            app.clear_history().await?;
        }
        let settings = &app.stores.settings;
        let before = settings.get().connection.clone();
        settings.update(|settings| {
            if change.backend == SIGNAL_CLI && app.signal_cli.is_some() {
                settings.connection.desktop = change.desktop;
            }
            settings.connection.backend = Some(change.backend);
        });
        if let Err(error) = app.persist().await {
            settings.update(|settings| settings.connection = before);
            return Err(error);
        }
        Ok(())
    }
}
