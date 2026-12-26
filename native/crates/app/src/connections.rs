//! What Snowdrop can run on: each connection says how to open it and what it needs beside it.

use std::fmt;
use std::rc::Rc;

use snowdrop_core::backend::{ChatBackend, Event};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::records::Records;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::settings::Connection as ConnectionSettings;
use snowdrop_core::stores::spaces::Spaces;
use snowdrop_core::{Runtime, Store, Subscription};
use snowdrop_demo::DemoBackend;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_history::History;

/// What a connection gets from the app.
pub struct Environment {
    pub runtime: Runtime,
    /// For what it keeps between runs: where it left off, who the user has written with.
    pub records: Rc<dyn Records>,
    /// As they were when the app started.
    pub settings: ConnectionSettings,
    /// It found out which account it is for.
    pub on_account: Rc<dyn Fn(&str)>,
}

impl fmt::Debug for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Environment").finish_non_exhaustive()
    }
}

/// What to do once it is connected and synced. What it answers with is kept until the app closes.
pub type AfterConnect = Box<dyn Fn(&Stores, &Store<Spaces>) -> Vec<Subscription>>;

pub struct Opened {
    pub backend: Rc<dyn ChatBackend>,
    /// Where its messages are kept.
    pub history: History,
    pub after_connect: Option<AfterConnect>,
}

impl fmt::Debug for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened")
            .field("backend", &self.backend.kind())
            .finish_non_exhaustive()
    }
}

pub trait Connection {
    /// The same as its backend's, and what the settings call it.
    fn kind(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn open(&self, environment: Environment) -> Result<Opened>;
}

/// The one the user chose, or the first when they have not yet or it is not there any more.
pub(crate) fn choose<'a>(
    connections: &'a [Box<dyn Connection>],
    chosen: Option<&str>,
) -> Result<&'a dyn Connection> {
    connections
        .iter()
        .find(|c| Some(c.kind()) == chosen)
        .or(connections.first())
        .map(|c| &**c)
        .ok_or_else(|| Error::new(ErrorKind::Config, "this build has no connection"))
}

/// The demo: a made-up account.
#[derive(Clone, Debug, Default)]
pub struct Demo(pub snowdrop_demo::Options);

impl Demo {
    /// Arranges the chats as its user would, once, and lets things happen while the user wants
    /// that.
    pub fn after_connect(backend: &DemoBackend) -> AfterConnect {
        let backend = backend.clone();
        Box::new(move |stores, spaces| {
            backend.world(|world| {
                spaces.update(|s| s.seed_defaults(&world.spaces));
                let local = &stores.local;
                local.update(|l| l.seed_defaults(&world.pinned, &world.muted));
            });
            let (demo, settings) = (backend.clone(), stores.settings.clone());
            let follow = Rc::new(move || {
                let wanted = settings.get().connection.mock_liveliness;
                demo.set_lively(wanted && demo.status() == ConnectionStatus::Online);
            });
            let again = Rc::clone(&follow);
            vec![
                stores
                    .settings
                    .watch(|s| s.connection.mock_liveliness, move |_| follow()),
                backend.subscribe(Rc::new(move |event| {
                    if matches!(event, Event::Status(_)) {
                        again();
                    }
                })),
            ]
        })
    }
}

impl Connection for Demo {
    fn kind(&self) -> &'static str {
        "mock"
    }

    fn label(&self) -> &'static str {
        "Demo"
    }

    fn description(&self) -> &'static str {
        "A simulated community, no account needed."
    }

    fn open(&self, environment: Environment) -> Result<Opened> {
        let backend = DemoBackend::new(environment.runtime, self.0.clone());
        Ok(Opened {
            after_connect: Some(Self::after_connect(&backend)),
            backend: Rc::new(backend),
            // Its messages are made anew at each start, around the present: kept ones would mix in.
            history: History::in_memory()
                .map_err(|error| Error::new(ErrorKind::Io, error.to_string()))?,
        })
    }
}
