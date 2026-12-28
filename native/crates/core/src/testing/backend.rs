//! A backend that answers what a test tells it to, and remembers what it was asked.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;
use futures_channel::oneshot;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, StickerContent};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId, Message};

use super::give_way;
use crate::backend::{
    ArchiveRef, ArchiveState, ChatBackend, EditInput, EditResult, Event, Features, GroupChange,
    HistoryPage, HistoryQuery, Linked, Lookup, Media, MessageRef, NewGroup, PhonePrivacy,
    PhonePrivacyChange, PinInput, PollVoteInput, ProfileUpdate, ReactInput, ReadSummary,
    RequestAnswer, SafetyNumber, SendInput, SendResult, StickerPack,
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

    /// This is the `usual` answer.
    pub(super) fn usually(answer: T) -> Self {
        Self {
            usual: RefCell::new(Ok(answer)),
            next: RefCell::default(),
        }
    }

    pub(super) async fn get(&self) -> Result<T> {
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
    pub relinkable: Cell<bool>,
    pub kind: Cell<&'static str>,
    /// The code of a link, first or again.
    pub link_code: Answers<String>,
    pub linked: Answers<Linked>,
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
    pub pin: Answers<()>,
    pub vote_poll: Answers<()>,
    pub end_poll: Answers<()>,
    pub set_expire_timer: Answers<()>,
    pub set_typing: Answers<()>,
    pub sync_delete: Answers<()>,
    pub sync_contacts: Answers<()>,
    pub attachment: Answers<Option<Media>>,
    pub avatar: Answers<Option<Media>>,
    /// What it can say of a picture without being asked.
    pub known_avatars: RefCell<HashMap<AvatarRef, Option<Media>>>,
    pub sticker: Answers<Option<Media>>,
    pub sticker_packs: Answers<Vec<StickerPack>>,
    pub sticker_pack: Answers<Option<StickerPack>>,
    pub install_sticker_pack: Answers<()>,
    pub backfill: Answers<()>,
    pub mark_read: Answers<Option<ReadSummary>>,
    pub archive_state: Answers<Vec<ArchiveState>>,
    pub archive_has_outgoing: Answers<bool>,
    pub phone_privacy: Answers<PhonePrivacy>,
    pub update_phone_privacy: Answers<()>,
    pub answer_request: Answers<()>,
    pub set_blocked: Answers<()>,
    pub leave_group: Answers<()>,
    pub update_group: Answers<()>,
    pub create_group: Answers<Option<Conversation>>,
    pub safety_number: Answers<Option<SafetyNumber>>,
    pub look_up: Answers<Option<Lookup>>,
    pub verify_identity: Answers<()>,
    pub approve_identity: Answers<()>,
    pub update_profile: Answers<Contact>,
    pub delete_attachments: Answers<()>,
    pub archive_id: Answers<Option<String>>,
    pub reread_archive: Answers<Vec<Message>>,
    /// What `history` was asked, in order.
    pub history_queries: RefCell<Vec<(ConversationId, HistoryQuery)>>,
    /// A chat here has its pages served from these, oldest first, as an archive serves them.
    pub archived: RefCell<BTreeMap<ConversationId, Vec<Message>>>,
    /// The next pages of `archived` wait for these, one each.
    pub page_gates: RefCell<VecDeque<oneshot::Receiver<()>>>,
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
            relinkable: Cell::new(false),
            kind: Cell::new("fake"),
            link_code: Answers::usually("sgnl://linkdevice?uuid=fake".to_owned()),
            linked: Answers::usually(Linked {
                account: me.id.clone(),
                history_warning: None,
            }),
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
            pin: Answers::default(),
            vote_poll: Answers::default(),
            end_poll: Answers::default(),
            set_expire_timer: Answers::default(),
            set_typing: Answers::default(),
            sync_delete: Answers::default(),
            sync_contacts: Answers::default(),
            attachment: Answers::default(),
            avatar: Answers::default(),
            known_avatars: RefCell::default(),
            sticker: Answers::default(),
            sticker_packs: Answers::default(),
            sticker_pack: Answers::default(),
            install_sticker_pack: Answers::default(),
            backfill: Answers::default(),
            mark_read: Answers::default(),
            archive_state: Answers::default(),
            archive_has_outgoing: Answers::default(),
            phone_privacy: Answers::default(),
            update_phone_privacy: Answers::default(),
            answer_request: Answers::default(),
            set_blocked: Answers::default(),
            leave_group: Answers::default(),
            update_group: Answers::default(),
            create_group: Answers::default(),
            safety_number: Answers::default(),
            look_up: Answers::default(),
            verify_identity: Answers::default(),
            approve_identity: Answers::default(),
            update_profile: Answers::default(),
            delete_attachments: Answers::default(),
            archive_id: Answers::default(),
            reread_archive: Answers::default(),
            history_queries: RefCell::default(),
            archived: RefCell::default(),
            page_gates: RefCell::default(),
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

fn archive_names(messages: &[ArchiveRef]) -> String {
    let mut names: Vec<_> = messages.iter().map(|m| m.id.to_string()).collect();
    names.sort();
    names.join(",")
}

#[async_trait(?Send)]
impl ChatBackend for FakeBackend {
    fn kind(&self) -> &'static str {
        self.kind.get()
    }

    fn features(&self) -> Features {
        self.features.get()
    }

    fn can_relink(&self) -> bool {
        self.relinkable.get()
    }

    async fn start_link(&self) -> Result<String> {
        self.note("start link".into());
        self.link_code.get().await
    }

    async fn finish_link(&self, _: &str, device_name: &str) -> Result<Linked> {
        self.note(format!("finish link as {device_name}"));
        self.linked.get().await
    }

    async fn start_relink(&self) -> Result<String> {
        self.note("start relink".into());
        self.link_code.get().await
    }

    async fn finish_relink(&self, _: &str, device_name: &str) -> Result<Linked> {
        self.note(format!("finish relink as {device_name}"));
        self.linked.get().await
    }

    async fn cancel_relink(&self) -> Result<()> {
        self.note("cancel relink".into());
        Ok(())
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
        self.note("conversations".into());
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
        self.set_typing.get().await
    }

    async fn admin_delete(&self, chat: &ConversationId, message: &MessageRef) -> Result<()> {
        self.note(format!("admin delete {chat} {}", message.id()));
        self.delete.get().await
    }

    async fn pin(&self, pin: PinInput) -> Result<()> {
        self.note(format!("pin {pin:?}"));
        self.pin.get().await
    }

    async fn vote_poll(&self, vote: PollVoteInput) -> Result<()> {
        self.note(format!(
            "vote {} {:?} #{}",
            vote.poll.id(),
            vote.options,
            vote.vote_count
        ));
        self.vote_poll.get().await
    }

    async fn end_poll(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.note(format!("end poll {chat} {sent_at}"));
        self.end_poll.get().await
    }

    async fn set_expire_timer(&self, chat: &ConversationId, seconds: u32) -> Result<()> {
        self.note(format!("timer {chat} {seconds}"));
        self.set_expire_timer.get().await
    }

    async fn sync_contacts(&self) -> Result<()> {
        self.note("sync contacts".to_owned());
        self.sync_contacts.get().await
    }

    async fn sync_delete_for_me(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
    ) -> Result<()> {
        self.note(format!("delete for me {chat} {}", names(messages)));
        self.sync_delete.get().await
    }

    /// The scripted bytes; with none scripted it fails.
    async fn attachment(
        &self,
        _chat: &ConversationId,
        attachment: &Attachment,
        fresh: bool,
    ) -> Result<Media> {
        let how = if fresh { " afresh" } else { "" };
        self.note(format!("attachment {}{how}", attachment.id));
        let media = self.attachment.get().await?;
        media.ok_or_else(|| Error::new(ErrorKind::Io, "no answer set"))
    }

    async fn avatar(&self, who: &AvatarRef) -> Result<Option<Media>> {
        self.note(format!("avatar {}", who.key()));
        let answer = self.avatar.get().await?;
        self.known_avatars
            .borrow_mut()
            .insert(who.clone(), answer.clone());
        Ok(answer)
    }

    fn known_avatar(&self, who: &AvatarRef) -> Option<Option<Media>> {
        self.known_avatars.borrow().get(who).cloned()
    }

    async fn sticker(&self, sticker: &StickerContent, _fresh: bool) -> Result<Media> {
        self.note(format!(
            "sticker {} {}",
            sticker.pack_id, sticker.sticker_id
        ));
        let media = self.sticker.get().await?;
        media.ok_or_else(|| Error::new(ErrorKind::Io, "no answer set"))
    }

    async fn sticker_packs(&self) -> Result<Vec<StickerPack>> {
        self.note("sticker packs".to_owned());
        self.sticker_packs.get().await
    }

    async fn sticker_pack(&self, sticker: &StickerContent) -> Result<StickerPack> {
        self.note(format!("sticker pack {}", sticker.pack_id));
        let pack = self.sticker_pack.get().await?;
        pack.ok_or_else(|| Error::new(ErrorKind::Io, "no answer set"))
    }

    async fn install_sticker_pack(&self, sticker: &StickerContent) -> Result<()> {
        self.note(format!("install pack {}", sticker.pack_id));
        self.install_sticker_pack.get().await
    }

    async fn request_backfill(
        &self,
        chat: &ConversationId,
        message: &MessageRef,
        ids: &[String],
    ) -> Result<()> {
        let id = message.id();
        self.note(format!("ask phone {chat} {id} {}", ids.join(",")));
        self.backfill.get().await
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

    async fn archive_id(&self) -> Result<Option<String>> {
        self.note("archive id".to_owned());
        self.archive_id.get().await
    }

    async fn reread_archive(&self, messages: &[Message]) -> Result<Vec<Message>> {
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        self.note(format!("reread {}", ids.join(",")));
        self.reread_archive.get().await
    }

    async fn history(&self, chat: &ConversationId, page: HistoryQuery) -> Result<HistoryPage> {
        self.note(format!("history {chat} {}", page.limit));
        let served = self.serve(chat, &page);
        self.history_queries.borrow_mut().push((chat.clone(), page));
        if let Some(served) = served {
            let gate = self.page_gates.borrow_mut().pop_front();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            give_way().await;
            return Ok(served);
        }
        self.history.get().await
    }

    async fn archive_has_outgoing(&self, chat: &ConversationId) -> Result<bool> {
        self.note(format!("wrote in {chat}?"));
        self.archive_has_outgoing.get().await
    }

    async fn mark_archive_read(&self, messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        self.note(format!("start countdowns {}", archive_names(messages)));
        self.archive_state.get().await
    }

    async fn archive_state(&self, messages: &[ArchiveRef]) -> Result<Vec<ArchiveState>> {
        self.note(format!("ask countdowns {}", archive_names(messages)));
        self.archive_state.get().await
    }

    async fn phone_privacy(&self) -> Result<PhonePrivacy> {
        self.note("phone privacy".into());
        self.phone_privacy.get().await
    }

    async fn update_phone_privacy(&self, change: PhonePrivacyChange) -> Result<()> {
        self.note(format!("set {change:?}"));
        self.update_phone_privacy.get().await
    }

    async fn answer_request(&self, chat: &ConversationId, answer: RequestAnswer) -> Result<()> {
        self.note(format!("answer {chat} {answer:?}"));
        self.answer_request.get().await
    }

    async fn set_blocked(&self, chat: &ConversationId, blocked: bool) -> Result<()> {
        self.note(format!("blocked {chat} {blocked}"));
        self.set_blocked.get().await
    }

    async fn leave_group(&self, chat: &ConversationId, new_admins: &[ContactId]) -> Result<()> {
        let admins: Vec<_> = new_admins.iter().map(ContactId::as_str).collect();
        self.note(format!("leave {chat} {}", admins.join(",")));
        self.leave_group.get().await
    }

    async fn update_group(&self, chat: &ConversationId, change: GroupChange) -> Result<()> {
        self.note(format!("group {chat} {change:?}"));
        self.update_group.get().await
    }

    /// The group is the scripted one; with none scripted it fails.
    async fn create_group(&self, group: NewGroup) -> Result<Conversation> {
        self.note(format!("create {group:?}"));
        let made = self.create_group.get().await?;
        made.ok_or_else(|| Error::new(ErrorKind::Internal, "no answer set"))
    }

    /// Whoever is scripted; with nobody scripted it fails.
    async fn look_up(&self, query: RecipientQuery) -> Result<Lookup> {
        self.note(format!("look up {query:?}"));
        let found = self.look_up.get().await?;
        found.ok_or_else(|| Error::new(ErrorKind::Internal, "no answer set"))
    }

    async fn safety_number(&self, contact: &ContactId) -> Result<Option<SafetyNumber>> {
        self.note(format!("safety number {contact}"));
        self.safety_number.get().await
    }

    async fn verify_identity(&self, contact: &ContactId, digits: &str) -> Result<()> {
        self.note(format!("verify {contact} {digits}"));
        self.verify_identity.get().await
    }

    async fn approve_identity(&self, contact: &ContactId) -> Result<()> {
        self.note(format!("approve {contact}"));
        self.approve_identity.get().await
    }

    async fn update_profile(&self, profile: ProfileUpdate) -> Result<Contact> {
        self.note(format!("profile {profile:?}"));
        self.update_profile.get().await
    }

    /// Noted whether or not it works.
    async fn delete_attachments(&self, ids: &[String]) -> Result<usize> {
        self.note(format!("delete attachments {}", ids.join(",")));
        self.delete_attachments.get().await.map(|()| ids.len())
    }
}

impl FakeBackend {
    /// The page of `archived` before the query's cursor, or before its time without one.
    fn serve(&self, chat: &ConversationId, query: &HistoryQuery) -> Option<HistoryPage> {
        let archived = self.archived.borrow();
        let all = archived.get(chat)?;
        let end = query.before.as_ref().map_or(all.len(), |before| {
            let by_cursor = before.cursor.is_some();
            all.iter()
                .position(|m| {
                    if by_cursor {
                        m.history_cursor == before.cursor
                    } else {
                        m.sent_at >= before.sent_at
                    }
                })
                .unwrap_or(if by_cursor { 0 } else { all.len() })
        });
        let start = end.saturating_sub(query.limit);
        Some(HistoryPage {
            messages: all[start..end].to_vec(),
            has_more_before: start > 0,
            read_up_to: None,
        })
    }
}
