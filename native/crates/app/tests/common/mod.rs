//! The app on the demo, or on a backend that does as told, with a clock that moves when told to.
#![allow(dead_code, reason = "each test uses its part")]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexMap;
use snowdrop_app::connections::{Connection, Demo, Environment, Opened};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::archive::Archive;
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::records::Records;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::testing::{FakeBackend, MemoryConfig, TestRuntime, contact};
use snowdrop_core::{Emitter, Runtime};
use snowdrop_demo::DemoBackend;
use snowdrop_domain::ConversationId;
use snowdrop_history::{History, Key32};

/// 30 September 2026, 15:30 UTC.
pub const NOW: i64 = 1_790_782_200_000;

/// The disk: it outlasts the app, and can be full.
#[derive(Default)]
pub struct Disk {
    pub records: RefCell<IndexMap<String, String>>,
    pub full: Cell<bool>,
    /// Refusals that come after the write was taken.
    pub late: Emitter<Error>,
    /// Where the other connection keeps its messages, for a test that starts twice.
    pub history: Option<PathBuf>,
    /// Being stored takes this long.
    pub slow: RefCell<Option<(Runtime, Duration)>>,
}

impl Records for Disk {
    fn get(&self, key: &str) -> Option<String> {
        self.records.borrow().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        if self.full.get() {
            return Err(Error::new(ErrorKind::Io, "full"));
        }
        let mut records = self.records.borrow_mut();
        records.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.records.borrow_mut().shift_remove(key);
        Ok(())
    }

    fn keys(&self) -> Vec<String> {
        self.records.borrow().keys().cloned().collect()
    }

    fn stored(&self) -> LocalBoxFuture<'static, Result<()>> {
        match self.slow.borrow().clone() {
            None => ready(Ok(())).boxed_local(),
            Some((runtime, time)) => async move {
                runtime.sleep(time).await;
                Ok(())
            }
            .boxed_local(),
        }
    }

    fn failures(&self) -> Option<&Emitter<Error>> {
        Some(&self.late)
    }
}

/// A desktop that shows everything.
#[derive(Default)]
pub struct Screen(pub RefCell<Vec<String>>);

impl Desktop for Screen {
    fn show(&self, _tag: &str, title: &str, _body: &str) -> LocalBoxFuture<'static, bool> {
        self.0.borrow_mut().push(title.to_owned());
        ready(true).boxed_local()
    }

    fn close(&self, _tag: &str) {}
}

/// The demo, with a way in for the test.
#[derive(Default)]
struct OpenDemo {
    options: Cell<Duration>,
    made: Rc<RefCell<Option<DemoBackend>>>,
}

impl Connection for OpenDemo {
    fn kind(&self) -> &'static str {
        "mock"
    }

    fn label(&self) -> &'static str {
        "Demo"
    }

    fn description(&self) -> &'static str {
        ""
    }

    fn open(&self, environment: Environment) -> Result<Opened> {
        let options = snowdrop_demo::Options {
            zone: jiff::tz::TimeZone::UTC,
            latency: self.options.get(),
            ..snowdrop_demo::Options::default()
        };
        let backend = DemoBackend::new(environment.runtime, options);
        self.made.replace(Some(backend.clone()));
        Ok(Opened {
            after_connect: Some(Demo::after_connect(&backend)),
            backend: Rc::new(backend),
            history: History::in_memory().expect("a history in memory opens"),
        })
    }
}

type OnAccount = Rc<RefCell<Option<Rc<dyn Fn(&str)>>>>;

/// Another connection, as signal-cli's is wired: it finds out which account it is for.
pub struct Fake {
    pub backend: Rc<FakeBackend>,
    pub history: Option<PathBuf>,
    pub on_account: OnAccount,
}

impl Connection for Fake {
    fn kind(&self) -> &'static str {
        "signal-cli"
    }

    fn label(&self) -> &'static str {
        "signal-cli"
    }

    fn description(&self) -> &'static str {
        ""
    }

    fn open(&self, environment: Environment) -> Result<Opened> {
        self.on_account.replace(Some(environment.on_account));
        let key = Key32::from_slice(&[7; 32]).expect("32 bytes");
        let on_disk = self.history.as_ref().map(|path| History::open(path, &key));
        Ok(Opened {
            backend: Rc::clone(&self.backend) as _,
            history: on_disk
                .unwrap_or_else(History::in_memory)
                .expect("it opens"),
            after_connect: None,
        })
    }
}

pub struct Fixture {
    pub time: TestRuntime,
    pub disk: Rc<Disk>,
    pub config: Rc<MemoryConfig>,
    pub screen: Rc<Screen>,
    pub app: Rc<Snowdrop>,
    demo: Rc<RefCell<Option<DemoBackend>>>,
    pub fake: Rc<FakeBackend>,
    on_account: OnAccount,
}

impl Fixture {
    /// The app on the demo, as after its first start.
    pub fn new() -> Self {
        let mut f = Self::on(Rc::default());
        f.start().expect("the demo starts");
        f
    }

    /// Not started.
    pub fn on(disk: Rc<Disk>) -> Self {
        Self::with(disk, Duration::ZERO)
    }

    pub fn with(disk: Rc<Disk>, latency: Duration) -> Self {
        Self::all(disk, Rc::default(), latency)
    }

    /// The demo with these config files.
    pub fn configured(files: &[(&str, &str)]) -> Self {
        let config = MemoryConfig::default();
        for (name, text) in files {
            config.put(&[(name, Some(text))]);
        }
        let mut f = Self::all(Rc::default(), Rc::new(config), Duration::ZERO);
        f.start().expect("the demo starts");
        f
    }

    fn all(disk: Rc<Disk>, config: Rc<MemoryConfig>, latency: Duration) -> Self {
        Self::changed(disk, config, latency, |_| ())
    }

    /// With other parts, and not started.
    pub fn changed(
        disk: Rc<Disk>,
        config: Rc<MemoryConfig>,
        latency: Duration,
        change: impl FnOnce(&mut Parts),
    ) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let demo = OpenDemo::default();
        demo.options.set(latency);
        let made = Rc::clone(&demo.made);
        let fake = FakeBackend::new(contact("me"), []);
        let on_account = Rc::default();
        let connections: Rc<[Box<dyn Connection>]> = Rc::new([
            Box::new(demo),
            Box::new(Fake {
                backend: Rc::clone(&fake),
                history: disk.history.clone(),
                on_account: Rc::clone(&on_account),
            }),
        ]);
        let screen = Rc::new(Screen::default());
        let mut parts = Parts {
            archive: |history| Ok(Archive::here(history)),
            ..Parts::new(
                time.runtime.clone(),
                Rc::clone(&disk) as _,
                Some(Rc::clone(&config) as _),
                connections,
                Rc::clone(&screen) as _,
            )
        };
        change(&mut parts);
        let app = Rc::new(Snowdrop::new(parts).expect("everything is in place"));
        Self {
            time,
            disk,
            config,
            screen,
            app,
            demo: made,
            fake,
            on_account,
        }
    }

    pub fn demo(&self) -> DemoBackend {
        self.demo.borrow().clone().expect("it runs on the demo")
    }

    /// The connection finds out which account it is for.
    pub fn found_account(&self, account: &str) {
        let tell = self.on_account.borrow().clone();
        tell.expect("it runs on the other connection")(account);
    }

    /// Runs `work` on the app to its end.
    pub fn wait<T: 'static, W: Future<Output = T> + 'static>(
        &mut self,
        work: impl FnOnce(Rc<Snowdrop>) -> W,
    ) -> T {
        let done = self.time.block_on(work(Rc::clone(&self.app)));
        self.time.settle();
        done
    }

    pub fn start(&mut self) -> Result<()> {
        self.wait(|app| async move { app.start().await })
    }

    /// Loads the chat's newest messages, as showing it does.
    pub fn open(&mut self, chat: &ConversationId) {
        self.wait(|app| app.history.open(chat));
    }

    pub fn close(&mut self) {
        self.wait(|app| async move { app.close().await });
    }

    pub fn advance(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
    }

    pub fn run(&mut self, command: &str) -> bool {
        let done = self.app.commands.execute(command);
        let done = self.time.block_on(done);
        self.time.settle();
        done
    }

    /// The chat with Annika, whose safety number the demo changes.
    pub fn annika(&self) -> ConversationId {
        self.demo().world(|w| w.keys["dm-annika"].clone())
    }

    pub fn toasts(&self) -> Vec<String> {
        let ui = self.app.stores.ui.get();
        ui.toasts().iter().map(|t| t.message.clone()).collect()
    }
}
