//! A window's thread without a window, and the shell's own threads beside it.
#![allow(dead_code, reason = "each test uses its part")]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::LocalBoxFuture;
use snowdrop_core::Runtime;
use snowdrop_core::runtime::Platform;
use snowdrop_core::stores::settings::{DaemonMode, DesktopConnection};
use snowdrop_desktop::{Feed, ShellTransport, Worker, reports};
use snowdrop_domain::ids::Millis;
use snowdrop_shell::attachment_scratch::AttachmentScratch;
use snowdrop_shell::service::{EventSink, Paths, Service};
use snowdrop_shell::vault_bridge::VaultBridge;
use snowdrop_signal_cli::transport::{Incoming, Sink, StreamState, Transport};
use tempfile::TempDir;
use tokio::runtime::Builder;
use tokio::task::{LocalSet, spawn_local};
use tokio::time::sleep;

type Then = Box<dyn FnOnce()>;

/// Timers that wait to be let go, so that a test decides when a wait is over.
#[derive(Default)]
pub struct Held(RefCell<Vec<(Duration, Then)>>);

impl Held {
    /// Every wait so far, over now.
    pub fn release(&self) -> Vec<Duration> {
        let all = self.0.take();
        all.into_iter()
            .map(|(delay, then)| {
                then();
                delay
            })
            .collect()
    }

    pub fn waits(&self) -> usize {
        self.0.borrow().len()
    }
}

struct Local(Option<Rc<Held>>);

impl Platform for Local {
    fn now(&self) -> Millis {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |n| Millis::try_from(n.as_millis()).unwrap_or(0))
    }

    fn after(&self, delay: Duration, then: Then) {
        if let Some(held) = &self.0 {
            held.0.borrow_mut().push((delay, then));
            return;
        }
        spawn_local(async move {
            sleep(delay).await;
            then();
        });
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        spawn_local(task);
    }
}

pub fn runtime() -> Runtime {
    Runtime::new(Local(None))
}

/// Runs `test` as the window's thread would, with threads for the shell beside it.
pub fn on_a_window<F: Future<Output = ()>>(test: impl FnOnce(Worker) -> F) {
    let threads = Builder::new_multi_thread().enable_all().build().unwrap();
    let window = Builder::new_current_thread().enable_all().build().unwrap();
    let worker = Worker::new(threads.handle().clone());
    LocalSet::new().block_on(&window, test(worker));
    // A test that failed to end something must not wait for it.
    threads.shutdown_background();
}

pub async fn eventually(what: &str, check: impl Fn() -> bool) {
    for _ in 0..1000 {
        if check() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("waited in vain for {what}");
}

/// Everything the shell can still say has been said.
pub async fn quiet() {
    sleep(Duration::from_millis(150)).await;
}

/// The project's own stand-in for signal-cli. It needs Node, as the other checks do.
pub fn fake() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../scripts/fake-signal-cli/signal-cli"
    );
    let path = PathBuf::from(path).canonicalize().unwrap();
    path.to_str().unwrap().to_owned()
}

pub fn desktop() -> DesktopConnection {
    DesktopConnection {
        mode: DaemonMode::Spawn,
        binary_path: format!(" {} ", fake()),
        ..DesktopConnection::default()
    }
}

/// The shell's service on a folder of its own.
pub struct Shell {
    pub folder: TempDir,
    pub worker: Worker,
    pub service: Arc<Service>,
    pub feed: Rc<Feed>,
    pub sink: Arc<dyn EventSink>,
    pub scratch: Arc<AttachmentScratch>,
    pub runtime: Runtime,
    pub held: Rc<Held>,
}

impl Shell {
    /// `behaviour` is what the fake signal-cli is told.
    pub fn new(worker: Worker, behaviour: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("fake.json"), behaviour).unwrap();
        let (sink, reports) = reports();
        let paths = Paths {
            app_data_dir: folder.path().to_owned(),
            data_dir: folder.path().to_owned(),
            bundled: None,
        };
        let scratch = AttachmentScratch::new(folder.path().join("outgoing"));
        let held = Rc::new(Held::default());
        Self {
            worker,
            service: Service::new(paths, Arc::clone(&sink), VaultBridge::disabled()),
            feed: Feed::new(&runtime(), reports),
            sink,
            scratch: Arc::new(scratch),
            runtime: Runtime::new(Local(Some(Rc::clone(&held)))),
            held,
            folder,
        }
    }

    pub fn transport(&self, desktop: &DesktopConnection) -> ShellTransport {
        ShellTransport::new(
            self.runtime.clone(),
            self.worker.clone(),
            Arc::clone(&self.service),
            Rc::clone(&self.feed),
            desktop,
            Some(Arc::clone(&self.scratch)),
        )
    }

    pub async fn connected(&self) -> ShellTransport {
        let transport = self.transport(&desktop());
        transport.check().await.unwrap();
        transport
    }

    /// A file the fake wrote, or nothing.
    pub fn written(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.path().join(name)).unwrap_or_default()
    }

    pub async fn stop(self) {
        let service = Arc::clone(&self.service);
        self.worker
            .run(async move { service.shutdown().await })
            .await;
    }
}

/// What a subscription brings, in order.
#[derive(Clone, Default)]
pub struct Heard {
    pub lines: Rc<RefCell<Vec<String>>>,
    pub cursors: Rc<RefCell<Vec<String>>>,
    pub failed: Rc<Cell<Option<snowdrop_core::error::ErrorKind>>>,
}

impl Heard {
    pub fn sink(&self) -> Sink {
        let heard = self.clone();
        Rc::new(move |incoming| {
            let line = match incoming {
                Incoming::Event(event) => {
                    heard.cursors.borrow_mut().push(event.cursor);
                    let text = event.data.pointer("/envelope/dataMessage/message");
                    text.map_or(event.kind, |t| t.as_str().unwrap_or("?").to_owned())
                }
                Incoming::State(StreamState::Connecting { attempt }) => {
                    format!("connecting {attempt}")
                }
                Incoming::State(StreamState::Open) => "open".to_owned(),
                Incoming::State(StreamState::Waiting { attempt }) => format!("waiting {attempt}"),
                Incoming::State(StreamState::Failed(error)) => {
                    heard.failed.set(Some(error.kind));
                    "failed".to_owned()
                }
                Incoming::State(StreamState::Closed) => "closed".to_owned(),
            };
            heard.lines.borrow_mut().push(line);
        })
    }

    pub fn has(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|l| l == line)
    }

    pub fn take(&self) -> Vec<String> {
        self.lines.take()
    }
}
