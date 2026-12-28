//! The one-time import of the backend's history archive into the history, so that search and
//! jumping cover all the account has, not only what was scrolled through.
//!
//! Every chat's pages are walked back to the start. What is already stored is merged, so
//! importing again, or while the user scrolls up, never duplicates. Where it got to is recorded
//! per chat, so a quit resumes, and another archive (from linking again) starts over.
//!
//! An imported message is history, not an event: a chat that had nothing stored is not touched
//! on screen. One that had messages may get some among or after them, which its unread count,
//! preview and window then follow. It runs only while the session is synced and not catching up.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::Shared;
use indexmap::IndexMap;
use snowdrop_domain::ids::{MessageId, Millis};
use snowdrop_domain::message_ops::merge_duplicate;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_history::Batch;

use super::deleted_messages::DeletedMessages;
use super::early::Early;
use super::history::HistoryService;
use super::read_state::ReadState;
use super::{App, previews};
use crate::backend::{Feature, HistoryBoundary, HistoryQuery};
use crate::error::{Error, ErrorKind, Result};
use crate::records::{self, Json, Records, Schema};
use crate::runtime::Task;
use crate::stores::session::HistoryImport;

/// The record is `{HISTORY_IMPORT_KEY_PREFIX}:{scope}`.
pub const HISTORY_IMPORT_KEY_PREFIX: &str = "snowdrop.historyImport";

/// Tries a chat gets in one run before it is skipped and the rest go on.
const MAX_ATTEMPTS: u32 = 3;

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Messages asked for per page.
    pub page: usize,
    /// Between pages: this is a background job.
    pub between_pages: Duration,
    /// Before a failed chat is tried again.
    pub before_retry: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            page: 100,
            between_pages: Duration::from_millis(50),
            before_retry: Duration::from_secs(2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Importing,
    Done,
    Failed,
}

impl Status {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Importing, "importing"),
        (Self::Done, "done"),
        (Self::Failed, "failed"),
    ];
}

/// How far one chat's walk got.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Walk {
    /// The oldest archive cursor reached.
    cursor: Option<String>,
    done: bool,
    /// The chat had stored messages when the walk began, so what is new may belong between them.
    place: bool,
}

const DONE: Walk = Walk {
    cursor: None,
    done: true,
    place: false,
};

impl Walk {
    /// Where the walk is after a page whose oldest message is at `oldest`.
    fn on_from(
        &self,
        oldest: Option<String>,
        has_more_before: bool,
        place: bool,
    ) -> Result<Self, Failure> {
        let cursor = oldest.filter(|c| !c.is_empty());
        if has_more_before && cursor.is_none() {
            let error = "History import got an archive page with no cursor to resume from";
            return Err(Error::new(ErrorKind::InvalidResponse, error).into());
        }
        if has_more_before && cursor == self.cursor {
            return Err(Failure::Stuck);
        }
        Ok(Self {
            cursor,
            done: !has_more_before,
            place: place && has_more_before,
        })
    }
}

/// Which of these the phone has not read. They no longer say so themselves.
fn take_unread(messages: &mut [Message]) -> HashSet<MessageId> {
    let unread = messages.iter_mut().filter(|m| m.phone_unread);
    unread
        .map(|message| {
            message.phone_unread = false;
            message.id.clone()
        })
        .collect()
}

#[derive(Clone)]
struct State {
    archive: String,
    status: Status,
    chats: IndexMap<ConversationId, Walk>,
    imported: u64,
    started_at: Millis,
    finished_at: Option<Millis>,
    error: Option<String>,
}

impl State {
    fn is_done(&self, chat: &ConversationId) -> bool {
        self.chats.get(chat).is_some_and(|walk| walk.done)
    }
}

struct Record(String);

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "counts and times are whole"
)]
impl Schema for Record {
    type Data = Option<State>;

    fn key(&self) -> &str {
        &self.0
    }

    fn version(&self) -> u32 {
        1
    }

    fn defaults(&self) -> Option<State> {
        None
    }

    fn parse(&self, data: Json) -> Option<Option<State>> {
        let text = |key| data.get(key).and_then(Json::as_str);
        let number = |key| data.get(key).and_then(Json::as_f64);
        let archive = text("archiveId").filter(|id| !id.is_empty())?;
        let status = text("status")?;
        let status = Status::ALL.iter().find(|(_, name)| *name == status)?.0;
        let walks = data.get("conversations")?.as_object()?;
        let chats = walks.iter().filter_map(|(chat, walk)| {
            let done = walk.get("done").and_then(Json::as_bool)?;
            let cursor = match walk.get("cursor") {
                Some(cursor) => Some(cursor.as_str()?.to_owned()),
                None => None,
            };
            let place = walk.get("place").and_then(Json::as_bool) == Some(true);
            let chat = ConversationId::parse(chat)?;
            Some((
                chat,
                Walk {
                    cursor,
                    done,
                    place,
                },
            ))
        });
        Some(Some(State {
            archive: archive.to_owned(),
            status,
            chats: chats.collect(),
            imported: number("imported")? as u64,
            started_at: number("startedAt")? as Millis,
            finished_at: number("finishedAt").map(|at| at as Millis),
            error: text("error").map(str::to_owned),
        }))
    }

    #[allow(clippy::cast_precision_loss, reason = "far below 2^52 messages")]
    fn write(&self, state: &Option<State>) -> Json {
        let Some(state) = state else {
            return Json::Null;
        };
        let walks = state.chats.iter().map(|(chat, walk)| {
            let mut fields = vec![("done", Json::from(walk.done))];
            if let Some(cursor) = &walk.cursor {
                fields.push(("cursor", Json::from(cursor.as_str())));
            }
            if walk.place {
                fields.push(("place", Json::from(true)));
            }
            (chat.as_str().to_owned(), Json::object(fields))
        });
        let status = Status::ALL.iter().find(|(s, _)| *s == state.status);
        let mut fields = vec![
            ("archiveId", Json::from(state.archive.as_str())),
            ("status", Json::from(status.map_or("importing", |s| s.1))),
            ("conversations", Json::object(walks)),
            ("imported", Json::Number(state.imported as f64)),
            ("startedAt", Json::from(state.started_at)),
        ];
        if let Some(at) = state.finished_at {
            fields.push(("finishedAt", Json::from(at)));
        }
        if let Some(error) = &state.error {
            fields.push(("error", Json::from(error.as_str())));
        }
        Json::object(fields)
    }
}

/// Why a chat's page could not be taken.
enum Failure {
    /// Asking again would return the same page: trying again cannot help.
    Stuck,
    Other(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

impl Failure {
    fn into_error(self) -> Error {
        match self {
            Self::Stuck => Error::new(
                ErrorKind::InvalidResponse,
                "History import got an archive page that does not move back",
            ),
            Self::Other(error) => error,
        }
    }
}

struct Core {
    app: Rc<App>,
    early: Rc<Early>,
    deleted: DeletedMessages,
    records: Rc<dyn Records>,
    scope: Box<dyn Fn() -> String>,
    reads: ReadState,
    history: HistoryService,
    pace: Pace,
    stopped: Cell<bool>,
    /// Ends the wait for the session.
    wake: Rc<RefCell<Option<oneshot::Sender<()>>>>,
}

/// The import under way; dropping it stops it where it is.
struct Run {
    ended: Shared<oneshot::Receiver<()>>,
    _task: Task,
}

impl Run {
    fn wait(&self) -> impl Future<Output = ()> + use<> {
        let ended = self.ended.clone();
        async move {
            // Nothing is ever sent: the sender going away is the end.
            let _ = ended.await;
        }
    }
}

struct Inner {
    core: Rc<Core>,
    run: RefCell<Option<Run>>,
}

#[derive(Clone)]
pub struct HistoryImportService(Rc<Inner>);

impl fmt::Debug for HistoryImportService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryImportService")
            .finish_non_exhaustive()
    }
}

/// What the import works with.
pub struct ImportParts {
    pub early: Rc<Early>,
    pub deleted: DeletedMessages,
    pub records: Rc<dyn Records>,
    /// The record's account.
    pub scope: Box<dyn Fn() -> String>,
    pub reads: ReadState,
    pub history: HistoryService,
}

impl fmt::Debug for ImportParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportParts").finish_non_exhaustive()
    }
}

impl HistoryImportService {
    pub fn new(app: Rc<App>, parts: ImportParts, pace: Pace) -> Self {
        Self(Rc::new(Inner {
            core: Rc::new(Core {
                app,
                early: parts.early,
                deleted: parts.deleted,
                records: parts.records,
                scope: parts.scope,
                reads: parts.reads,
                history: parts.history,
                pace,
                stopped: Cell::new(false),
                wake: Rc::default(),
            }),
            run: RefCell::default(),
        }))
    }

    /// Starts or resumes the import, if there is an archive not fully imported. Calls while it
    /// runs wait for the same run. Also what "Retry" does.
    pub fn start(&self) -> impl Future<Output = ()> + use<> {
        let core = &self.0.core;
        core.stopped.set(false);
        let mut run = self.0.run.borrow_mut();
        let running = run
            .as_ref()
            .is_some_and(|r| r.ended.clone().now_or_never().is_none());
        if !running {
            let (end, ended) = oneshot::channel::<()>();
            let work = Rc::clone(core);
            let task = core.app.runtime.spawn(async move {
                let _end = end;
                work.run().await;
            });
            *run = Some(Run {
                ended: ended.shared(),
                _task: task,
            });
        }
        let wait = run.as_ref().map(Run::wait);
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
        }
    }

    /// Lets the run finish the page it is on; resolves once it has ended.
    pub fn stop(&self) -> impl Future<Output = ()> + use<> {
        self.0.core.stop();
        let wait = self.0.run.borrow().as_ref().map(Run::wait);
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
        }
    }

    /// The history was cleared: the run stops where it is and the record goes, so that the next
    /// start imports from the beginning.
    pub fn reset(&self) {
        let core = &self.0.core;
        core.stop();
        let dropped = self.0.run.take();
        drop(dropped);
        if let Err(error) = core.records.remove(&core.key()) {
            log::warn!("could not remove the import record: {:?}", error.kind);
        }
        core.publish(None);
    }
}

impl Core {
    fn stop(&self) {
        self.stopped.set(true);
        if let Some(wake) = self.wake.take() {
            // It may have woken already.
            let _ = wake.send(());
        }
    }

    fn key(&self) -> String {
        format!("{HISTORY_IMPORT_KEY_PREFIX}:{}", (self.scope)())
    }

    fn load(&self) -> Option<State> {
        records::load(&*self.records, &Record(self.key())).data
    }

    fn save(&self, state: &State) {
        let record = Record(self.key());
        if let Err(error) = records::save(&*self.records, &record, &Some(state.clone())) {
            log::warn!("could not save the import record: {:?}", error.kind);
        }
    }

    /// Waits until the session is synced and not catching up; false if stopped first.
    async fn runnable(&self) -> bool {
        loop {
            if self.stopped.get() {
                return false;
            }
            let session = &self.app.stores.session;
            let ready = {
                let session = session.get();
                session.phase().is_synced() && !session.is_catching_up()
            };
            if ready {
                return true;
            }
            let (wake, woken) = oneshot::channel();
            self.wake.replace(Some(wake));
            let waiting = Rc::clone(&self.wake);
            let watched = session.subscribe(move || {
                if let Some(wake) = waiting.take() {
                    // It may have been given up on.
                    let _ = wake.send(());
                }
            });
            // A dropped sender is a wake-up like any other.
            let _ = woken.await;
            drop(watched);
        }
    }

    async fn pause(&self, how_long: Duration) {
        self.app.runtime.sleep(how_long).await;
    }

    async fn run(self: Rc<Self>) {
        if !self.runnable().await {
            return;
        }
        if !self.app.can(Feature::HistoryArchive) || !self.app.can(Feature::History) {
            self.publish(None);
            return;
        }
        let archive = match self.app.backend.archive_id().await {
            Ok(archive) => archive,
            Err(error) => {
                log::error!("checking for a history archive failed: {:?}", error.kind);
                return;
            }
        };
        let Some(archive) = archive.filter(|id| !id.is_empty()) else {
            self.publish(None);
            return;
        };
        // Another archive's cursors mean nothing here.
        let held = self.load().filter(|state| state.archive == archive);
        if held.as_ref().is_some_and(|s| s.status == Status::Done) {
            self.publish(held.as_ref());
            return;
        }
        let mut state = held.unwrap_or_else(|| State {
            archive,
            status: Status::Importing,
            chats: IndexMap::new(),
            imported: 0,
            started_at: self.app.runtime.now(),
            finished_at: None,
            error: None,
        });
        state.status = Status::Importing;
        state.error = None;
        self.save(&state);
        self.publish(Some(&state));
        self.walk_all(state).await;
    }

    /// The next chat to walk. Listed anew each time: one may arrive mid-import.
    fn next_chat(
        &self,
        state: &mut State,
        failed: &HashSet<ConversationId>,
    ) -> Option<ConversationId> {
        // A deleted request counts as done, so that a later message from its sender never pulls
        // its old history back in.
        for chat in self.app.stores.local.get().deleted_chats() {
            if !state.is_done(chat) {
                state.chats.insert(chat.clone(), DONE);
            }
        }
        let conversations = self.app.stores.conversations.get();
        conversations
            .all()
            .map(|c| &c.id)
            .find(|id| !state.is_done(id) && !failed.contains(id))
            .cloned()
    }

    async fn walk_all(&self, mut state: State) {
        // Chats that used up their tries: skipped, reported at the end, and tried again by the
        // next start.
        let mut failed = HashSet::new();
        let mut first_failure = None;
        loop {
            if !self.runnable().await {
                return;
            }
            let Some(chat) = self.next_chat(&mut state, &failed) else {
                break;
            };
            let mut attempts = 0;
            while !state.is_done(&chat) {
                if !self.runnable().await {
                    return;
                }
                let Err(failure) = self.import_page(&chat, &mut state).await else {
                    attempts = 0;
                    continue;
                };
                attempts += 1;
                if matches!(failure, Failure::Stuck) || attempts >= MAX_ATTEMPTS {
                    let error = failure.into_error();
                    log::error!("history import of a chat failed: {:?}", error.kind);
                    failed.insert(chat.clone());
                    first_failure.get_or_insert(error);
                    break;
                }
                self.pause(self.pace.before_retry).await;
            }
        }
        if let Some(first) = first_failure {
            let chats = if failed.len() == 1 { "chat" } else { "chats" };
            state.status = Status::Failed;
            state.error = Some(format!(
                "{} {chats} could not be imported: {}",
                failed.len(),
                first.detail
            ));
        } else {
            state.status = Status::Done;
            state.finished_at = Some(self.app.runtime.now());
            log::info!(
                "history import finished: {} messages, {} chats",
                state.imported,
                state.chats.len()
            );
        }
        self.save(&state);
        self.publish(Some(&state));
    }

    /// Takes the chat's next page back.
    async fn import_page(&self, chat: &ConversationId, state: &mut State) -> Result<(), Failure> {
        // A deleted request stays deleted, also one deleted while its page was on the way.
        let is_deleted = || self.app.stores.local.get().is_deleted(chat);
        if is_deleted() {
            state.chats.insert(chat.clone(), DONE);
            self.save(state);
            return Ok(());
        }
        let walk = state.chats.get(chat).cloned().unwrap_or_default();
        let place = if walk.cursor.is_none() {
            let of = chat.clone();
            self.app.archive.run(move |h| h.count(&of)).await? > 0
        } else {
            walk.place
        };
        let query = HistoryQuery {
            before: walk.cursor.clone().map(|cursor| HistoryBoundary {
                cursor: Some(cursor),
                id: MessageId::default(),
                sent_at: 0,
            }),
            limit: self.pace.page,
        };
        let page = self.app.remote_history(chat, query).await?;
        if is_deleted() {
            state.chats.insert(chat.clone(), DONE);
            self.save(state);
            return Ok(());
        }
        let oldest = page.messages.first().map(|m| m.history_cursor.clone());
        // The cursor follows the whole page; only what is written leaves the deleted out.
        let mut archived = self.deleted.keep(page.messages);
        let unread = take_unread(&mut archived);
        let now = self.app.runtime.now();
        let held = self.early.ops.borrow_mut().apply(&mut archived, now);
        let batch = if place { Batch::Placed } else { Batch::Older };
        let stored = self
            .app
            .archive
            .run(move |h| h.upsert_many(archived, batch, merge_duplicate))
            .await;
        let stored = match stored {
            Ok(stored) => stored,
            Err(error) => {
                self.early.ops.borrow_mut().restore(held);
                return Err(error.into());
            }
        };
        state.imported += stored.messages.len() as u64;
        let walked = match oldest {
            Some(oldest) => walk.on_from(oldest, page.has_more_before, place)?,
            None => DONE,
        };
        let done = walked.done;
        state.chats.insert(chat.clone(), walked);
        let mut placed = stored.placed;
        for message in &mut placed {
            message.phone_unread = unread.contains(&message.id);
        }
        if !placed.is_empty() {
            self.stored_changed(chat, &placed).await?;
        }
        if place && done {
            self.stored_changed(chat, &[]).await?;
        }
        self.save(state);
        self.publish(Some(state));
        self.pause(self.pace.between_pages).await;
        Ok(())
    }

    /// History went among or after what a chat had: its read state, preview and unread count
    /// follow, and once the chat is done its window is read again.
    async fn stored_changed(&self, chat: &ConversationId, placed: &[Message]) -> Result<()> {
        self.reads.settle_placed(chat, placed).await?;
        if let Some(latest) = previews::newest(&self.app, chat).await? {
            let conversations = &self.app.stores.conversations;
            conversations.update(|c| c.note_latest(latest));
        }
        if placed.is_empty() {
            self.history.reload(chat).await;
        }
        Ok(())
    }

    fn publish(&self, state: Option<&State>) {
        let progress = state.map_or(HistoryImport::Idle, |state| {
            let total = self.app.stores.conversations.get().all().count();
            let completed = state.chats.values().filter(|walk| walk.done).count();
            // Rounded, and never 100 before it is done.
            let percent = (completed * 200 + total)
                .checked_div(total * 2)
                .map_or(0, |p| p.min(99));
            let percent = u8::try_from(percent).unwrap_or(99);
            let imported = state.imported;
            match state.status {
                Status::Importing => HistoryImport::Importing { percent, imported },
                Status::Done => HistoryImport::Done { imported },
                Status::Failed => HistoryImport::Failed {
                    percent,
                    imported,
                    error: Error::new(ErrorKind::Internal, state.error.clone().unwrap_or_default()),
                },
            }
        });
        let session = &self.app.stores.session;
        session.update(|s| s.history_import = progress);
    }
}
