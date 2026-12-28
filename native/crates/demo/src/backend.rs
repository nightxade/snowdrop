//! The demo as a backend: a well-mannered server that answers from memory.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use async_trait::async_trait;
use futures_channel::oneshot;
use jiff::tz::TimeZone;
use snowdrop_core::backend::{
    AvatarChange, ChatBackend, EditInput, EditResult, Event, Feature, Features, GroupChange,
    HistoryPage, HistoryQuery, IdentityTrust, Linked, Lookup, Media, MessageRef, NewGroup,
    OutgoingContent, OutgoingFile, OutgoingPreview, PackSticker, PinInput, PollVoteInput,
    ProfileUpdate, ReactInput, ReadSummary, ReceiptKind, RequestAnswer, SafetyNumber, SendInput,
    SendResult, StickerPack,
};
use snowdrop_core::stores::session::BackfillStatus;
use snowdrop_core::{Emitter, Error, ErrorKind, Outcome, Result, Runtime, Subscription, data_url};
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{
    ConnectionStatus, Conversation, GroupLinkMode, GroupPermissions,
};
use snowdrop_domain::group_lines::{describe_group_change, timer_sentence};
use snowdrop_domain::groups::{
    can_add_members, can_edit_group_info, can_send_to_group, is_group_admin, must_choose_new_admin,
};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    Attachment, LinkPreview, MessageKind, MessageStatus, PollContent, PollVote, Reaction,
    StickerContent,
};
use snowdrop_domain::message_ops::{Edit, apply_delete, apply_edit, apply_reaction};
use snowdrop_domain::poll::{apply_poll_terminate, apply_poll_vote};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId, ConversationKind, Message};

use crate::content::{CONTENT, Pack};
use crate::images::{face, sticker_url};
use crate::liveliness::Liveliness;
use crate::outside::Happening;
use crate::random::Random;
use crate::script::base36;
use crate::world::{Bulk, Chat, World, WorldOptions};

const FEATURES: [Feature; 18] = [
    Feature::History,
    Feature::Pins,
    Feature::Polls,
    Feature::AdminDelete,
    Feature::ConversationSettings,
    Feature::Groups,
    Feature::Lookup,
    Feature::MessageRequests,
    Feature::Blocking,
    Feature::SafetyNumbers,
    Feature::Attachments,
    Feature::Stickers,
    Feature::Profile,
    Feature::ReadSync,
    Feature::StickerPackInstall,
    Feature::AttachmentBackfill,
    Feature::DeleteSync,
    Feature::AttachmentDelete,
];

/// Who has no picture, among those who have one: a name in the script.
const FACELESS: &str = "annika";

/// A sent file up to this size stays with its message, to be shown later.
const MAX_INLINE_BYTES: u64 = 1_500_000;

/// The phone an account is on, and what a computer still lacks to use that. Clones are the same
/// one.
#[derive(Clone, Default)]
pub struct Phone(Rc<AtHand>);

impl fmt::Debug for Phone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Phone").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct AtHand {
    lacks: Cell<Option<ErrorKind>>,
    /// Waits for a scan of the code; hears whether it is on the right account.
    scan: RefCell<Option<oneshot::Sender<bool>>>,
    /// The computer it is on.
    backend: RefCell<Weak<Inner>>,
}

impl Phone {
    /// Nothing connects until it is there: with `NoAccount` once the phone scanned a code.
    pub fn set_lacking(&self, what: Option<ErrorKind>) {
        self.0.lacks.set(what);
    }

    /// It scans the code. `false`: none was shown.
    pub fn scan(&self, right_account: bool) -> bool {
        let scan = self.0.scan.borrow_mut().take();
        scan.is_some_and(|scan| scan.send(right_account).is_ok())
    }

    /// The demo it belongs to, once there is one.
    pub fn demo(&self) -> Option<DemoBackend> {
        self.0.backend.borrow().upgrade().map(DemoBackend)
    }

    async fn scanned(&self) -> Result<bool> {
        let (scan, scanned) = oneshot::channel();
        self.0.scan.borrow_mut().replace(scan);
        let given_up = |_| Error::new(ErrorKind::Aborted, "Linking was given up");
        scanned.await.map_err(given_up)
    }
}

const LINK: &str = "sgnl://linkdevice?uuid=demo&pub_key=demo";

#[derive(Clone, Debug)]
pub struct Options {
    pub seed: u32,
    pub zone: TimeZone,
    /// How long every call takes.
    pub latency: Duration,
    pub bulk: Option<Bulk>,
    /// People and groups have pictures, all but [`FACELESS`].
    pub faces: bool,
    /// What it says it is. Under another name the app treats it as a real account.
    pub kind: &'static str,
    pub phone: Phone,
    /// It does not say by itself that everything has arrived, and says when that begins, as the
    /// patched signal-cli does.
    pub holds_catch_up: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: 42,
            zone: TimeZone::system(),
            latency: Duration::ZERO,
            bulk: None,
            faces: false,
            kind: "mock",
            phone: Phone::default(),
            holds_catch_up: false,
        }
    }
}

/// Clones are the same demo.
#[derive(Clone)]
pub struct DemoBackend(pub(crate) Rc<Inner>);

impl fmt::Debug for DemoBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemoBackend").finish_non_exhaustive()
    }
}

pub(crate) struct Inner {
    pub(crate) runtime: Runtime,
    pub(crate) emitter: Emitter<Event>,
    pub(crate) world: RefCell<World>,
    pub(crate) random: RefCell<Random>,
    pub(crate) liveliness: Liveliness,
    status: Cell<ConnectionStatus>,
    features: Cell<Features>,
    latency: Duration,
    kind: &'static str,
    pub(crate) history_delay: Cell<Duration>,
    /// No two messages of the user's have the same time.
    last_sent: Cell<Millis>,
    pub(crate) send_delay: Cell<Duration>,
    pub(crate) reads_taken: Cell<u32>,
    pub(crate) answer_delay: Cell<Duration>,
    /// Extra time until a message is received and read.
    pub(crate) receipts_delay: Cell<Duration>,
    /// What happened since the connection was lost, while it is.
    pub(crate) missed: RefCell<Option<Vec<Happening>>>,
    failures: RefCell<VecDeque<Error>>,
    lookups_limited: Cell<bool>,
    trust: RefCell<HashMap<ContactId, IdentityTrust>>,
    /// How often someone's key was replaced.
    key_changes: RefCell<HashMap<ContactId, u32>>,
    installed: RefCell<HashSet<&'static str>>,
    /// The answers so far, to who has which picture.
    faces: RefCell<HashMap<AvatarRef, Option<Media>>>,
    phone: Phone,
    holds_catch_up: bool,
}

/// The demo refuses before anything happens.
fn refused(why: &str) -> Error {
    Error::new(ErrorKind::Unknown, why).outcome(Outcome::NotSent)
}

/// Sixty digits that stay the same for a key. Not a real safety number.
fn safety_digits(me: &ContactId, contact: &ContactId, key_changes: u32) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in format!("{me}|{contact}|{key_changes}").bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    let groups = (0..12).map(|i| {
        hash = (hash ^ (hash >> 15))
            .wrapping_mul(2_246_822_519)
            .wrapping_add(i);
        format!("{:05}", hash % 100_000)
    });
    groups.collect::<Vec<_>>().join(" ")
}

/// The file's bytes as an address, unless it is too large to keep.
fn kept(file: &OutgoingFile, size: u64) -> Result<Option<String>> {
    if size > MAX_INLINE_BYTES {
        return Ok(None);
    }
    let bytes = file.data.read().map_err(|e| unreadable(&e))?;
    let content_type = match file.content_type.as_str() {
        "" => "application/octet-stream".to_owned(),
        known => known.to_owned(),
    };
    Ok(Some(data_url::encode(&Media {
        content_type,
        bytes,
    })))
}

fn unreadable(error: &std::io::Error) -> Error {
    Error::new(ErrorKind::Io, error.to_string()).outcome(Outcome::NotSent)
}

fn attachment(file: &OutgoingFile, id: String) -> Result<Attachment> {
    let size = file.data.size().map_err(|e| unreadable(&e))?;
    Ok(Attachment {
        id,
        content_type: file.content_type.clone(),
        file_name: Some(file.name.clone()),
        size: Some(size),
        width: file.size.map(|(width, _)| width),
        height: file.size.map(|(_, height)| height),
        voice_note: file.voice_note,
        url: kept(file, size)?,
        ..Attachment::default()
    })
}

fn preview(input: &OutgoingPreview, sent_at: Millis) -> Result<LinkPreview> {
    let id = format!("{}-preview", base36(sent_at));
    let image = input.image.as_ref().map(|image| attachment(image, id));
    let mut image = image.transpose()?;
    if let Some(image) = &mut image {
        image.file_name = None;
    }
    Ok(LinkPreview {
        url: input.url.clone(),
        title: Some(input.title.clone()),
        description: input.description.clone().filter(|text| !text.is_empty()),
        image,
    })
}

fn is_demo_number(number: &str) -> bool {
    let last = number.strip_prefix("+1202555019");
    last.is_some_and(|last| last.len() == 1 && last.bytes().all(|b| b.is_ascii_digit()))
}

fn is_demo_username(username: &str) -> bool {
    let digits = username.strip_prefix("demo.");
    digits.is_some_and(|d| d.len() >= 2 && d.bytes().all(|b| b.is_ascii_digit()))
}

/// `list` with those of `add` it lacks, and without `remove`.
fn changed(list: &[ContactId], add: &[ContactId], remove: &[ContactId]) -> Vec<ContactId> {
    let mut out = list.to_vec();
    for id in add {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out.retain(|id| !remove.contains(id));
    out
}

impl DemoBackend {
    pub fn new(runtime: Runtime, options: Options) -> Self {
        let mut world = World::new(&WorldOptions {
            seed: options.seed,
            now: runtime.now(),
            zone: options.zone,
            bulk: options.bulk,
        });
        let mut features = Features::from_iter(FEATURES);
        if options.faces {
            features = features.with(Feature::Avatars);
            let faceless = world.people.get(FACELESS);
            for (id, contact) in &mut world.contacts {
                contact.has_avatar = Some(id) != faceless;
            }
        }
        if options.phone.0.lacks.get().is_some() {
            features = features.with(Feature::DeviceLinking);
        }
        let changed = world.changed_keys.iter();
        let trust = changed.map(|id| (id.clone(), IdentityTrust::Untrusted));
        let installed = CONTENT.sticker_packs.iter().filter(|p| p.installed);
        if options.holds_catch_up {
            features = features
                .with(Feature::CatchingUpSignal)
                .with(Feature::OrderedCatchingUp);
        }
        let inner = Rc::new(Inner {
            runtime,
            emitter: Emitter::default(),
            random: RefCell::new(Random::new(options.seed ^ 0x5eed)),
            liveliness: Liveliness::default(),
            status: Cell::new(ConnectionStatus::Offline),
            features: Cell::new(features),
            latency: options.latency,
            kind: options.kind,
            history_delay: Cell::default(),
            send_delay: Cell::default(),
            reads_taken: Cell::default(),
            answer_delay: Cell::default(),
            receipts_delay: Cell::default(),
            missed: RefCell::default(),
            last_sent: Cell::default(),
            failures: RefCell::default(),
            lookups_limited: Cell::default(),
            trust: RefCell::new(trust.collect()),
            key_changes: RefCell::default(),
            faces: RefCell::default(),
            installed: RefCell::new(installed.map(|p| p.id.as_str()).collect()),
            phone: options.phone,
            world: RefCell::new(world),
            holds_catch_up: options.holds_catch_up,
        });
        let phone = &inner.phone.0;
        phone.backend.replace(Rc::downgrade(&inner));
        Self(inner)
    }

    /// Reads what the demo holds. `look` must not call the backend.
    pub fn world<T>(&self, look: impl FnOnce(&World) -> T) -> T {
        look(&self.0.world.borrow())
    }

    /// Whether people go on talking by themselves. Disconnecting stops them.
    pub fn set_lively(&self, lively: bool) {
        self.0.set_lively(lively);
    }

    pub fn is_lively(&self) -> bool {
        self.0.is_lively()
    }

    // For tests: what a server, a phone or an older signal-cli might do.

    /// Has the next command fail.
    pub fn fail_next(&self, error: Error) {
        self.0.failures.borrow_mut().push_back(error);
    }

    /// A message arrives. One from someone blocked does not, as with signal-cli.
    pub fn deliver(&self, message: Message) {
        self.0.deliver(message);
    }

    /// Reports `event`. A group we left stays left, whatever an update of it says.
    pub fn emit(&self, event: Event) {
        self.0.emit(event);
    }

    pub fn set_feature(&self, feature: Feature, there: bool) {
        let features = self.0.features.get();
        self.0.features.set(if there {
            features.with(feature)
        } else {
            features.without(feature)
        });
        self.0.emitter.emit(&Event::FeaturesChanged);
    }

    /// Has every page of history take that much longer.
    pub fn set_history_delay(&self, delay: Duration) {
        self.0.history_delay.set(delay);
    }

    /// Has the server refuse to look anyone up for now.
    pub fn limit_lookups(&self) {
        self.0.lookups_limited.set(true);
    }

    /// Someone's key changes, and the user has not accepted the new one.
    pub fn change_identity(&self, contact: &ContactId) {
        let mut changes = self.0.key_changes.borrow_mut();
        *changes.entry(contact.clone()).or_default() += 1;
        let mut trust = self.0.trust.borrow_mut();
        trust.insert(contact.clone(), IdentityTrust::Untrusted);
    }

    /// The phone removes this device.
    pub fn refuse_account(&self) {
        self.0.emitter.emit(&Event::AccountRefused);
    }

    /// A phone scans the code for linking again. `false`: none was shown.
    pub fn scan_code(&self, same_account: bool) -> bool {
        self.0.phone.scan(same_account)
    }
}

impl Inner {
    pub(crate) fn set_status(&self, status: ConnectionStatus) {
        if self.status.replace(status) != status {
            self.emitter.emit(&Event::Status(status));
        }
    }

    pub(crate) async fn round_trip(&self) {
        if !self.latency.is_zero() {
            self.runtime.sleep(self.latency).await;
        }
    }

    /// Something has more to wait for than usual.
    async fn also_wait(&self, delay: &Cell<Duration>) {
        if !delay.get().is_zero() {
            self.runtime.sleep(delay.get()).await;
        }
    }

    /// A real server hears of nothing while there is no connection.
    fn check_not_gone(&self) -> Result<()> {
        if self.missed.borrow().is_some() {
            return Err(Error::new(ErrorKind::Unreachable, "Not connected"));
        }
        Ok(())
    }

    fn check_online(&self) -> Result<()> {
        match self.status.get() {
            ConnectionStatus::Online => Ok(()),
            _ => Err(refused("Not connected")),
        }
    }

    /// What every command begins with. Nothing has happened yet when it fails, or is dropped here.
    async fn command(&self) -> Result<()> {
        self.round_trip().await;
        self.check_online()?;
        match self.failures.borrow_mut().pop_front() {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    /// A time for something the user does now.
    pub(crate) fn stamp(&self) -> Millis {
        let at = self.runtime.now().max(self.last_sent.get() + 1);
        self.last_sent.set(at);
        at
    }

    pub(crate) fn me(&self) -> ContactId {
        self.world.borrow().me.clone()
    }

    pub(crate) fn deliver(&self, message: Message) {
        {
            let mut world = self.world.borrow_mut();
            if message.author_id != world.me {
                let author = world.contacts.get(&message.author_id);
                let chat = world.chats.get(&message.conversation_id);
                // Only a group's own flag is on the chat.
                if author.is_some_and(|c| c.blocked) || chat.is_some_and(|c| c.conversation.blocked)
                {
                    return;
                }
            }
            world.append(message.clone());
        }
        self.emitter.emit(&Event::Message {
            message: Box::new(message),
            server_at: None,
        });
    }

    /// The line for a change of the user's own, which nothing echoes.
    fn deliver_own_line(&self, chat: &ConversationId, text: String) {
        self.deliver(Message {
            kind: MessageKind::System,
            status: MessageStatus::Sent,
            system_text: Some(text),
            ..Message::new(chat.clone(), self.me(), self.stamp())
        });
    }

    pub(crate) fn emit(&self, mut event: Event) {
        if let Event::ConversationUpdated(update) = &mut event {
            let world = self.world.borrow();
            let known = world.chats.get(&update.id);
            if known.is_some_and(|c| c.conversation.left) && !update.left {
                update.left = true;
                update.member_ids.retain(|id| *id != world.me);
                update.admin_ids.retain(|id| *id != world.me);
            }
        }
        self.emitter.emit(&event);
    }

    fn conversation(&self, chat: &ConversationId) -> Result<Conversation> {
        let world = self.world.borrow();
        let known = world.chats.get(chat).map(|c| c.conversation.clone());
        known.ok_or_else(|| refused("Unknown conversation"))
    }

    pub(crate) fn group(&self, chat: &ConversationId) -> Result<Conversation> {
        let known = self.conversation(chat)?;
        if known.kind == ConversationKind::Group {
            Ok(known)
        } else {
            Err(refused("Not a group"))
        }
    }

    /// The chat, begun if it is with a person known here: a chat is there once a message is.
    fn open_chat(&self, chat: &ConversationId) -> Result<Conversation> {
        let begun = {
            let world = &mut *self.world.borrow_mut();
            let peer = match chat.parts() {
                Some((ConversationKind::Direct, peer)) if !world.chats.contains_key(chat) => {
                    world.contacts.get(&ContactId::from(peer))
                }
                _ => None,
            };
            peer.map(|peer| Conversation {
                last_activity_at: self.runtime.now(),
                ..Conversation::direct(&world.me, &peer.id, &peer.name)
            })
        };
        match begun {
            Some(begun) => {
                self.put_chat(begun.clone());
                Ok(begun)
            }
            None => self.conversation(chat),
        }
    }

    /// Stores a new or changed chat, and says so.
    pub(crate) fn put_chat(&self, conversation: Conversation) {
        {
            let chats = &mut self.world.borrow_mut().chats;
            if let Some(chat) = chats.get_mut(&conversation.id) {
                chat.conversation = conversation.clone();
            } else {
                chats.insert(conversation.id.clone(), Chat::new(conversation.clone()));
            }
        }
        let event = Event::ConversationUpdated(Box::new(conversation));
        self.emitter.emit(&event);
    }

    pub(crate) fn change_contact(
        &self,
        who: Option<&ContactId>,
        change: impl FnOnce(&mut Contact),
    ) {
        let contact = {
            let contacts = &mut self.world.borrow_mut().contacts;
            let Some(contact) = who.and_then(|who| contacts.get_mut(who)) else {
                return;
            };
            change(contact);
            contact.clone()
        };
        let event = Event::ContactUpdated(Box::new(contact));
        self.emitter.emit(&event);
    }

    fn change_message(
        &self,
        chat: &ConversationId,
        target: &MessageRef,
        change: impl FnOnce(&mut Message),
    ) -> Result<()> {
        let mut world = self.world.borrow_mut();
        let history = world.chats.get_mut(chat).map(|c| &mut c.history);
        let message = history
            .and_then(|h| {
                h.iter_mut()
                    .find(|m| m.author_id == target.author && m.sent_at == target.sent_at)
            })
            .ok_or_else(|| refused("Message not found"))?;
        change(message);
        Ok(())
    }

    fn change_own_message(
        &self,
        chat: &ConversationId,
        sent_at: Millis,
        change: impl FnOnce(&mut Message),
    ) -> Result<()> {
        let author = self.me();
        self.change_message(chat, &MessageRef { author, sent_at }, change)
    }

    /// The first recipient gets a message soon, and reads it a little later.
    fn schedule_receipts(self: &Rc<Self>, conversation: &Conversation, sent_at: Millis) {
        let me = self.me();
        let Some(from) = conversation.member_ids.iter().find(|id| **id != me) else {
            return;
        };
        let read = 2_500 + self.random.borrow_mut().int(0, 3_500).unsigned_abs();
        for (kind, after) in [(ReceiptKind::Delivered, 600), (ReceiptKind::Read, read)] {
            let receipt = Event::Receipt {
                from: from.clone(),
                sent_ats: vec![sent_at],
                kind,
            };
            let after = Duration::from_millis(after) + self.receipts_delay.get();
            self.emit_after(after, receipt);
        }
    }

    fn emit_after(self: &Rc<Self>, delay: Duration, event: Event) {
        let (weak, runtime) = (Rc::downgrade(self), self.runtime.clone());
        let work = async move {
            runtime.sleep(delay).await;
            if let Some(this) = weak.upgrade() {
                this.emitter.emit(&event);
            }
        };
        self.runtime.spawn(work).detach();
    }

    fn safety_number(&self, contact: &ContactId) -> Option<SafetyNumber> {
        let world = self.world.borrow();
        if *contact == world.me || !world.contacts.contains_key(contact) {
            return None;
        }
        let changes = self.key_changes.borrow().get(contact).copied();
        let digits = safety_digits(&world.me, contact, changes.unwrap_or(0));
        let trust = self.trust.borrow().get(contact).copied();
        Some(SafetyNumber {
            qr: Some(digits.bytes().filter(|b| *b != b' ').collect()),
            digits,
            trust: trust.unwrap_or(IdentityTrust::Default),
        })
    }

    fn pack(&self, pack: &Pack) -> StickerPack {
        let stickers: Vec<PackSticker> = (0..)
            .zip(&pack.emoji)
            .map(|(id, emoji)| PackSticker {
                id,
                emoji: emoji.clone(),
                image: data_url::decode(&sticker_url(emoji)),
            })
            .collect();
        StickerPack {
            id: pack.id.clone(),
            title: pack.title.clone(),
            author: pack.author.clone(),
            cover: stickers[0].clone(),
            stickers,
            installed: self.installed.borrow().contains(pack.id.as_str()),
        }
    }

    fn after_change(&self, conversation: &Conversation, change: &GroupChange) -> Conversation {
        let mut next = conversation.clone();
        if let Some(title) = &change.title {
            next.title.clone_from(title);
        }
        if let Some(description) = &change.description {
            next.description = Some(description.clone()).filter(|text| !text.is_empty());
        }
        if let Some(avatar) = &change.avatar {
            next.avatar_url = Some(data_url::encode(avatar).into());
        }
        let (added, removed) = (&change.add_members, &change.remove_members);
        next.member_ids = changed(&next.member_ids, added, removed);
        // Whoever is let in, turned down or taken out no longer waits.
        let decided = [added.as_slice(), removed].concat();
        for waiting in [
            &mut next.pending_member_ids,
            &mut next.requesting_member_ids,
        ] {
            let left = changed(waiting.as_deref().unwrap_or_default(), &[], &decided);
            *waiting = Some(left);
        }
        let mut admins = change.add_admins.clone();
        admins.retain(|id| next.member_ids.contains(id));
        next.admin_ids = changed(&next.admin_ids, &[], removed);
        next.admin_ids = changed(&next.admin_ids, &admins, &change.remove_admins);

        let has_link = next.invite_link.is_some();
        if change.link == Some(GroupLinkMode::Off) {
            next.invite_link = None;
        } else if (change.link.is_some() && !has_link) || (change.reset_link && has_link) {
            let key = self.random.borrow_mut().base64(9);
            next.invite_link = Some(format!("https://signal.group/#demo-{key}"));
        }
        if changes_permissions(change) {
            let mut permissions = next.permissions.unwrap_or_default();
            for (setting, to) in [
                (&mut permissions.add_member, change.who_adds_members),
                (&mut permissions.edit_details, change.who_edits_details),
                (&mut permissions.send_messages, change.who_sends),
            ] {
                *setting = to.unwrap_or(*setting);
            }
            next.permissions = Some(permissions);
        }
        next
    }
}

fn changes_permissions(change: &GroupChange) -> bool {
    change.who_adds_members.is_some()
        || change.who_edits_details.is_some()
        || change.who_sends.is_some()
}

/// Whether the group's rules let `me` do all of this.
fn may_change(group: &Conversation, me: &ContactId, change: &GroupChange) -> bool {
    let (group, me) = (Some(group), Some(me));
    let manages = !change.remove_members.is_empty()
        || !change.add_admins.is_empty()
        || !change.remove_admins.is_empty()
        || change.link.is_some()
        || change.reset_link
        || changes_permissions(change);
    let edits = change.title.is_some() || change.description.is_some() || change.avatar.is_some();
    (!manages || is_group_admin(group, me))
        && (!edits || can_edit_group_info(group, me))
        && (change.add_members.is_empty() || can_add_members(group, me))
}

#[async_trait(?Send)]
impl ChatBackend for DemoBackend {
    fn kind(&self) -> &'static str {
        self.0.kind
    }

    fn features(&self) -> Features {
        self.0.features.get()
    }

    fn subscribe(&self, listener: Rc<dyn Fn(&Event)>) -> Subscription {
        self.0.emitter.subscribe(move |event| listener(event))
    }

    async fn connect(&self) -> Result<()> {
        self.0.set_status(ConnectionStatus::Connecting);
        self.0.round_trip().await;
        if let Some(what) = self.0.phone.0.lacks.get() {
            self.0.set_status(ConnectionStatus::Offline);
            return Err(Error::new(what, ""));
        }
        self.0.set_status(ConnectionStatus::Online);
        // Nothing waited on a server meanwhile.
        if !self.0.holds_catch_up {
            self.0.emitter.emit(&Event::CaughtUp(None));
        }
        Ok(())
    }

    async fn disconnect(&self) -> Result<()> {
        self.set_lively(false);
        self.0.set_status(ConnectionStatus::Offline);
        Ok(())
    }

    fn status(&self) -> ConnectionStatus {
        self.0.status.get()
    }

    async fn me(&self) -> Result<Contact> {
        self.0.round_trip().await;
        Ok(self.world(|w| w.contacts[&w.me].clone()))
    }

    async fn contacts(&self) -> Result<Vec<Contact>> {
        self.0.round_trip().await;
        Ok(self.world(|w| {
            let others = w.contacts.values().filter(|c| !c.is_self);
            others.cloned().collect()
        }))
    }

    async fn conversations(&self) -> Result<Vec<Conversation>> {
        self.0.round_trip().await;
        Ok(self.world(|w| w.chats.values().map(|c| c.conversation.clone()).collect()))
    }

    async fn send(&self, input: SendInput) -> Result<SendResult> {
        let this = &self.0;
        this.also_wait(&this.send_delay).await;
        this.command().await?;
        let conversation = this.open_chat(&input.chat)?;
        let me = this.me();
        if !can_send_to_group(Some(&conversation), Some(&me)) {
            return Err(refused("Only admins can send messages in this group"));
        }
        let peer = this.world.borrow().peer(&conversation).cloned();
        if let Some(peer) = &peer
            && this.trust.borrow().get(peer) == Some(&IdentityTrust::Untrusted)
        {
            let why = "Failed to send message due to untrusted identities";
            let mut error = Error::new(ErrorKind::SendFailed, why).outcome(Outcome::NotSent);
            error.untrusted = vec![peer.clone()];
            return Err(error);
        }

        let sent_at = this.stamp();
        let mut message = Message {
            quote: input.quote,
            status: MessageStatus::Sent,
            ..Message::new(input.chat.clone(), me, sent_at)
        };
        match input.content {
            OutgoingContent::Text(text) => {
                let files = text.files.iter().enumerate();
                message.attachments = files
                    .map(|(i, file)| attachment(file, format!("{}-{i}", base36(sent_at))))
                    .collect::<Result<_>>()?;
                let link = text.preview.as_ref().map(|p| preview(p, sent_at));
                message.previews = link.transpose()?.map(|preview| vec![preview]);
                message.body = text.body;
                message.ranges = text.ranges;
            }
            OutgoingContent::Sticker(sticker) => message.sticker = Some(sticker),
            OutgoingContent::Poll(poll) => {
                message.poll = Some(PollContent {
                    question: poll.question,
                    options: poll.options,
                    allow_multiple: poll.allow_multiple,
                    ended: false,
                    ended_at: None,
                    votes: Vec::new(),
                });
            }
        }
        let result = SendResult {
            sent_at,
            attachments: Some(message.attachments.clone()),
            preview: message.previews.iter().flatten().next().cloned(),
            failures: Vec::new(),
        };
        this.world.borrow_mut().append(message);
        this.schedule_receipts(&conversation, sent_at);
        if peer.is_some() {
            this.answer(&input.chat);
        }
        Ok(result)
    }

    async fn edit(&self, input: EditInput) -> Result<EditResult> {
        self.0.command().await?;
        let sent_at = self.0.stamp();
        let link = input.preview.as_ref().map(|p| preview(p, sent_at));
        let link = link.transpose()?;
        let edit = Edit {
            body: input.body,
            ranges: input.ranges,
            edited_at: sent_at,
            previews: link.clone().map(|preview| vec![preview]),
            sent_emoji: None,
        };
        self.0
            .change_own_message(&input.chat, input.target_sent_at, |m| {
                apply_edit(m, edit);
            })?;
        Ok(EditResult {
            sent_at,
            preview: link,
        })
    }

    async fn avatar(&self, who: &AvatarRef) -> Result<Option<Media>> {
        self.0.round_trip().await;
        let faceless = self.world(|w| w.people.get(FACELESS).cloned());
        let answer = match who {
            AvatarRef::Contact(id) if Some(id) == faceless.as_ref() => None,
            _ => Some(face(&who.key())),
        };
        let mut faces = self.0.faces.borrow_mut();
        faces.insert(who.clone(), answer.clone());
        Ok(answer)
    }

    fn known_avatar(&self, who: &AvatarRef) -> Option<Option<Media>> {
        self.0.faces.borrow().get(who).cloned()
    }

    async fn react(&self, input: ReactInput) -> Result<()> {
        self.0.command().await?;
        let reaction = Reaction {
            emoji: input.emoji,
            author_id: self.0.me(),
            at: self.0.runtime.now(),
        };
        self.0.change_message(&input.chat, &input.target, |m| {
            apply_reaction(&mut m.reactions, reaction, input.remove);
        })
    }

    async fn delete_for_everyone(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.0.command().await?;
        self.0
            .change_own_message(chat, sent_at, |m| apply_delete(m, None))
    }

    async fn set_typing(&self, _chat: &ConversationId, _typing: bool) -> Result<()> {
        self.0.round_trip().await;
        Ok(())
    }

    async fn mark_read(
        &self,
        chat: &ConversationId,
        messages: &[MessageRef],
        _sync_only: bool,
    ) -> Result<Option<ReadSummary>> {
        self.0.round_trip().await;
        self.0.check_not_gone()?;
        self.0.reads_taken.update(|taken| taken + 1);
        let newest = messages.iter().map(|m| m.sent_at).max();
        if let Some(chat) = self.0.world.borrow_mut().chats.get_mut(chat) {
            chat.read_up_to = chat.read_up_to.max(newest.unwrap_or(0));
        }
        Ok(None)
    }

    async fn admin_delete(&self, chat: &ConversationId, target: &MessageRef) -> Result<()> {
        self.0.command().await?;
        let me = self.0.me();
        if !self.0.conversation(chat)?.admin_ids.contains(&me) {
            return Err(refused("Not a group admin"));
        }
        self.0
            .change_message(chat, target, |m| apply_delete(m, Some(&me)))
    }

    async fn pin(&self, input: PinInput) -> Result<()> {
        self.0.command().await?;
        self.0.change_message(&input.chat, &input.target, |m| {
            m.pinned = Some(input.pin);
        })
    }

    async fn vote_poll(&self, input: PollVoteInput) -> Result<()> {
        self.0.command().await?;
        let vote = PollVote {
            voter_id: self.0.me(),
            option_indexes: input.options,
            vote_count: input.vote_count,
            at: self.0.runtime.now(),
        };
        self.0.change_message(&input.chat, &input.poll, |m| {
            apply_poll_vote(m, vote);
        })
    }

    async fn end_poll(&self, chat: &ConversationId, sent_at: Millis) -> Result<()> {
        self.0.command().await?;
        self.0.change_own_message(chat, sent_at, |m| {
            apply_poll_terminate(m, None);
        })
    }

    async fn set_expire_timer(&self, chat: &ConversationId, seconds: u32) -> Result<()> {
        self.0.round_trip().await;
        self.0.check_online()?;
        let before = self.0.conversation(chat)?;
        self.0.put_chat(Conversation {
            expire_timer_sec: seconds,
            ..before.clone()
        });
        if seconds != before.expire_timer_sec {
            self.0
                .deliver_own_line(chat, timer_sentence(Some("You"), seconds));
        }
        Ok(())
    }

    async fn update_group(&self, chat: &ConversationId, change: GroupChange) -> Result<()> {
        self.0.command().await?;
        let before = self.0.group(chat)?;
        let me = self.0.me();
        if !may_change(&before, &me, &change) {
            return Err(refused("Not allowed to do that in this group"));
        }
        let after = self.0.after_change(&before, &change);
        self.0.put_chat(after.clone());
        let lines = self.world(|world| {
            let name_of = |id: &str| match world.contacts.get(&ContactId::from(id)) {
                Some(contact) if contact.is_self => "You".to_owned(),
                Some(contact) => contact.name.clone(),
                None => id.to_owned(),
            };
            describe_group_change(&before, &after, Some("You"), &name_of, true)
        });
        if !lines.is_empty() {
            self.0.deliver_own_line(chat, lines.join(" "));
        }
        Ok(())
    }

    async fn create_group(&self, group: NewGroup) -> Result<Conversation> {
        self.0.command().await?;
        let me = self.0.me();
        let id = ConversationId::group(&self.0.random.borrow_mut().base64(32));
        let conversation = Conversation {
            admin_ids: vec![me.clone()],
            last_activity_at: self.0.runtime.now(),
            permissions: Some(GroupPermissions::default()),
            pending_member_ids: Some(Vec::new()),
            requesting_member_ids: Some(Vec::new()),
            banned_ids: Some(Vec::new()),
            avatar_url: group.avatar.as_ref().map(|a| data_url::encode(a).into()),
            ..Conversation::group(id.clone(), group.title, changed(&[me], &group.members, &[]))
        };
        self.0.put_chat(conversation);
        self.0
            .deliver_own_line(&id, "You created the group.".to_owned());
        self.0.conversation(&id)
    }

    async fn leave_group(&self, chat: &ConversationId, new_admins: &[ContactId]) -> Result<()> {
        self.0.command().await?;
        let mut group = self.0.group(chat)?;
        let me = self.0.me();
        if must_choose_new_admin(Some(&group), Some(&me)) && new_admins.is_empty() {
            return Err(refused("Choose a new admin before leaving"));
        }
        let mut admins = new_admins.to_vec();
        admins.retain(|id| group.member_ids.contains(id));
        let leaving = [me];
        group.admin_ids = changed(&group.admin_ids, &admins, &leaving);
        group.member_ids = changed(&group.member_ids, &[], &leaving);
        // The chat and its history stay, to be read.
        group.left = true;
        self.0.put_chat(group);
        self.0
            .deliver_own_line(chat, "You left the group.".to_owned());
        Ok(())
    }

    /// On Signal are the people of the demo, by number, and +1 202 555 0190 to 0199 and every
    /// `demo.NN`. Whoever is found becomes a contact, so that a first message can reach them.
    async fn look_up(&self, query: RecipientQuery) -> Result<Lookup> {
        self.0.command().await?;
        if self.0.lookups_limited.get() {
            return Ok(Lookup::RateLimited);
        }
        let world = &mut *self.0.world.borrow_mut();
        let (label, number, username) = match query {
            RecipientQuery::Phone(number) => (number.clone(), Some(number), None),
            RecipientQuery::Username(name) => (name.clone(), None, Some(name)),
        };
        let mut others = world.contacts.values().filter(|c| !c.is_self);
        let by_number = others.find(|c| number.is_some() && c.number == number);
        if let Some(known) = by_number {
            return Ok(Lookup::Found {
                id: known.id.clone(),
                number,
                username: None,
                name: Some(known.name.clone()),
            });
        }
        let registered = number.as_deref().is_some_and(is_demo_number)
            || username.as_deref().is_some_and(is_demo_username);
        if !registered {
            return Ok(Lookup::NotRegistered);
        }
        let known = world.contacts.values().find(|c| c.name == label);
        let id = if let Some(known) = known {
            known.id.clone()
        } else {
            let id = self.0.random.borrow_mut().uuid();
            let stranger = Contact {
                name: label.clone(),
                color: color_for_id(&id),
                id: id.into(),
                number: number.clone(),
                ..Contact::default()
            };
            let id = stranger.id.clone();
            world.contacts.insert(id.clone(), stranger);
            id
        };
        Ok(Lookup::Found {
            id,
            number,
            username,
            name: Some(label),
        })
    }

    async fn answer_request(&self, chat: &ConversationId, answer: RequestAnswer) -> Result<()> {
        self.0.also_wait(&self.0.answer_delay).await;
        self.0.round_trip().await;
        self.0.check_online()?;
        let conversation = self.0.conversation(chat)?;
        match answer {
            RequestAnswer::Accept => {
                let peer = self.0.world.borrow().peer(&conversation).cloned();
                self.0
                    .change_contact(peer.as_ref(), |c| c.profile_sharing = true);
            }
            RequestAnswer::Delete => {
                self.0.world.borrow_mut().chats.shift_remove(chat);
            }
        }
        Ok(())
    }

    async fn set_blocked(&self, chat: &ConversationId, blocked: bool) -> Result<()> {
        self.0.round_trip().await;
        self.0.check_online()?;
        // A person can be blocked without there being a chat with them.
        if let Some((ConversationKind::Direct, peer)) = chat.parts() {
            self.0.change_contact(Some(&peer.into()), |c| {
                c.blocked = blocked;
                // Unblocking accepts them, too, as in Signal's own apps.
                c.profile_sharing |= !blocked;
            });
            return Ok(());
        }
        let group = self.0.conversation(chat)?;
        self.0.put_chat(Conversation { blocked, ..group });
        Ok(())
    }

    async fn safety_number(&self, contact: &ContactId) -> Result<Option<SafetyNumber>> {
        self.0.command().await?;
        Ok(self.0.safety_number(contact))
    }

    async fn verify_identity(&self, contact: &ContactId, digits: &str) -> Result<()> {
        self.0.command().await?;
        let current = self.0.safety_number(contact);
        if current.is_none_or(|current| current.digits != digits) {
            return Err(Error::refused("The safety number does not match"));
        }
        let mut trust = self.0.trust.borrow_mut();
        trust.insert(contact.clone(), IdentityTrust::Verified);
        Ok(())
    }

    async fn approve_identity(&self, contact: &ContactId) -> Result<()> {
        self.0.command().await?;
        if self.0.safety_number(contact).is_none() {
            return Err(Error::refused("No key"));
        }
        let mut trust = self.0.trust.borrow_mut();
        trust.insert(contact.clone(), IdentityTrust::Default);
        Ok(())
    }

    async fn update_profile(&self, profile: ProfileUpdate) -> Result<Contact> {
        self.0.round_trip().await;
        self.0.check_online()?;
        let given = |text: &String| Some(text.clone()).filter(|text| !text.is_empty());
        let names = [&profile.given_name, &profile.family_name];
        let names: Vec<String> = names.into_iter().filter_map(given).collect();
        let world = &mut *self.0.world.borrow_mut();
        let me = &mut world.contacts[&world.me];
        me.name = names.join(" ");
        me.profile_name = Some(me.name.clone());
        me.profile_given_name = Some(profile.given_name.clone());
        me.profile_family_name = given(&profile.family_name);
        me.about = given(&profile.about);
        me.about_emoji = given(&profile.about_emoji);
        match &profile.avatar {
            AvatarChange::Keep => {}
            AvatarChange::Remove => me.avatar_url = None,
            AvatarChange::Set(picture) => me.avatar_url = Some(data_url::encode(picture).into()),
        }
        Ok(me.clone())
    }

    async fn history(&self, chat: &ConversationId, query: HistoryQuery) -> Result<HistoryPage> {
        self.0.round_trip().await;
        self.0.also_wait(&self.0.history_delay).await;
        let world = self.0.world.borrow();
        let Some(chat) = world.chats.get(chat) else {
            return Ok(HistoryPage::default());
        };
        let history = &chat.history;
        let end = query.before.as_ref().and_then(|before| {
            let mut messages = history.iter();
            messages.position(|m| m.sent_at >= before.sent_at)
        });
        let end = end.unwrap_or(history.len());
        let start = end.saturating_sub(query.limit);
        Ok(HistoryPage {
            messages: history[start..end].to_vec(),
            has_more_before: start > 0,
            read_up_to: query.before.is_none().then_some(chat.read_up_to),
        })
    }

    async fn attachment(
        &self,
        _chat: &ConversationId,
        attachment: &Attachment,
        _fresh: bool,
    ) -> Result<Media> {
        self.0.command().await?;
        let media = attachment.url.as_deref().and_then(data_url::decode);
        media.ok_or_else(|| refused("Attachment not available"))
    }

    async fn request_backfill(
        &self,
        _chat: &ConversationId,
        message: &MessageRef,
        ids: &[String],
    ) -> Result<()> {
        self.0.round_trip().await;
        let answer = |status| Event::Backfill {
            target: message.clone(),
            status,
            ids: ids.to_vec(),
        };
        self.0.emitter.emit(&answer(BackfillStatus::Pending));
        let ready = answer(BackfillStatus::Ready);
        self.0.emit_after(Duration::from_millis(1_500), ready);
        Ok(())
    }

    /// Nothing is kept outside the messages, so all of them are gone.
    async fn delete_attachments(&self, ids: &[String]) -> Result<usize> {
        self.0.round_trip().await;
        Ok(ids.len())
    }

    async fn sticker_packs(&self) -> Result<Vec<StickerPack>> {
        self.0.round_trip().await;
        self.0.check_online()?;
        let packs = CONTENT.sticker_packs.iter().map(|pack| self.0.pack(pack));
        Ok(packs.filter(|pack| pack.installed).collect())
    }

    async fn sticker_pack(&self, sticker: &StickerContent) -> Result<StickerPack> {
        self.0.command().await?;
        let mut packs = CONTENT.sticker_packs.iter();
        let pack = packs.find(|pack| pack.id == sticker.pack_id);
        let pack = pack.ok_or_else(|| refused("Sticker pack not found"))?;
        Ok(self.0.pack(pack))
    }

    async fn install_sticker_pack(&self, sticker: &StickerContent) -> Result<()> {
        self.0.command().await?;
        let mut packs = CONTENT.sticker_packs.iter();
        let pack = packs.find(|pack| pack.id == sticker.pack_id);
        let pack = pack.ok_or_else(|| refused("Sticker pack not found"))?;
        self.0.installed.borrow_mut().insert(&pack.id);
        Ok(())
    }

    async fn sync_delete_for_me(
        &self,
        _chat: &ConversationId,
        _messages: &[MessageRef],
    ) -> Result<()> {
        // There is no other device.
        self.0.round_trip().await;
        self.0.check_not_gone()
    }

    async fn start_link(&self) -> Result<String> {
        self.0.round_trip().await;
        Ok(LINK.to_owned())
    }

    async fn finish_link(&self, _uri: &str, _device_name: &str) -> Result<Linked> {
        if !self.0.phone.scanned().await? {
            return Err(Error::new(ErrorKind::Timeout, "Nobody scanned the code"));
        }
        self.0.phone.set_lacking(None);
        Ok(Linked {
            account: self.0.me(),
            history_warning: None,
        })
    }

    fn can_relink(&self) -> bool {
        true
    }

    async fn start_relink(&self) -> Result<String> {
        Ok(LINK.to_owned())
    }

    async fn finish_relink(&self, _uri: &str, _device_name: &str) -> Result<Linked> {
        if self.0.phone.scanned().await? {
            return Ok(Linked {
                account: self.0.me(),
                history_warning: None,
            });
        }
        Err(Error::new(
            ErrorKind::WrongAccount,
            "That phone is on a different Signal account. Nothing from it was kept.",
        ))
    }

    async fn cancel_relink(&self) -> Result<()> {
        self.0.phone.0.scan.borrow_mut().take();
        Ok(())
    }
}
