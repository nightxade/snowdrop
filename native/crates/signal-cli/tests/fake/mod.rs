//! A scripted signal-cli behind the [`Transport`] seam, on a clock that only moves by hand.

#![allow(dead_code, reason = "each test binary uses a part of it")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use snowdrop_core::backend::{ChatBackend, Event};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind, Result, Runtime, Subscription};
use snowdrop_signal_cli::params::Params;
use snowdrop_signal_cli::transport::{
    Incoming, Relink, Sink, Stream, StreamState, Transport, TransportEvent,
};
use snowdrop_signal_cli::{Options, SignalCliBackend, Thumbnail, Thumbnailer, Values};

pub const NOW: i64 = 1_700_000_000_000;
pub const ME: &str = "00000000-0000-4000-8000-000000000001";
pub const MY_NUMBER: &str = "+15550100";
pub const ALICE: &str = "00000000-0000-4000-8000-00000000000a";
pub const ALICE_NUMBER: &str = "+15550111";
pub const BOB: &str = "00000000-0000-4000-8000-00000000000b";
pub const GROUP: &str = "Z3JvdXAtb25l";

#[derive(Clone)]
pub enum Reply {
    Result(Value),
    Error(i64, &'static str),
    Raw(Value),
    Fail(ErrorKind),
    Never,
    After(u64, Box<Reply>),
}

type Handler = Rc<dyn Fn(&Value) -> Reply>;

#[derive(Default)]
pub struct Fake {
    pub runtime: RefCell<Option<Runtime>>,
    pub handlers: RefCell<HashMap<String, Handler>>,
    /// Every request: method and parameters.
    pub calls: RefCell<Vec<(String, Value)>>,
    /// How many seconds each call was given.
    pub waits: RefCell<Vec<(String, u64)>>,
    /// Requests being answered: a dropped one leaves.
    pub open: Rc<Cell<usize>>,
    pub most_open: Cell<usize>,
    pub sink: RefCell<Option<Sink>>,
    pub streams: Rc<Cell<usize>>,
    pub subscriptions: RefCell<Vec<(Option<String>, String)>>,
    pub hurried: Rc<Cell<usize>>,
    pub acknowledged: RefCell<Vec<String>>,
    pub staged: RefCell<Vec<String>>,
    pub unstaged: RefCell<Vec<String>>,
    pub no_staging: Cell<bool>,
    pub quiet: Cell<bool>,
    pub restarts: Cell<usize>,
    pub relink: Option<FakeRelink>,
}

#[derive(Default)]
pub struct FakeRelink {
    pub refused: Cell<bool>,
    pub same_account: Cell<bool>,
    pub begun: RefCell<Vec<String>>,
}

#[async_trait(?Send)]
impl Relink for FakeRelink {
    async fn refused(&self, _account: &str) -> Result<bool> {
        Ok(self.refused.get())
    }

    async fn begin(&self, account: &str) -> Result<()> {
        self.begun.borrow_mut().push(account.to_owned());
        Ok(())
    }

    async fn complete(&self) -> Result<bool> {
        Ok(self.same_account.get())
    }

    async fn cancel(&self) -> Result<()> {
        Ok(())
    }
}

struct Open(Rc<Cell<usize>>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

struct FakeStream {
    streams: Rc<Cell<usize>>,
    hurried: Rc<Cell<usize>>,
}

impl Stream for FakeStream {
    fn reconnect_now(&self) {
        self.hurried.set(self.hurried.get() + 1);
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.streams.set(self.streams.get() - 1);
    }
}

impl Fake {
    pub fn on(&self, method: &str, result: Value) {
        self.reply(method, Reply::Result(result));
    }

    pub fn reply(&self, method: &str, reply: Reply) {
        self.on_with(method, move |_| reply.clone());
    }

    pub fn on_with(&self, method: &str, handler: impl Fn(&Value) -> Reply + 'static) {
        self.handlers
            .borrow_mut()
            .insert(method.to_owned(), Rc::new(handler));
    }

    pub fn methods(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|c| c.0.clone()).collect()
    }

    pub fn params(&self, method: &str) -> Vec<Value> {
        let calls = self.calls.borrow();
        let of = calls.iter().filter(|c| c.0 == method);
        of.map(|c| c.1.clone()).collect()
    }

    pub fn last(&self, method: &str) -> Value {
        self.params(method).pop().expect("the method was called")
    }

    pub fn count(&self, method: &str) -> usize {
        self.params(method).len()
    }
}

#[async_trait(?Send)]
impl Transport for Fake {
    async fn check(&self) -> Result<()> {
        Ok(())
    }

    async fn restart(&self) -> Result<()> {
        self.restarts.set(self.restarts.get() + 1);
        Ok(())
    }

    fn relink(&self) -> Option<&dyn Relink> {
        self.relink.as_ref().map(|r| r as &dyn Relink)
    }

    fn delivers_notifications(&self) -> bool {
        !self.quiet.get()
    }

    async fn request(
        &self,
        method: &str,
        params: Option<Params>,
        timeout: Duration,
    ) -> Result<Value> {
        let params = params.map_or(Value::Null, Value::Object);
        self.calls
            .borrow_mut()
            .push((method.to_owned(), params.clone()));
        self.waits
            .borrow_mut()
            .push((method.to_owned(), timeout.as_secs()));
        self.open.set(self.open.get() + 1);
        self.most_open
            .set(self.most_open.get().max(self.open.get()));
        let _open = Open(Rc::clone(&self.open));
        let handler = self.handlers.borrow().get(method).cloned();
        let mut reply = handler.map_or(Reply::Result(json!({})), |h| h(&params));
        loop {
            return match reply {
                Reply::Result(result) => Ok(json!({ "result": result })),
                Reply::Error(code, message) => {
                    Ok(json!({ "error": { "code": code, "message": message } }))
                }
                Reply::Raw(raw) => Ok(raw),
                Reply::Fail(kind) => Err(Error::new(kind, "the transport says no")),
                Reply::Never => std::future::pending().await,
                Reply::After(ms, then) => {
                    let runtime = self.runtime.borrow().clone().expect("a runtime");
                    runtime.sleep(Duration::from_millis(ms)).await;
                    reply = *then;
                    continue;
                }
            };
        }
    }

    fn subscribe(
        &self,
        account: Option<String>,
        resume_from: String,
        sink: Sink,
    ) -> Box<dyn Stream> {
        self.subscriptions.borrow_mut().push((account, resume_from));
        self.sink.replace(Some(sink));
        self.streams.set(self.streams.get() + 1);
        Box::new(FakeStream {
            streams: Rc::clone(&self.streams),
            hurried: Rc::clone(&self.hurried),
        })
    }

    fn acknowledge(&self, cursor: &str) {
        self.acknowledged.borrow_mut().push(cursor.to_owned());
    }

    fn resume_scope(&self) -> String {
        "test".to_owned()
    }

    async fn read(&self, _path: &Path) -> Result<Vec<u8>> {
        Ok(b"from disk".to_vec())
    }

    async fn stage(&self, _bytes: &[u8], file_name: &str) -> Result<String> {
        if self.no_staging.get() {
            return Err(Error::new(ErrorKind::Io, "no folder"));
        }
        let path = format!("/staged/{file_name}");
        self.staged.borrow_mut().push(path.clone());
        Ok(path)
    }

    fn unstage(&self, path: &str) {
        self.unstaged.borrow_mut().push(path.to_owned());
    }
}

#[derive(Default)]
pub struct Stored(pub RefCell<HashMap<String, String>>);

impl Values for Stored {
    fn get(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) {
        self.0.borrow_mut().insert(key.to_owned(), value.to_owned());
    }
}

pub struct Kit {
    pub time: TestRuntime,
    pub fake: Rc<Fake>,
    pub values: Rc<Stored>,
    pub selected: Rc<RefCell<Vec<String>>>,
    pub backend: SignalCliBackend,
    pub events: Rc<RefCell<Vec<Event>>>,
    _subscription: Subscription,
}

pub fn account_rows() -> Value {
    json!([{ "number": MY_NUMBER, "aci": ME }])
}

pub fn group_row(name: &str, members: &[&str], admins: &[&str]) -> Value {
    let people = |ids: &[&str]| {
        ids.iter()
            .map(|id| json!({ "uuid": id }))
            .collect::<Vec<_>>()
    };
    json!({
        "id": GROUP,
        "name": name,
        "isMember": true,
        "members": people(members),
        "admins": people(admins),
    })
}

/// A signal-cli with one account, nobody in it, a recent version.
pub fn defaults(fake: &Fake) {
    fake.on(
        "version",
        json!({ "version": "0.14.0+snowdrop-history.99" }),
    );
    fake.on("listAccounts", account_rows());
    fake.on("listGroups", json!([]));
    fake.on("listContacts", json!([]));
}

pub fn kit_of(fake: Fake, account: Option<&str>) -> Kit {
    let time = TestRuntime::starting_at(NOW);
    let fake = Rc::new(fake);
    fake.runtime.replace(Some(time.runtime.clone()));
    let values = Rc::new(Stored::default());
    let selected = Rc::new(RefCell::new(Vec::new()));
    let told = Rc::clone(&selected);
    let thumbnailer: Thumbnailer = Rc::new(|_| {
        Box::pin(async {
            Some(Thumbnail {
                url: "data:image/webp;base64,AAAA".to_owned(),
                width: 640,
                height: 480,
            })
        })
    });
    let options = Options {
        account: account.map(str::to_owned),
        on_account_selected: Some(Rc::new(move |a: &str| told.borrow_mut().push(a.to_owned()))),
        values: Rc::clone(&values) as Rc<dyn Values>,
        thumbnailer: Some(thumbnailer),
    };
    let transport = Rc::clone(&fake) as Rc<dyn Transport>;
    let backend = SignalCliBackend::new(time.runtime.clone(), transport, options);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&events);
    let subscription =
        backend.subscribe(Rc::new(move |e: &Event| seen.borrow_mut().push(e.clone())));
    Kit {
        time,
        fake,
        values,
        selected,
        backend,
        events,
        _subscription: subscription,
    }
}

pub fn kit() -> Kit {
    let fake = Fake::default();
    defaults(&fake);
    kit_of(fake, None)
}

/// Connected, the stream open, everything settled, no calls or events left over.
pub fn connected() -> Kit {
    let mut kit = kit();
    kit.connect().expect("connects");
    kit
}

impl Kit {
    /// Runs one call of the backend to its end.
    pub fn run<T, F>(&mut self, work: impl FnOnce(SignalCliBackend) -> F) -> T
    where
        T: 'static,
        F: Future<Output = T> + 'static,
    {
        let work = work(self.backend.clone());
        self.time.block_on(work)
    }

    pub fn connect(&mut self) -> Result<()> {
        let result = self.run(|b| async move { b.connect().await });
        self.time.settle();
        result
    }

    pub fn open(&mut self) {
        self.state(StreamState::Open);
    }

    pub fn incoming(&mut self, incoming: Incoming) {
        let sink = self.fake.sink.borrow().clone().expect("subscribed");
        sink(incoming);
        self.time.settle();
    }

    pub fn state(&mut self, state: StreamState) {
        self.incoming(Incoming::State(state));
    }

    pub fn event(&mut self, kind: &str, data: Value, cursor: &str) {
        self.incoming(Incoming::Event(TransportEvent {
            kind: kind.to_owned(),
            data,
            cursor: cursor.to_owned(),
        }));
    }

    pub fn receive(&mut self, envelope: Value, cursor: &str) {
        self.event("receive", json!({ "envelope": envelope }), cursor);
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    pub fn forget(&mut self) {
        self.events.borrow_mut().clear();
        self.fake.calls.borrow_mut().clear();
    }

    pub fn pass(&mut self, seconds: u64) {
        self.time.advance(Duration::from_secs(seconds));
    }
}

/// A text message from someone.
pub fn text(from: &str, at: i64, message: &str) -> Value {
    json!({
        "sourceUuid": from,
        "timestamp": at,
        "dataMessage": { "timestamp": at, "message": message },
    })
}

pub fn in_group(mut envelope: Value, revision_change: bool) -> Value {
    let kind = if revision_change { "UPDATE" } else { "DELIVER" };
    envelope["dataMessage"]["groupInfo"] = json!({ "groupId": GROUP, "type": kind });
    envelope
}

/// Short names of the events, for asserting on order.
pub fn names(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            Event::Message { message, .. } => message
                .system_text
                .clone()
                .unwrap_or_else(|| format!("message:{}", message.body)),
            Event::ConversationUpdated(c) => format!("chat:{}", c.title),
            Event::Checkpoint(c) => format!("checkpoint:{c}"),
            other => {
                let written = format!("{other:?}");
                let end = written.find(['(', '{', ' ']).unwrap_or(written.len());
                written[..end].to_owned()
            }
        })
        .collect()
}
