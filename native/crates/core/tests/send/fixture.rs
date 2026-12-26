//! A connected app with the chat "walks" on screen.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::Result;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{EditResult, Event, Feature, FileData, OutgoingFile, SendResult};
use snowdrop_core::error::{Error, ErrorKind, Outcome};
use snowdrop_core::records::{MemoryRecords, Records};
use snowdrop_core::services::App;
use snowdrop_core::services::account_snapshot::AccountSnapshot;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::early::Early;
use snowdrop_core::services::identities::IdentityService;
use snowdrop_core::services::post_connect::PostConnect;
use snowdrop_core::services::send::{
    DraftPipeline, EditPreview, IdentityBlocked, OutgoingDraft, SendService, Unchanged,
};
use snowdrop_core::services::sent_markers::SentMarkers;
use snowdrop_core::services::sync::{Parts, Sync};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::Reaction;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_history::{From as Rows, OutboxEntry};

use crate::common;

pub const NOW: Millis = 1_790_000_000_000;
/// What the server says a send was sent at, unless a test says otherwise.
pub const SENT: Millis = NOW + 5;

pub fn chat() -> ConversationId {
    ConversationId::group("walks")
}

pub fn dm() -> ConversationId {
    ConversationId::direct(&"ana".into())
}

pub fn message_from(who: &str, sent_at: Millis, body: &str) -> Message {
    Message {
        body: body.into(),
        ..Message::new(chat(), who.into(), sent_at)
    }
}

pub fn reaction(who: &str, emoji: &str, at: Millis) -> Reaction {
    Reaction {
        emoji: emoji.into(),
        author_id: who.into(),
        at,
    }
}

pub fn file(name: &str, content_type: &str, bytes: &[u8]) -> OutgoingFile {
    OutgoingFile {
        name: name.into(),
        content_type: content_type.into(),
        data: FileData::Memory(bytes.into()),
        size: None,
        voice_note: false,
    }
}

pub fn sent(at: Millis) -> SendResult {
    SendResult {
        sent_at: at,
        ..SendResult::default()
    }
}

/// It never went out.
pub fn down() -> Error {
    Error::new(ErrorKind::Unreachable, "down").outcome(Outcome::NotSent)
}

/// It may have gone out.
pub fn silent() -> Error {
    Error::new(ErrorKind::Timeout, "no answer")
}

/// Answered, with no.
pub fn no() -> Error {
    Error::new(ErrorKind::Protocol, "refused").outcome(Outcome::NotSent)
}

pub fn untrusted() -> Error {
    Error {
        untrusted: vec!["ana".into()],
        ..no()
    }
}

pub struct Fixture {
    pub time: TestRuntime,
    pub backend: Rc<FakeBackend>,
    pub app: Rc<App>,
    pub early: Rc<Early>,
    pub deleted: DeletedMessages,
    pub markers: SentMarkers,
    pub sync: Sync,
    pub send: SendService,
    pub blocked: Rc<RefCell<Vec<IdentityBlocked>>>,
    records: Rc<dyn Records>,
}

const FEATURES: [Feature; 7] = [
    Feature::Pins,
    Feature::Polls,
    Feature::AdminDelete,
    Feature::ConversationSettings,
    Feature::Attachments,
    Feature::MessageRequests,
    Feature::DeleteSync,
];

impl Fixture {
    pub fn new() -> Self {
        Self::with(Rc::new(Unchanged))
    }

    pub fn with(pipeline: Rc<dyn DraftPipeline>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), FEATURES);
        let app = app(&time, &backend);
        let records: Rc<dyn Records> = Rc::new(MemoryRecords::default());
        Self::start(time, backend, app, records, pipeline)
    }

    /// The app is closed and opened again: only what was stored is left.
    pub fn restart(self) -> Self {
        let time = self.time;
        let app = Rc::new(App {
            runtime: time.runtime.clone(),
            backend: Rc::clone(&self.backend) as _,
            archive: self.app.archive.clone(),
            stores: snowdrop_core::services::Stores::default(),
            closing: snowdrop_core::Closing::default(),
        });
        Self::start(time, self.backend, app, self.records, Rc::new(Unchanged))
    }

    fn start(
        time: TestRuntime,
        backend: Rc<FakeBackend>,
        app: Rc<App>,
        records: Rc<dyn Records>,
        pipeline: Rc<dyn DraftPipeline>,
    ) -> Self {
        let walks = Conversation {
            member_ids: vec!["me".into(), "ana".into(), "bo".into()],
            admin_ids: vec!["me".into()],
            ..common::group("walks")
        };
        let ana = Conversation {
            member_ids: vec!["me".into(), "ana".into()],
            ..common::direct("ana")
        };
        backend
            .contacts
            .always(Ok(vec![contact("ana"), contact("bo")]));
        backend.conversations.always(Ok(vec![walks, ana]));
        backend.send.always(Ok(sent(SENT)));
        backend.edit.always(Ok(EditResult {
            sent_at: SENT + 1000,
            preview: None,
        }));
        let scope = || "demo".to_owned();
        let deleted = DeletedMessages::new(Rc::clone(&records), scope, time.runtime.clone());
        let early: Rc<Early> = Rc::default();
        let parts = Parts {
            early: Rc::clone(&early),
            deleted: deleted.clone(),
            cleanup: AttachmentCleanup::new(Rc::clone(&app)),
            identities: IdentityService::new(Rc::clone(&app)),
            snapshot: AccountSnapshot::new(&app.stores, Rc::clone(&records), scope),
            steps: PostConnect::default(),
        };
        let sync = Sync::new(Rc::clone(&app), parts, || 0.0);
        let markers = SentMarkers::new(Rc::clone(&records), scope);
        let made = Cell::new(0);
        let send = SendService::new(
            Rc::clone(&app),
            sync.clone(),
            markers.clone(),
            pipeline,
            move || {
                made.set(made.get() + 1);
                format!("n{}", made.get())
            },
        );
        let blocked: Rc<RefCell<Vec<IdentityBlocked>>> = Rc::default();
        let into = Rc::clone(&blocked);
        let telling = send
            .identity_blocked()
            .subscribe(move |b| into.borrow_mut().push(b.clone()));
        std::mem::forget(telling);
        let mut f = Self {
            time,
            backend,
            app,
            early,
            deleted,
            markers,
            sync,
            send,
            blocked,
            records,
        };
        f.time.block_on(f.sync.start()).unwrap();
        f.settle();
        for id in [chat(), dm()] {
            f.app.stores.local.update(|l| l.mark_accepted(&id, 1));
            let messages = &f.app.stores.messages;
            messages.update(|m| m.replace_window(&id, Vec::new(), false, false));
        }
        f.backend.take_asked();
        f
    }

    pub fn settle(&mut self) {
        self.time.settle();
    }

    pub fn advance(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
    }

    /// Starts `work` and lets everything go on as far as it can.
    pub fn begin<T: 'static>(
        &mut self,
        work: impl Future<Output = T> + 'static,
    ) -> Rc<RefCell<Option<T>>> {
        let done = Rc::new(RefCell::new(None));
        let into = Rc::clone(&done);
        let work = async move {
            let answer = work.await;
            into.borrow_mut().replace(answer);
        };
        self.time.runtime.spawn(work).detach();
        self.settle();
        done
    }

    /// Runs `work` to its end, and whatever it left going.
    pub fn wait<T: 'static>(&mut self, work: impl Future<Output = T> + 'static) -> T {
        let done = self.time.block_on(work);
        self.settle();
        done
    }

    pub fn try_text(&mut self, text: &str) -> Result<Option<String>> {
        self.wait(self.send.send(OutgoingDraft::text(chat(), text)))
    }

    pub fn text(&mut self, text: &str) -> String {
        self.try_text(text).unwrap().unwrap()
    }

    /// Sends, and answers with the message as it is stored and shown then.
    pub fn sent_text(&mut self, text: &str) -> Message {
        let nonce = self.text(text);
        self.row(&nonce).unwrap()
    }

    pub fn draft(&mut self, draft: OutgoingDraft) -> Message {
        let nonce = self.wait(self.send.send(draft)).unwrap().unwrap();
        self.row(&nonce).unwrap()
    }

    pub fn edit(&mut self, id: &MessageId, text: &str) -> bool {
        self.edit_with(id, text, EditPreview::Keep)
    }

    pub fn edit_with(&mut self, id: &MessageId, text: &str, preview: EditPreview) -> bool {
        let edit = self
            .send
            .edit(&chat(), id, text.into(), Vec::new(), preview);
        self.wait(edit).unwrap()
    }

    pub fn list(&self) -> Vec<Message> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&chat());
        window.map_or_else(Vec::new, |w| {
            w.messages().iter().map(|m| (**m).clone()).collect()
        })
    }

    pub fn last(&self) -> Message {
        self.list().pop().unwrap()
    }

    pub fn row(&self, nonce: &str) -> Option<Message> {
        let messages = self.app.stores.messages.get();
        messages
            .find_by_nonce(&chat(), nonce)
            .map(|m| (**m).clone())
    }

    pub fn shown(&self, id: &MessageId) -> Option<Message> {
        self.list().into_iter().find(|m| m.id == *id)
    }

    pub fn stored(&mut self, id: &MessageId) -> Option<Message> {
        let id = id.clone();
        self.wait(self.app.archive.run(move |h| h.get(&id)))
            .unwrap()
    }

    /// All of the chat that is stored.
    pub fn history(&mut self) -> Vec<Message> {
        let page = self.app.archive.run(|h| h.page(&chat(), Rows::Newest, 50));
        self.wait(page).unwrap()
    }

    pub fn outbox(&mut self) -> Vec<OutboxEntry> {
        let list = self.app.archive.run(snowdrop_history::History::list_outbox);
        self.wait(list).unwrap()
    }

    pub fn preview(&self) -> Option<String> {
        let conversations = self.app.stores.conversations.get();
        conversations.last_message(&chat()).map(|m| m.body.clone())
    }

    pub fn asked(&self, call: &str) -> Vec<String> {
        let mut asked = self.backend.take_asked();
        asked.retain(|a| a.starts_with(call));
        asked
    }

    pub fn emit(&mut self, event: &Event) {
        self.backend.events.emit(event);
        self.settle();
    }

    pub fn deliver(&mut self, message: Message) {
        self.emit(&Event::Message {
            message: Box::new(message),
            server_at: None,
        });
    }

    /// The next calls to the history, after `pass` that go through, fail `times` times.
    pub fn fail_storage(&self, pass: usize, times: usize) {
        let passing = std::iter::repeat_with(|| Step::Pass).take(pass);
        let failing = std::iter::repeat_with(|| Step::Fail).take(times);
        self.app.archive.script(passing.chain(failing));
    }

    pub fn storage_works(&self) {
        self.app.archive.script([]);
    }

    pub fn change_chat(&self, change: impl Fn(&mut Conversation)) {
        let conversations = &self.app.stores.conversations;
        let mut walks = (**conversations.get().get(&chat()).unwrap()).clone();
        change(&mut walks);
        conversations.update(|c| c.upsert(walks));
    }

    pub fn block(&self, blocked: bool) {
        self.change_chat(|c| c.blocked = blocked);
    }

    /// The chat goes, as when the user deletes it.
    pub fn delete_chat(&mut self) {
        self.send.forget_chat(&chat());
        let gone = self.app.archive.run(|h| h.delete_conversation(&chat()));
        drop(gone);
    }

    /// Nothing is waiting, and nothing is kept for what is done.
    pub fn is_idle(&self) -> bool {
        format!("{:?}", self.send).contains("outgoing: 0, changing: false")
    }
}
