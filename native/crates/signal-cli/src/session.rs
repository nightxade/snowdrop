//! One connection to one account. Everything that runs while connected belongs to it, so closing
//! it stops all of that.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::rc::{Rc, Weak};
use std::task::Poll;
use std::time::Duration;

use futures_channel::mpsc;
use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;
use futures_util::stream::FuturesUnordered;
use serde_json::Value;
use snowdrop_core::backend::Event;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::runtime::{Task, Timer};
use snowdrop_core::services::Queue;
use snowdrop_core::{Result, Runtime};
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

use crate::backend::{Account, Env};
use crate::directory::Directory;
use crate::group_changes::GroupChangeTracker;
use crate::identity::SelfIdentity;
use crate::listings::Slot;
use crate::normalise::directory::to_direct_conversation;
use crate::params::{Params, target_params};
use crate::peers::DirectPeers;
use crate::rpc::{self, Call};
use crate::storage_keys::{cursor_storage_key, left_groups_storage_key, peers_storage_key};
use crate::transport::{Incoming, Sink, StreamState};

const REFUSED_CHECK: Duration = Duration::from_secs(30);
const GROUP_BACKOFF_SECS: [u64; 4] = [5, 20, 60, 180];

/// Work that goes on beside everything else until this is dropped.
pub(crate) struct Background {
    jobs: mpsc::UnboundedSender<LocalBoxFuture<'static, ()>>,
    _worker: Task,
}

impl Background {
    fn new(runtime: &Runtime) -> Self {
        let (jobs, mut asked) = mpsc::unbounded::<LocalBoxFuture<'static, ()>>();
        let mut running = FuturesUnordered::new();
        let worker = runtime.spawn(poll_fn(move |context| {
            while let Poll::Ready(Some(job)) = asked.poll_next_unpin(context) {
                running.push(job);
            }
            while let Poll::Ready(Some(())) = running.poll_next_unpin(context) {}
            Poll::Pending
        }));
        Self {
            jobs,
            _worker: worker,
        }
    }
}

/// What is under way. Taken apart when the session closes.
pub(crate) struct Running {
    /// The events, applied one after another.
    pub queue: Queue,
    background: Background,
    stream: Option<Box<dyn crate::transport::Stream>>,
    /// The next contacts listing somebody asked for.
    pub refresh: Option<Timer>,
    refusal: Option<Timer>,
}

pub(crate) struct Session {
    pub env: Rc<Env>,
    /// What calls name, when the daemon serves several accounts.
    pub account: Option<String>,
    pub identity: RefCell<SelfIdentity>,
    pub peers: RefCell<DirectPeers>,
    pub directory: RefCell<Directory>,
    pub group_changes: RefCell<GroupChangeTracker>,
    pub running: RefCell<Option<Running>>,
    pub contacts_slot: RefCell<Option<Slot>>,
    pub groups_slot: RefCell<Option<Slot>>,
    /// Batches of events not yet passed on.
    pub batches: Cell<usize>,
    /// The stream gave up.
    lost: Cell<bool>,
    pub history_sticker_pack: bool,
    pub messaging: crate::messaging::Memory,
    pub archive: crate::archive::Memory,
    pub files: crate::files::Memory,
    pub stickers: crate::stickers::Memory,
}

impl Session {
    pub fn new(env: Rc<Env>, account: &Account, history_sticker_pack: bool) -> Rc<Self> {
        let preferred = env.preferred.borrow().clone();
        let number_is_preferred = account.number.is_some() && account.number == preferred;
        let own = if number_is_preferred {
            account.number.clone()
        } else {
            account.aci.clone()
        };
        let own = own.or_else(|| account.number.clone()).unwrap_or_default();
        let others = [account.aci.as_deref(), account.number.as_deref()];
        let identity = SelfIdentity::new(&own, others.into_iter().flatten());
        let values = &env.options.values;
        let peers = DirectPeers::load(values.get(&peers_storage_key(&own)).as_deref());
        let mut directory = Directory::default();
        directory.load_left(values.get(&left_groups_storage_key(&own)).as_deref());
        env.prefer(&own);
        let running = Running {
            queue: Queue::new(&env.runtime),
            background: Background::new(&env.runtime),
            stream: None,
            refresh: None,
            refusal: None,
        };
        Rc::new(Self {
            account: account.multi.then(|| own.clone()),
            identity: RefCell::new(identity),
            peers: RefCell::new(peers),
            directory: RefCell::new(directory),
            group_changes: RefCell::default(),
            running: RefCell::new(Some(running)),
            contacts_slot: RefCell::default(),
            groups_slot: RefCell::default(),
            batches: Cell::new(0),
            lost: Cell::new(false),
            history_sticker_pack,
            messaging: crate::messaging::Memory::default(),
            archive: crate::archive::Memory::default(),
            files: crate::files::Memory::default(),
            stickers: crate::stickers::Memory::default(),
            env,
        })
    }

    /// Stops everything that runs for this connection.
    pub fn close(&self) {
        let running = self.running.take();
        // Dropped with nothing borrowed: unsubscribing may call back.
        drop(running);
        self.contacts_slot.take();
        self.groups_slot.take();
        self.group_changes.borrow_mut().clear();
        self.files.clear();
    }

    pub fn self_id(&self) -> String {
        self.identity.borrow().self_id().to_owned()
    }

    pub fn me_id(&self) -> ContactId {
        ContactId::from(self.identity.borrow().self_id())
    }

    pub fn is_self(&self, id: &str) -> bool {
        self.identity.borrow().is_self(id)
    }

    pub fn now(&self) -> Millis {
        self.env.runtime.now()
    }

    pub fn emit(&self, event: &Event) {
        self.env.events.emit(event);
    }

    /// Runs beside everything else; dropped when the session closes.
    pub fn behind(&self, work: impl Future<Output = ()> + 'static) {
        if let Some(running) = self.running.borrow().as_ref() {
            // The worker lives as long as `running`.
            let _ = running.background.jobs.unbounded_send(Box::pin(work));
        }
    }

    pub async fn call(&self, what: Call<'_>) -> Result<Value> {
        let account = self.account.as_deref();
        rpc::call(&self.env.runtime, &*self.env.transport, account, what).await
    }

    /// Stores what has been learnt about people's numbers and ACIs.
    pub fn save_peers(&self) {
        let unsaved = self.peers.borrow_mut().take_unsaved();
        if let Some(value) = unsaved {
            let key = peers_storage_key(&self.self_id());
            self.env.options.values.set(&key, &value);
        }
    }

    pub fn save_left(&self, value: &str) {
        let key = left_groups_storage_key(&self.self_id());
        self.env.options.values.set(&key, value);
    }

    pub fn cursor_key(&self) -> String {
        cursor_storage_key(&self.env.transport.resume_scope(), &self.self_id())
    }

    /// The parameters that name `chat`.
    pub fn target(&self, chat: &ConversationId) -> Result<Params> {
        let peers = self.peers.borrow();
        let address_for = |id: &str| peers.address_for(id).map(str::to_owned);
        target_params(chat, &self.identity.borrow(), &address_for)
    }

    pub fn direct_conversation(&self, peer: &str, at: Millis) -> Conversation {
        let peer = ContactId::from(self.peers.borrow().resolve(peer));
        let directory = self.directory.borrow();
        to_direct_conversation(
            &peer,
            &self.me_id(),
            directory.contact(&peer),
            directory.dm_timer(&peer),
            at,
        )
    }

    pub fn open_stream(self: &Rc<Self>) {
        let resume_from = self.env.options.values.get(&self.cursor_key());
        let session = Rc::downgrade(self);
        let sink: Sink = Rc::new(move |incoming| {
            let Some(session) = Weak::upgrade(&session) else {
                return;
            };
            match incoming {
                Incoming::Event(event) => session.on_event(event),
                Incoming::State(state) => session.on_state(&state),
            }
        });
        let stream = self.env.transport.subscribe(
            self.account.clone(),
            resume_from.unwrap_or_default(),
            sink,
        );
        let stale = {
            let mut running = self.running.borrow_mut();
            match running.as_mut() {
                Some(running) if !self.lost.get() => {
                    running.stream = Some(stream);
                    None
                }
                _ => Some(stream),
            }
        };
        drop(stale);
    }

    /// `false`: there is no stream left to hurry.
    pub fn reconnect_now(&self) -> bool {
        let running = self.running.borrow();
        let Some(stream) = running.as_ref().and_then(|r| r.stream.as_ref()) else {
            return false;
        };
        stream.reconnect_now();
        true
    }

    fn on_state(&self, state: &StreamState) {
        if self.running.borrow().is_none() {
            return;
        }
        match state {
            StreamState::Open => self.env.set_status(ConnectionStatus::Online),
            StreamState::Connecting { .. } => {
                if self.env.status.get() != ConnectionStatus::Offline {
                    self.env.set_status(ConnectionStatus::Connecting);
                }
            }
            // One failed try is not yet "offline".
            StreamState::Waiting { attempt } => self.env.set_status(if *attempt >= 2 {
                ConnectionStatus::Offline
            } else {
                ConnectionStatus::Connecting
            }),
            StreamState::Failed(error) => {
                log::warn!("the event stream gave up: {error}");
                self.lost.set(true);
                let stream = self
                    .running
                    .borrow_mut()
                    .as_mut()
                    .and_then(|r| r.stream.take());
                drop(stream);
                self.env.set_status(ConnectionStatus::Error);
            }
            StreamState::Closed => {}
        }
    }

    /// The phone's first sync usually has not landed yet right after linking, so the groups are
    /// listed a few more times, until their number settles.
    pub fn back_off_groups(self: &Rc<Self>) {
        let session = Rc::clone(self);
        self.behind(async move {
            let mut last = session.directory.borrow().groups().count();
            for seconds in GROUP_BACKOFF_SECS {
                session
                    .env
                    .runtime
                    .sleep(Duration::from_secs(seconds))
                    .await;
                if session.load_groups(true).await.is_err() {
                    continue;
                }
                let count = session.directory.borrow().groups().count();
                if count > 0 && count == last {
                    break;
                }
                last = count;
            }
        });
    }

    pub fn watch_for_refusal(self: &Rc<Self>) {
        if self.env.transport.relink().is_none() {
            return;
        }
        let session = Rc::downgrade(self);
        let timer = self.env.runtime.after(REFUSED_CHECK, move || {
            let Some(session) = Weak::upgrade(&session) else {
                return;
            };
            let asking = Rc::clone(&session);
            session.behind(async move {
                if asking.env.is_refused().await {
                    asking.emit(&Event::AccountRefused);
                } else {
                    asking.watch_for_refusal();
                }
            });
        });
        if let Some(running) = self.running.borrow_mut().as_mut() {
            running.refusal = Some(timer);
        }
    }
}

/// A call that fails when the session it was made for has closed meanwhile.
pub(crate) fn gone() -> snowdrop_core::Error {
    crate::errors::failure(ErrorKind::Aborted, "Disconnected")
}
