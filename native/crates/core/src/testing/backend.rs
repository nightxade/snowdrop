//! A backend that answers what a test tells it to, and remembers what it was asked.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;
use futures_channel::oneshot;
use snowdrop_domain::ConversationId;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;

use super::give_way;
use crate::backend::{
    ChatBackend, EditInput, EditResult, Event, Features, HistoryPage, HistoryQuery, MessageRef,
    PhonePrivacy, PhonePrivacyChange, ReactInput, ReadSummary, SendInput, SendResult,
};
use crate::emitter::{Emitter, Subscription};
use crate::error::{Error, ErrorKind, Result};

/// The answers to one call, in order. Past the last one it gets the `usual` answer.
pub struct Answers<T> {
    usual: RefCell<Result<T>>,
    next: RefCell<VecDeque<oneshot::Receiver<Result<T>>>>,
}

impl<T> fmt::Debug for Answers<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Answers({} to come)", self.next.borrow().len())
    }
}

impl<T: Default> Default for Answers<T> {
    fn default() -> Self {
        Self {
            usual: RefCell::new(Ok(T::default())),
            next: RefCell::default(),
        }
    }
}

impl<T: Clone> Answers<T> {
    pub fn always(&self, answer: Result<T>) {
        *self.usual.borrow_mut() = answer;
    }

    /// The next call not yet spoken for gets this.
    pub fn once(&self, answer: Result<T>) {
        drop(self.held().send(answer));
    }

    /// The next call not yet spoken for waits until the test sends its answer. Without one it
    /// fails as if the connection was lost.
    pub fn held(&self) -> oneshot::Sender<Result<T>> {
        let (send, answer) = oneshot::channel();
        self.next.borrow_mut().push_back(answer);
        send
    }

    async fn get(&self) -> Result<T> {
        let next = self.next.borrow_mut().pop_front();
        if let Some(answer) = next {
            let lost = |_| Err(Error::new(ErrorKind::ConnectionLost, ""));
            return answer.await.unwrap_or_else(lost);
        }
        give_way().await;
        self.usual.borrow().clone()
    }
}

/// See the module.
#[derive(Debug)]
pub struct FakeBackend {
    pub events: Emitter<Event>,
    pub features: Cell<Features>,
    pub busy: Cell<bool>,
    status: Cell<ConnectionStatus>,
    asked: RefCell<Vec<String>>,

    pub connect: Answers<()>,
    pub me: Answers<Contact>,
    pub contacts: Answers<Vec<Contact>>,
    pub conversations: Answers<Vec<Conversation>>,
    pub history: Answers<HistoryPage>,
    pub send: Answers<SendResult>,
    pub edit: Answers<EditResult>,
    pub react: Answers<()>,
    pub delete: Answers<()>,
    pub mark_read: Answers<Option<ReadSummary>>,
    pub phone_privacy: Answers<PhonePrivacy>,
    pub update_phone_privacy: Answers<()>,
}

impl FakeBackend {
    pub fn new(
        me: Contact,
        features: impl IntoIterator<Item = crate::backend::Feature>,
    ) -> Rc<Self> {
        Rc::new(Self {
            events: Emitter::default(),
            features: Cell::new(features.into_iter().collect()),
            busy: Cell::new(false),
            status: Cell::new(ConnectionStatus::Offline),
            asked: RefCell::default(),
            connect: Answers::default(),
            me: Answers {
                usual: RefCell::new(Ok(me)),
                next: RefCell::default(),
            },
            contacts: Answers::default(),
            conversations: Answers::default(),
            history: Answers::default(),
            send: Answers::default(),
            edit: Answers {
                usual: RefCell::new(Err(Error::new(ErrorKind::Internal, "no answer set"))),
                next: RefCell::default(),
            },
            react: Answers::default(),
            delete: Answers::default(),
            mark_read: Answers::default(),
            phone_privacy: Answers::default(),
            update_phone_privacy: Answers::default(),
        })
    }

    pub fn set_status(&self, status: ConnectionStatus) {
        self.status.set(status);
        self.events.emit(&Event::Status(status));
    }

    /// The calls since this was last asked, one line each.
    pub fn take_asked(&self) -> Vec<String> {
        self.asked.take()
    }

    fn note(&self, call: String) {
        self.asked.borrow_mut().push(call);
    }
}

fn names(messages: &[MessageRef]) -> String {
    let names: Vec<_> = messages.iter().map(|m| m.id().to_string()).collect();
    names.join(",")
}

#[async_trait(?Send)]
impl ChatBackend for FakeBackend {
    fn kind(&self) -> &'static str {
        "fake"
    }

    fn features(&self) -> Features {
        self.features.get()
    }

    fn subscribe(&self, listener: Rc<dyn Fn(&Event)>) -> Subscription {
        self.events.subscribe(move |event| listener(event))
    }

    async fn connect(&self) -> Result<()> {
        self.note("connect".into());
        self.connect.get().await?;
        self.set_status(ConnectionStatus::Online);
        Ok(())
    }

    async fn disconnect(&self) -> Result<()> {
        self.note("disconnect".into());
        self.set_status(ConnectionStatus::Offline);
        Ok(())
    }

    fn status(&self) -> ConnectionStatus {
        self.status.get()
    }

    async fn me(&self) -> Result<Contact> {
        self.me.get().await
    }

    async fn contacts(&self) -> Result<Vec<Contact>> {
        self.contacts.get().await
    }

    async fn conversations(&self) -> Result<Vec<Conversation>> {
        self.conversations.get().await
    }

    async fn send(&self, message: SendInput) -> Result<SendResult> {
        self.note(format!("send {message:?}"));
        self.send.get().await
    }

    async fn edit(&self, edit: EditInput) -> Result<EditResult> {
        self.note(format!("edit {edit:?}"));
        self.edit.get().await
    }

    async fn react(&self, reaction: ReactInput) -> Result<()> {
        self.note(format!("react {reaction:?}"));
        self.react.get().await
    }

    async fn delete_for_everyone(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.note(format!("delete {chat} {sent_at}"));
        self.delete.get().await
    }

    async fn set_typing(&self, chat: &ConversationId, typing: bool) -> Result<()> {
        self.note(format!("typing {chat} {typing}"));
        Ok(())
    }

    async fn mark_read(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
        sync_only: bool,
    ) -> Result<Option<ReadSummary>> {
        let how = if sync_only { "sync" } else { "receipt" };
        self.note(format!("read {how} {chat} {}", names(messages)));
        self.mark_read.get().await
    }

    fn has_pending_events(&self) -> bool {
        self.busy.get()
    }

    fn acknowledge(&self, cursor: &str) {
        self.note(format!("acknowledge {cursor}"));
    }

    async fn history(&self, chat: &ConversationId, page: HistoryQuery) -> Result<HistoryPage> {
        self.note(format!("history {chat} {}", page.limit));
        self.history.get().await
    }

    async fn phone_privacy(&self) -> Result<PhonePrivacy> {
        self.note("phone privacy".into());
        self.phone_privacy.get().await
    }

    async fn update_phone_privacy(&self, change: PhonePrivacyChange) -> Result<()> {
        self.note(format!("set {change:?}"));
        self.update_phone_privacy.get().await
    }
}
