//! Keeps the app in step with the backend: connects and stays connected, holds events back until
//! the first sync is done, then applies them one after another.

use std::cell::{Cell, OnceCell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, ready};
use indexmap::IndexMap;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::History;

use super::account_snapshot::AccountSnapshot;
use super::attachment_cleanup::AttachmentCleanup;
use super::catch_up::{CEILING, CatchUp, CatchUpEvent, End, SIGNALLED_CEILING};
use super::contact_lines::contact_change_lines;
use super::delete_sync::{DeleteSyncService, RemovalHooks};
use super::deleted_messages::DeletedMessages;
use super::directory::Directory;
use super::early::Early;
use super::expiry::{Expiry, ExpiryHost};
use super::first_sync::FirstSync;
use super::identities::IdentityService;
use super::inbox::{Inbox, InboxHost, News};
use super::message_requests::MessageRequestService;
use super::phone_privacy::PhonePrivacyService;
use super::post_connect::{PostConnect, Stage};
use super::read_state::ReadState;
use super::{App, Queue, previews};
use crate::backend::{Event, Feature};
use crate::emitter::{Emitter, Subscription};
use crate::error::{Error, ErrorKind, Result};
use crate::runtime::{Task, Timer};
use crate::stores::privacy::PhonePrivacyState;
use crate::stores::session::{Backfill, Session};

/// How long a stop waits for steps after the connect that are still running.
const STEPS_WAIT: Duration = Duration::from_secs(2);

/// After a failure it tries again by itself: after 2 s, then twice as long each time, up to a
/// minute, each wait up to a tenth shorter at random so that many windows do not knock at once.
const RECONNECT_FIRST: Duration = Duration::from_secs(2);
const RECONNECT_MAX: Duration = Duration::from_secs(60);
const RECONNECT_JITTER: f64 = 0.1;

/// The backend has tried to load the account a few times itself by then.
const ACCOUNT_RETRY: Duration = Duration::from_secs(60);

/// Failures worth another try without the user: the daemon does not answer (yet), or the stream
/// broke. Any other needs them, or has its own retry.
fn is_passing(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Unreachable
            | ErrorKind::Timeout
            | ErrorKind::ConnectionLost
            | ErrorKind::Internal
            | ErrorKind::Io
    )
}

/// What to log of a "failure" that is a step of setting up, which has its own screen.
fn setup_step(kind: ErrorKind) -> Option<&'static str> {
    Some(match kind {
        ErrorKind::NotInstalled => "signal-cli isn't installed yet",
        ErrorKind::NoAccount => "no linked account yet; showing the link screen",
        ErrorKind::AccountRequired => "signal-cli needs an account number",
        ErrorKind::AccountRefused => "Signal refused this computer; offering to link it again",
        ErrorKind::StorageLocked => "the storage is locked; showing the unlock screen",
        _ => return None,
    })
}

/// What it works with that others use too.
#[derive(Debug)]
pub struct Parts {
    pub early: Rc<Early>,
    pub deleted: DeletedMessages,
    pub cleanup: AttachmentCleanup,
    pub identities: IdentityService,
    pub snapshot: AccountSnapshot,
    /// What the app does after a connect.
    pub steps: PostConnect,
}

/// Something to apply in its turn.
enum Job {
    Event(Event),
    /// A line about a contact who changed.
    Line(Box<Message>),
    /// The backlog has arrived. `epoch`: the catch-up that went on when this came.
    CaughtUp {
        epoch: u64,
        stale: bool,
    },
}

struct Starting {
    answer: Shared<oneshot::Receiver<Result<()>>>,
    _task: Task,
}

struct Inner {
    app: Rc<App>,
    parts: Parts,
    /// Answers given on the phone; set once, as it needs the read state built here.
    requests: OnceCell<MessageRequestService>,
    directory: Directory,
    expiry: Expiry,
    reads: ReadState,
    privacy: PhonePrivacyService,
    delete_sync: DeleteSyncService,
    inbox: Inbox,
    catch_up: CatchUp,
    news: Emitter<News>,
    /// From 0 up to 1.
    random: Box<dyn Fn() -> f64>,

    /// Connected and synced once, and not stopped since.
    connected: Cell<bool>,
    starting: RefCell<Option<Starting>>,
    events: RefCell<Option<Subscription>>,
    queue: RefCell<Queue>,
    /// What waits for the first sync; `None` once that is done. It outlasts a failed start: the
    /// daemon has let go of what it delivered.
    held: RefCell<Option<Vec<Job>>>,
    /// Contacts announced during the first sync.
    announced: RefCell<Option<IndexMap<ContactId, Contact>>>,
    after_ready: RefCell<Queue>,

    reconnect: RefCell<Option<Timer>>,
    tries: Cell<u32>,
    account_retry: RefCell<Option<Timer>>,
    typing_ends: RefCell<Option<Timer>>,
    privacy_read: RefCell<Option<Task>>,

    /// Counts catch-ups, so that the end of an earlier one does not end this one.
    epoch: Cell<u64>,
    /// The backend's own number of its latest catch-up.
    backend_epoch: Cell<u64>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct Sync(Rc<Inner>);

impl fmt::Debug for Sync {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sync")
            .field("connected", &self.0.connected)
            .finish_non_exhaustive()
    }
}

/// The way back for the services it owns.
#[derive(Clone)]
struct Host(Weak<Inner>);

impl Host {
    fn sync(&self) -> Option<Sync> {
        self.0.upgrade().map(Sync)
    }
}

impl ExpiryHost for Host {
    fn queue(&self, purge: LocalBoxFuture<'static, Result<()>>) {
        if let Some(Sync(this)) = self.sync() {
            this.queue.borrow().push("purging expired messages", purge);
        }
    }

    fn expired(&self, messages: &[MessageId]) {
        if let Some(Sync(this)) = self.sync() {
            this.parts.deleted.add_expired(messages);
        }
    }

    fn removed(&self, messages: &[Message]) {
        if let Some(Sync(this)) = self.sync() {
            this.parts.cleanup.release(messages);
            for message in messages {
                this.inbox.removed(message);
            }
        }
    }
}

impl InboxHost for Host {
    fn was_deleted(&self, message: &MessageId) -> bool {
        self.sync()
            .is_some_and(|s| s.0.parts.deleted.is_tombstoned(message))
    }

    fn cleared_up_to(&self, chat: &ConversationId) -> Option<Millis> {
        self.sync()?.0.parts.deleted.cleared_up_to(chat)
    }

    fn release_attachments(&self, message: &Message) {
        if let Some(Sync(this)) = self.sync() {
            this.parts.cleanup.release([message]);
        }
    }

    fn message_handled(&self) {
        if let Some(Sync(this)) = self.sync() {
            this.catch_up.message_arrived();
        }
    }

    fn news(&self, news: News) {
        if let Some(Sync(this)) = self.sync() {
            this.news.emit(&news);
        }
    }
}

impl RemovalHooks for Host {
    fn announce_removed(&self, message: &Message) {
        if let Some(Sync(this)) = self.sync() {
            this.inbox.removed(message);
        }
    }

    fn remember_purged(&self, id: &MessageId) {
        if let Some(Sync(this)) = self.sync() {
            this.expiry.remember(id.clone());
        }
    }

    fn preview_after_removal(
        &self,
        chat: ConversationId,
        removed: MessageId,
    ) -> LocalBoxFuture<'static, Result<()>> {
        let Some(Sync(this)) = self.sync() else {
            return Box::pin(ready(Ok(())));
        };
        Box::pin(async move { previews::replace(&this.app, &chat, &removed).await })
    }
}

fn catch_up(app: &Rc<App>, host: &Host) -> CatchUp {
    let (busy, session) = (host.clone(), app.stores.session.clone());
    let signals = Rc::clone(app);
    CatchUp::new(
        app.runtime.clone(),
        move || busy.sync().is_some_and(|s| s.is_busy()),
        move |event| {
            let going = matches!(event, CatchUpEvent::Started { .. });
            session.update(|s| s.set_catching_up(going));
            // Counts and reasons, so that a sidebar that flickers after a sleep can be explained. A
            // backend that says when it ends did not if this ran into the ceiling.
            let broken = matches!(
                event,
                CatchUpEvent::Ended {
                    why: End::Ceiling,
                    ..
                }
            ) && signals.can(Feature::CatchingUpSignal);
            let level = if broken {
                log::Level::Warn
            } else {
                log::Level::Info
            };
            log::log!(level, "catching up: {event:?}");
        },
    )
}

impl Sync {
    pub fn new(app: Rc<App>, parts: Parts, random: impl Fn() -> f64 + 'static) -> Self {
        Self(Rc::new_cyclic(|this| {
            let host = Host(Weak::clone(this));
            let expiry = Expiry::new(Rc::clone(&app), host.clone());
            let countdowns = expiry.clone();
            let reads = ReadState::new(Rc::clone(&app), move |at| countdowns.note_expiry(at));
            let directory = Directory::new(Rc::clone(&app));
            Inner {
                inbox: Inbox::new(
                    Rc::clone(&app),
                    Rc::clone(&parts.early),
                    directory.clone(),
                    expiry.clone(),
                    reads.clone(),
                    host.clone(),
                ),
                delete_sync: DeleteSyncService::new(
                    Rc::clone(&app),
                    parts.deleted.clone(),
                    parts.cleanup.clone(),
                    Rc::new(host.clone()),
                ),
                catch_up: catch_up(&app, &host),
                privacy: PhonePrivacyService::new(Rc::clone(&app)),
                requests: OnceCell::new(),
                news: Emitter::default(),
                random: Box::new(random),
                connected: Cell::new(false),
                starting: RefCell::default(),
                events: RefCell::default(),
                queue: RefCell::new(Queue::new(&app.runtime)),
                held: RefCell::new(Some(Vec::new())),
                announced: RefCell::default(),
                after_ready: RefCell::new(Queue::new(&app.runtime)),
                reconnect: RefCell::default(),
                tries: Cell::new(0),
                account_retry: RefCell::default(),
                typing_ends: RefCell::default(),
                privacy_read: RefCell::default(),
                epoch: Cell::new(0),
                backend_epoch: Cell::new(0),
                directory,
                expiry,
                reads,
                parts,
                app,
            }
        }))
    }

    /// Who applies what the user answers to a message request on the phone.
    pub fn answer_requests_with(&self, requests: MessageRequestService) {
        // A second one would mean the app was put together twice.
        let set = self.0.requests.set(requests);
        debug_assert!(set.is_ok(), "message requests are set once");
    }

    pub(super) fn parts(&self) -> &Parts {
        &self.0.parts
    }

    pub fn news(&self) -> &Emitter<News> {
        &self.0.news
    }

    pub fn reads(&self) -> &ReadState {
        &self.0.reads
    }

    pub fn expiry(&self) -> &Expiry {
        &self.0.expiry
    }

    pub fn directory(&self) -> &Directory {
        &self.0.directory
    }

    pub fn phone_privacy(&self) -> &PhonePrivacyService {
        &self.0.privacy
    }

    /// Waits until every event so far is applied.
    pub fn idle(&self) -> impl Future<Output = ()> + use<> {
        self.0.queue.borrow().idle()
    }

    /// Waits until the steps after the connect are done.
    pub fn settled(&self) -> impl Future<Output = ()> + use<> {
        self.0.after_ready.borrow().idle()
    }

    /// A message of ours sent from here has its real id: what came about it before is news now.
    pub fn sent(&self, message: Rc<Message>) {
        let inbox = self.0.inbox.clone();
        let tell = async move { inbox.sent(&message).await };
        self.0.queue.borrow().push("news of a sent message", tell);
    }

    fn is_busy(&self) -> bool {
        self.0.queue.borrow().is_busy() || self.0.app.backend.has_pending_events()
    }

    // Connecting

    /// Connects, the first time with a sync of everything. While it does so already this waits for
    /// that; on a healthy connection it does nothing. A failure is logged and in the session by
    /// the time it is returned.
    pub fn start(&self) -> impl Future<Output = Result<()>> + use<> {
        if self.0.starting.borrow().is_none() && !self.is_healthy() {
            // Asked for by hand: the waits start over.
            self.reset_reconnect();
            self.connect();
        }
        let starting = self.0.starting.borrow();
        let answer = starting.as_ref().map(|s| s.answer.clone());
        async move {
            match answer {
                None => Ok(()),
                Some(answer) => answer.await.unwrap_or_else(|_| {
                    Err(Error::new(ErrorKind::Aborted, "stopped while connecting"))
                }),
            }
        }
    }

    fn is_healthy(&self) -> bool {
        let link = self.0.app.stores.session.get().link();
        let down = matches!(link, ConnectionStatus::Error | ConnectionStatus::Offline);
        self.0.connected.get() && !down
    }

    fn connect(&self) {
        let (tell, answer) = oneshot::channel();
        let this = self.clone();
        let task = self.0.app.runtime.spawn(async move {
            let result = if this.0.connected.get() {
                this.connect_again().await
            } else {
                this.connect_first().await
            };
            this.0.starting.take();
            // Nobody has to be waiting.
            let _ = tell.send(result);
        });
        self.0.starting.replace(Some(Starting {
            answer: answer.shared(),
            _task: task,
        }));
    }

    async fn connect_first(&self) -> Result<()> {
        let this = &self.0;
        let session = &this.app.stores.session;
        this.account_retry.take();
        session.update(|s| {
            s.mark_connecting();
            // Receipts, typing and previews wait until the phone's settings are known.
            s.phone_privacy = PhonePrivacyState::Pending;
        });
        this.held.borrow_mut().get_or_insert_default();
        self.subscribe();
        self.start_catch_up(false);
        if let Err(error) = self.connect_and_sync().await {
            this.events.take();
            self.drop_catch_up();
            let refused = error.kind == ErrorKind::AccountRefused;
            self.failed(&error, "the first sync");
            if refused && let Err(error) = self.show_saved().await {
                log::error!("showing the saved chats failed: {error}");
            }
            return Err(error);
        }
        this.connected.set(true);
        self.reset_reconnect();
        // Whoever listens is ready before the first live event is let through.
        this.parts.steps.run(Stage::BeforeLive).await;
        session.update(Session::mark_synced);
        for job in this.held.take().unwrap_or_default() {
            self.push(job, false);
        }
        this.catch_up.watch_for_quiet();
        this.expiry.start();
        self.run_after_ready();
        Ok(())
    }

    async fn connect_and_sync(&self) -> Result<()> {
        let this = &self.0;
        this.app.backend.connect().await?;
        self.resize_catch_up();
        this.privacy.refresh().await;
        let first = FirstSync {
            app: &this.app,
            deleted: &this.parts.deleted,
            directory: &this.directory,
            expiry: &this.expiry,
            reads: &this.reads,
            announced: &this.announced,
            apply_contact: &|contact| self.apply_contact(contact),
        };
        first.run().await
    }

    /// The first sync has been done. A stream that gave up starts over, so this catches up again;
    /// one that only waits for its next try makes it now, and its events do the rest.
    async fn connect_again(&self) -> Result<()> {
        let this = &self.0;
        let session = &this.app.stores.session;
        let starts_over = session.get().link() == ConnectionStatus::Error;
        this.account_retry.take();
        if starts_over {
            self.start_catch_up(false);
        }
        if let Err(error) = this.app.backend.connect().await {
            if starts_over {
                self.drop_catch_up();
            }
            self.failed(&error, "reconnecting");
            return Err(error);
        }
        if starts_over {
            self.resize_catch_up();
            this.privacy.refresh().await;
            this.catch_up.watch_for_quiet();
            // The stream may not have said that it is open yet; the old error need not wait.
            let status = this.app.backend.status();
            session.update(|s| s.set_link(status));
        }
        self.reset_reconnect();
        this.parts.steps.run(Stage::BeforeLive).await;
        self.run_after_ready();
        Ok(())
    }

    fn run_after_ready(&self) {
        let steps = self.0.after_ready.borrow();
        if !steps.is_busy() {
            let run = self.0.parts.steps.run(Stage::AfterReady);
            steps.push("the steps after connecting", run.map(Ok));
        }
    }

    /// The one place where a failed connect is logged and noted.
    fn failed(&self, error: &Error, what: &str) {
        let this = &self.0;
        this.app
            .stores
            .session
            .update(|s| s.mark_failed(error.clone()));
        match setup_step(error.kind) {
            Some(step) => log::info!("{step}"),
            None => log::error!("{what} failed: {error}"),
        }
        if is_passing(error.kind) {
            self.reconnect_later();
        } else {
            self.reset_reconnect();
        }
        if error.kind == ErrorKind::AccountUnavailable {
            let retry = self.after(ACCOUNT_RETRY, |sync| {
                sync.0.account_retry.take();
                drop(sync.start());
            });
            this.account_retry.replace(Some(retry));
        }
    }

    fn after(&self, delay: Duration, then: impl FnOnce(&Self) + 'static) -> Timer {
        let weak = Rc::downgrade(&self.0);
        self.0.app.runtime.after(delay, move || {
            if let Some(this) = weak.upgrade() {
                then(&Self(this));
            }
        })
    }

    fn reconnect_later(&self) {
        let this = &self.0;
        if this.reconnect.borrow().is_some() {
            return;
        }
        let tries = this.tries.get();
        let wait = (RECONNECT_FIRST * 2_u32.pow(tries.min(10))).min(RECONNECT_MAX);
        let wait = wait.mul_f64(1.0 - RECONNECT_JITTER * (this.random)());
        this.tries.set(tries + 1);
        log::info!("try {} to reconnect in {wait:?}", tries + 1);
        let timer = self.after(wait, |sync| {
            sync.0.reconnect.take();
            sync.0.app.stores.session.update(|s| s.retrying = false);
            if sync.0.starting.borrow().is_none() && !sync.is_healthy() {
                sync.connect();
            }
        });
        this.reconnect.replace(Some(timer));
        this.app.stores.session.update(|s| s.retrying = true);
    }

    fn reset_reconnect(&self) {
        self.0.reconnect.take();
        self.0.tries.set(0);
        self.0.app.stores.session.update(|s| s.retrying = false);
    }

    /// The account is refused, so nothing can be listed: shows what an earlier run saved.
    async fn show_saved(&self) -> Result<()> {
        let this = &self.0;
        if !this.parts.snapshot.restore() {
            return Ok(());
        }
        let stores = &this.app.stores;
        let cursors = this.app.archive.run(History::read_cursors).await?;
        stores.conversations.update(|c| c.set_read_cursors(cursors));
        let chats: Vec<_> = {
            let conversations = stores.conversations.get();
            conversations.all().map(|c| c.id.clone()).collect()
        };
        for chat in chats {
            if let Some(newest) = previews::newest(&this.app, &chat).await? {
                stores.conversations.update(|c| c.note_latest(newest));
            }
            this.reads.recount(&chat).await?;
        }
        stores.session.update(Session::mark_offline);
        Ok(())
    }

    /// Lets events on their way be applied, then disconnects and forgets the connection.
    pub async fn stop(&self) {
        let this = &self.0;
        this.starting.take();
        this.account_retry.take();
        self.reset_reconnect();
        this.privacy_read.take();
        this.privacy.stop();
        this.typing_ends.take();
        this.expiry.stop();
        this.directory.stop();
        self.drop_catch_up();
        this.parts.steps.reset();
        let settled = self.settled();
        this.app.runtime.timeout(STEPS_WAIT, settled).await;
        self.idle().await;
        this.reads.finish_receipts().await;
        // Still subscribed, so that its last status reaches the session.
        if let Err(error) = this.app.backend.disconnect().await {
            log::error!("disconnecting failed: {error}");
        }
        this.events.take();
        this.queue.replace(Queue::new(&this.app.runtime));
        this.after_ready.replace(Queue::new(&this.app.runtime));
        this.held.replace(Some(Vec::new()));
        this.announced.take();
        this.reads.stop();
        this.inbox.stop();
        this.connected.set(false);
        this.app.stores.session.update(Session::mark_stopped);
    }

    // Catching up

    /// The sidebar keeps still and nothing is announced until what piled up has arrived: the
    /// backend says so, or it falls quiet, or it has taken too long. A backend that says when it
    /// ends gets much more time. `ordered`: it also says so before any of the messages, so that
    /// silence ends nothing.
    fn start_catch_up(&self, ordered: bool) {
        self.0.epoch.set(self.0.epoch.get() + 1);
        let signals = self.0.app.can(Feature::CatchingUpSignal);
        let ceiling = if signals { SIGNALLED_CEILING } else { CEILING };
        self.0.catch_up.start(ceiling, ordered);
    }

    /// Only once connected is it known what the backend can say: starts the same catch-up over
    /// with that. An end that came meanwhile still counts.
    fn resize_catch_up(&self) {
        let app = &self.0.app;
        if app.can(Feature::CatchingUpSignal) {
            let ordered = app.can(Feature::OrderedCatchingUp);
            self.0.catch_up.start(SIGNALLED_CEILING, ordered);
        }
    }

    fn drop_catch_up(&self) {
        self.0.catch_up.stop();
        let session = &self.0.app.stores.session;
        session.update(|s| s.set_catching_up(false));
    }

    // Events

    fn subscribe(&self) {
        let weak = Rc::downgrade(&self.0);
        let listener = Rc::new(move |event: &Event| {
            if let Some(this) = weak.upgrade() {
                Self(this).receive(event);
            }
        });
        let events = self.0.app.backend.subscribe(listener);
        self.0.events.replace(Some(events));
    }

    /// What passes, or is soon replaced by something newer, is applied at once; the rest waits its
    /// turn.
    fn receive(&self, event: &Event) {
        let this = &self.0;
        let stores = &this.app.stores;
        match event {
            Event::Status(status) => self.status_changed(*status),
            Event::AccountRefused => self.refused(),
            // Whoever asks for a feature asks each time.
            Event::FeaturesChanged => {}
            Event::PhonePrivacyChanged => self.read_privacy(),
            Event::CatchingUp(number) => {
                if let Some(number) = number {
                    this.backend_epoch.set(*number);
                }
                // During the first sync one goes on already, and nothing can fall quiet yet.
                if this.held.borrow().is_none() {
                    self.start_catch_up(this.app.can(Feature::OrderedCatchingUp));
                    this.catch_up.watch_for_quiet();
                }
            }
            Event::CaughtUp(number) => self.take(Job::CaughtUp {
                epoch: this.epoch.get(),
                stale: number.is_some_and(|n| n < this.backend_epoch.get()),
            }),
            Event::Typing { chat, who, typing } => {
                let now = this.app.runtime.now();
                stores.typing.update(|t| t.set(chat, who, *typing, now));
                self.prune_typing();
            }
            Event::ContactUpdated(contact) => {
                if let Some(announced) = this.announced.borrow_mut().as_mut() {
                    announced.insert(contact.id.clone(), Contact::clone(contact));
                }
                self.apply_contact(Contact::clone(contact));
            }
            Event::Backfill {
                target,
                status,
                ids,
            } => {
                let key = (target.author.clone(), target.sent_at);
                let backfill = Backfill {
                    status: *status,
                    attachment_ids: ids.clone(),
                };
                stores.session.update(|s| s.backfills.insert(key, backfill));
            }
            other => self.take(Job::Event(other.clone())),
        }
    }

    fn take(&self, job: Job) {
        if let Some(held) = self.0.held.borrow_mut().as_mut() {
            held.push(job);
            return;
        }
        self.push(job, true);
    }

    fn push(&self, job: Job, live: bool) {
        let this = self.clone();
        let work = async move { this.apply(job, live).await };
        self.0.queue.borrow().push("applying an event", work);
    }

    async fn apply(&self, job: Job, live: bool) -> Result<()> {
        let this = &self.0;
        match job {
            Job::Line(notice) => return this.inbox.message(*notice, None, false).await,
            Job::CaughtUp { epoch, stale } => {
                if stale || epoch != this.epoch.get() {
                    log::info!("ignored the end of an earlier catch-up");
                } else {
                    this.catch_up.finish(End::CaughtUp);
                }
            }
            Job::Event(event) => match event {
                Event::ConversationUpdated(chat) => this.directory.changed(*chat),
                Event::ReadElsewhere { messages, at } => {
                    this.reads.read_elsewhere(&messages, at).await?;
                }
                Event::DeletedForMe(what) => this.delete_sync.apply(*what).await,
                Event::RequestAnswered {
                    chat,
                    also_known_as,
                    answer,
                    at,
                } => {
                    if let Some(requests) = this.requests.get() {
                        requests.apply_synced(chat, also_known_as, answer, at).await;
                    }
                }
                Event::IdentityMarked {
                    contact,
                    verified,
                    at,
                } => {
                    this.parts
                        .identities
                        .apply_synced(contact, verified, at)
                        .await;
                }
                // All before it is stored by now.
                Event::Checkpoint(cursor) => this.app.backend.acknowledge(&cursor),
                about_a_message => this.inbox.apply(about_a_message, live).await?,
            },
        }
        Ok(())
    }

    fn status_changed(&self, status: ConnectionStatus) {
        let this = &self.0;
        let session = &this.app.stores.session;
        let connected = this.connected.get();
        if status == ConnectionStatus::Online {
            let link = session.get().link();
            // Not when a retry after an error is on: that has started a catch-up itself.
            let retrying = link == ConnectionStatus::Error && this.starting.borrow().is_some();
            if connected && link != ConnectionStatus::Online && !retrying {
                // Only our stream dropped. If signal-cli lost its own connection too, it may have
                // said so already, and that catch-up knows its end better.
                if !this.catch_up.is_strict() {
                    self.start_catch_up(false);
                    this.catch_up.watch_for_quiet();
                }
                // It may be another daemon now.
                self.read_privacy();
            }
            if connected {
                this.reads.send_failed_again();
            }
            self.reset_reconnect();
        }
        if status == ConnectionStatus::Error && connected {
            let known = session.get().error().map(|e| e.kind);
            let kind = known.unwrap_or(ErrorKind::ConnectionLost);
            if known.is_none() {
                let gave_up = Error::new(kind, "the event stream gave up");
                session.update(|s| s.mark_failed(gave_up));
            }
            if is_passing(kind) {
                self.reconnect_later();
            }
        }
        session.update(|s| s.set_link(status));
    }

    fn refused(&self) {
        let why = "Signal no longer accepts this computer. \
                   It may have been removed from your linked devices.";
        let app = &self.0.app;
        let error = Error::new(ErrorKind::AccountRefused, why);
        app.stores.session.update(|s| s.mark_failed(error));
        self.reset_reconnect();
        // Nothing more can come; what is stored and shown stays.
        let backend = Rc::clone(&app.backend);
        let close = async move {
            if let Err(error) = backend.disconnect().await {
                log::info!("a refused account did not disconnect cleanly: {error}");
            }
        };
        app.runtime.spawn(close).detach();
    }

    fn read_privacy(&self) {
        let privacy = self.0.privacy.clone();
        let read = async move { privacy.refresh().await };
        let task = self.0.app.runtime.spawn(read);
        self.0.privacy_read.replace(Some(task));
    }

    fn prune_typing(&self) {
        let app = &self.0.app;
        let now = app.runtime.now();
        let next = app.stores.typing.update(|t| t.prune(now));
        let timer = next.map(|at| {
            let wait = Duration::from_millis(u64::try_from(at - now).unwrap_or(0));
            self.after(wait, Self::prune_typing)
        });
        self.0.typing_ends.replace(timer);
    }

    /// A listing can answer from what it has and send the real profile, ours included, later.
    fn apply_contact(&self, contact: Contact) {
        let stores = &self.0.app.stores;
        let me = self.0.app.self_id();
        let lines = {
            let (contacts, conversations) = (stores.contacts.get(), stores.conversations.get());
            contact_change_lines(
                contacts.get(&contact.id).map(|c| &**c),
                &contact,
                conversations.all().map(|c| &**c),
                me.as_ref(),
                self.0.app.runtime.now(),
            )
        };
        stores.contacts.update(|c| c.upsert(contact.clone()));
        for line in lines {
            self.take(Job::Line(Box::new(line)));
        }
        if me.as_ref() == Some(&contact.id) {
            stores.session.update(|s| {
                // A photo set in this session stands in for one the listing does not carry, while
                // the profile still has the photo it had.
                let kept = s.me.as_ref().and_then(|me| {
                    let same = me.has_avatar == contact.has_avatar
                        && me.avatar_version == contact.avatar_version;
                    me.avatar_url.clone().filter(|_| same)
                });
                s.me = Some(Contact {
                    is_self: true,
                    avatar_url: contact.avatar_url.clone().or(kept),
                    ..contact
                });
            });
        }
    }
}
