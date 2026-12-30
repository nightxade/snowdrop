//! Time that moves only when told to, a backend that does as told, and made-up data.

mod backend;
mod computer;
mod config;
mod old_app;
mod signal_cli;
mod storage;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use futures_executor::{LocalPool, LocalSpawner};
use futures_util::future::LocalBoxFuture;
use futures_util::task::LocalSpawnExt;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, Message, Seq};

use crate::Archive;
use crate::runtime::{Platform, Runtime};
use crate::services::{App, Stores};

pub use backend::{Answers, FakeBackend};
pub use computer::FakeComputer;
pub use config::MemoryConfig;
pub use old_app::FakeOldApp;
pub use signal_cli::FakeSignalCli;
pub use storage::FakeStorage;

type Due = BTreeMap<(Millis, u64), Box<dyn FnOnce()>>;

#[derive(Default)]
struct Timers {
    now: Cell<Millis>,
    next: Cell<u64>,
    due: RefCell<Due>,
}

struct Virtual {
    timers: Rc<Timers>,
    spawner: LocalSpawner,
}

impl Platform for Virtual {
    fn now(&self) -> Millis {
        self.timers.now.get()
    }

    fn after(&self, delay: Duration, then: Box<dyn FnOnce()>) {
        let delay = Millis::try_from(delay.as_millis()).unwrap_or(Millis::MAX);
        let order = self.timers.next.get();
        self.timers.next.set(order + 1);
        let at = self.timers.now.get().saturating_add(delay);
        self.timers.due.borrow_mut().insert((at, order), then);
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.spawner
            .spawn_local(task)
            .expect("the test's executor is there");
    }
}

/// An executor and clock for one test. Nothing in it waits for real.
pub struct TestRuntime {
    pool: LocalPool,
    timers: Rc<Timers>,
    pub runtime: Runtime,
}

impl fmt::Debug for TestRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestRuntime")
            .field("now", &self.timers.now)
            .finish_non_exhaustive()
    }
}

impl TestRuntime {
    pub fn starting_at(now: Millis) -> Self {
        let pool = LocalPool::new();
        let timers = Rc::new(Timers::default());
        timers.now.set(now);
        let runtime = Runtime::new(Virtual {
            timers: Rc::clone(&timers),
            spawner: pool.spawner(),
        });
        Self {
            pool,
            timers,
            runtime,
        }
    }

    /// Lets every task go on until all of them wait for something.
    pub fn settle(&mut self) {
        self.pool.run_until_stalled();
    }

    /// Moves the clock on, running each timer at its own time and settling after it.
    pub fn advance(&mut self, by: Duration) {
        let by = Millis::try_from(by.as_millis()).expect("a sensible time");
        let end = self.timers.now.get() + by;
        self.settle();
        loop {
            let next = {
                let mut due = self.timers.due.borrow_mut();
                match due.first_entry() {
                    Some(first) if first.key().0 <= end => Some(first.remove_entry()),
                    _ => None,
                }
            };
            let Some(((at, _), then)) = next else { break };
            self.timers.now.set(at);
            then();
            self.settle();
        }
        self.timers.now.set(end);
    }

    /// Runs `work` to its end, moving the clock on whenever everything waits for it.
    pub fn block_on<T: 'static>(&mut self, work: impl Future<Output = T> + 'static) -> T {
        let result = Rc::new(RefCell::new(None));
        let into = Rc::clone(&result);
        self.runtime
            .spawn(async move {
                let done = work.await;
                into.borrow_mut().replace(done);
            })
            .detach();
        loop {
            self.settle();
            if let Some(done) = result.borrow_mut().take() {
                return done;
            }
            let next = self.timers.due.borrow().keys().next().map(|(at, _)| *at);
            let wait = next.expect("the work waits for something that never happens")
                - self.timers.now.get();
            self.advance(Duration::from_millis(wait.unsigned_abs()));
        }
    }
}

/// An app on made-up state: an empty history in memory, and `backend`.
pub fn app(time: &TestRuntime, backend: &Rc<FakeBackend>) -> Rc<App> {
    let history = snowdrop_history::History::in_memory().expect("a history in memory opens");
    Rc::new(App {
        runtime: time.runtime.clone(),
        backend: Rc::clone(backend) as Rc<dyn crate::backend::ChatBackend>,
        archive: Archive::here(history),
        stores: Stores::default(),
        closing: crate::Closing::default(),
    })
}

/// Someone made up, whose name is their id.
pub fn contact(id: &str) -> Contact {
    Contact {
        id: ContactId::from(id),
        name: id.to_owned(),
        ..Contact::default()
    }
}

/// Lets every other task that can go on do so first.
pub async fn give_way() {
    let mut gave = false;
    std::future::poll_fn(|cx| {
        if std::mem::replace(&mut gave, true) {
            return Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

/// A message in the chat `group:default`. Its place is its send time, so tests can think in that
/// alone.
pub fn message(author: &str, sent_at: Millis) -> Message {
    let chat = ConversationId::group("default");
    Message {
        seq: i32::try_from(sent_at).ok().map(Seq::from),
        ..Message::new(chat, ContactId::from(author), sent_at)
    }
}
