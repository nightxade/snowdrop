//! What is on screen, held in a store so that commands, keybinds and plugins can drive
//! navigation without touching a widget. None of it outlives the app.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use snowdrop_domain::conversation::DraftMention;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

use super::spaces::{CategoryId, FolderId, SpaceId};
use crate::store::Store;

/// Oldest toasts are dropped beyond this, so that a chatty plugin cannot flood the screen.
pub const MAX_TOASTS: usize = 4;

/// What the rail has selected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    /// All direct chats, and the groups in no space.
    #[default]
    Home,
    Space(SpaceId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberAction {
    Remove,
    MakeAdmin,
    RemoveAdmin,
    Approve,
    Deny,
    Revoke,
}

/// A dialog about one group.
#[derive(Clone, PartialEq, Eq)]
pub enum GroupDialog {
    Edit,
    AddMembers,
    Link,
    Permissions,
    Leave,
    Member {
        member: ContactId,
        action: MemberAction,
    },
}

/// Whom a message is deleted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteFor {
    Me,
    Everyone,
    /// Someone else's, by an admin of the group.
    EveryoneAsAdmin,
}

/// A dialog about one message.
#[derive(Clone, PartialEq, Eq)]
pub enum MessageDialog {
    Delete(DeleteFor),
    /// Pins it, or takes the pin off.
    Pin(bool),
    EndPoll,
    Details,
    PollVotes,
    StickerPack,
    /// Adds an emoji that came with it to the user's own, by its name.
    Emoji(String),
}

#[derive(Clone, PartialEq, Eq)]
pub enum Modal {
    /// `query` is what it opens with (`>` lists commands).
    Switcher {
        query: Option<String>,
    },
    SearchAll,
    NewMessage,
    NewGroup,
    Forward {
        chat: ConversationId,
        messages: Vec<MessageId>,
    },
    Message {
        chat: ConversationId,
        message: MessageId,
        dialog: MessageDialog,
    },
    Block {
        chat: ConversationId,
        unblock: bool,
    },
    NewPoll(ConversationId),
    /// Of a chat that was not let in, or is blocked.
    DeleteRequest {
        chat: ConversationId,
    },
    SafetyNumber(ContactId),
    SafetyNumberChange {
        chat: ConversationId,
        nonce: String,
        contacts: Vec<ContactId>,
    },
    Group {
        chat: ConversationId,
        dialog: GroupDialog,
    },
    Settings {
        page: Option<String>,
    },
    Shortcuts,
    SignOut,
    CreateSpace {
        chats: Vec<ConversationId>,
    },
    EditSpace(SpaceId),
    DeleteSpace(SpaceId),
    EditFolder(FolderId),
    /// A new category, or the one given.
    Category {
        space: SpaceId,
        category: Option<CategoryId>,
    },
}

impl Modal {
    /// It covers the whole window: the chat behind it is not being looked at.
    pub fn is_full_screen(&self) -> bool {
        matches!(self, Self::Settings { .. })
    }
}

/// Tells one start of an edit from the next, so that the editor takes focus once for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EditSession(pub u64);

#[derive(Clone, PartialEq, Eq)]
pub struct Editing {
    pub chat: ConversationId,
    pub message: MessageId,
    /// Kept here, not in the row, so that it survives the row leaving the screen. `None` until
    /// the user types.
    pub draft: Option<String>,
    /// `None` until one is picked: the editor then starts from the message's own.
    pub mentions: Option<Vec<DraftMention>>,
    /// The link whose preview card the user removed.
    pub dismissed_preview: Option<String>,
    pub session: EditSession,
}

/// Where the list was scrolled, so that switching back restores the position.
#[derive(Clone, PartialEq)]
pub struct ScrollAnchor {
    pub message: MessageId,
    pub offset: f64,
    pub at_bottom: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Reply {
    pub to: MessageId,
    /// The message as last seen: the quote needs it after it has left the loaded window.
    pub source: Option<Rc<Message>>,
}

/// Everything held for one chat, so that a chat that is gone takes all of it along.
#[derive(Clone, Default)]
struct PerChat {
    reply: Option<Reply>,
    /// An edit with typed text whose chat was left: opening the chat again reopens it.
    parked_edit: Option<Editing>,
    /// Edits with typed text that gave way to an edit of another message.
    parked_drafts: BTreeMap<MessageId, Editing>,
    anchor: Option<ScrollAnchor>,
    /// The read cursor as the chat was opened, for a "new messages" divider that stays put.
    unread_marker: Option<Seq>,
    /// Away from the newest message, so what arrives is not seen.
    scrolled_up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastId(pub u64);

/// A button on a toast (Undo). The toast closes after it runs.
#[derive(Clone)]
pub struct ToastAction {
    pub label: String,
    pub run: Rc<dyn Fn()>,
}

impl PartialEq for ToastAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && Rc::ptr_eq(&self.run, &other.run)
    }
}

#[derive(Clone, PartialEq)]
pub struct Toast {
    pub id: ToastId,
    pub message: String,
    pub kind: ToastKind,
    /// A plugin's id or `core`, shown for attribution.
    pub source: String,
    pub action: Option<ToastAction>,
}

/// A toast before it has an id.
#[derive(Clone)]
pub struct NewToast {
    pub message: String,
    pub kind: ToastKind,
    pub source: String,
    pub action: Option<ToastAction>,
}

impl NewToast {
    /// From the app itself, without a button.
    pub fn new(kind: ToastKind, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind,
            source: "core".to_owned(),
            action: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomNotice {
    pub percent: u32,
    /// A new one each time, so that the same level shown again restarts its timer.
    pub id: u64,
}

/// A jump to a message asked for from outside the chat column.
#[derive(Clone, PartialEq, Eq)]
pub struct Reveal {
    pub chat: ConversationId,
    pub message: MessageId,
}

#[allow(clippy::struct_excessive_bools, reason = "each is on or off by itself")]
pub struct Ui {
    place: Place,
    /// The chat last open in each place, so that switching places feels like switching servers.
    open: HashMap<Place, ConversationId>,
    chats: HashMap<ConversationId, PerChat>,
    member_list_open: bool,
    modal: Option<Modal>,
    editing: Option<Editing>,
    window_focused: bool,
    /// Overlays over the chat besides a full-screen modal.
    covers: u32,
    reveal: Option<Reveal>,
    toasts: Vec<Toast>,
    archive_open_in: Option<Place>,
    signing_out: bool,
    relinking: bool,
    themes_open: bool,
    zoom_notice: Option<ZoomNotice>,
    // Never reset: an edit started after one that closed must not look like it.
    edit_sessions: u64,
    zoom_notices: u64,
    toast_ids: u64,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            place: Place::Home,
            open: HashMap::new(),
            chats: HashMap::new(),
            member_list_open: true,
            modal: None,
            editing: None,
            window_focused: true,
            covers: 0,
            reveal: None,
            toasts: Vec::new(),
            archive_open_in: None,
            signing_out: false,
            relinking: false,
            themes_open: false,
            zoom_notice: None,
            edit_sessions: 0,
            zoom_notices: 0,
            toast_ids: 0,
        }
    }
}

macro_rules! quiet_debug {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

quiet_debug!(
    GroupDialog,
    MessageDialog,
    Modal,
    Editing,
    ScrollAnchor,
    Reply,
    ToastAction,
    Toast,
    NewToast,
    Reveal,
    Ui
);

/// An overlay over the chat, for as long as it is held. Drop it outside any borrow of the store.
#[must_use = "the chat is covered only while this is held"]
pub struct ChatCover(Store<Ui>);

impl ChatCover {
    pub fn new(ui: &Store<Ui>) -> Self {
        ui.update(|ui| ui.covers += 1);
        Self(ui.clone())
    }
}

impl Drop for ChatCover {
    fn drop(&mut self) {
        self.0.update(|ui| ui.covers = ui.covers.saturating_sub(1));
    }
}

impl fmt::Debug for ChatCover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatCover")
    }
}

impl Ui {
    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn open_in(&self, place: &Place) -> Option<&ConversationId> {
        self.open.get(place)
    }

    /// It is the chat left open in some place, on screen or not.
    pub fn is_open_anywhere(&self, chat: &ConversationId) -> bool {
        self.open.values().any(|open| open == chat)
    }

    /// The chat on screen.
    pub fn selected(&self) -> Option<&ConversationId> {
        self.open_in(&self.place)
    }

    pub fn member_list_open(&self) -> bool {
        self.member_list_open
    }

    pub fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    pub fn editing(&self) -> Option<&Editing> {
        self.editing.as_ref()
    }

    pub fn reveal(&self) -> Option<&Reveal> {
        self.reveal.as_ref()
    }

    pub fn toasts(&self) -> &[Toast] {
        &self.toasts
    }

    pub fn archive_open_in(&self) -> Option<&Place> {
        self.archive_open_in.as_ref()
    }

    pub fn signing_out(&self) -> bool {
        self.signing_out
    }

    pub fn relinking(&self) -> bool {
        self.relinking
    }

    pub fn themes_open(&self) -> bool {
        self.themes_open
    }

    pub fn zoom_notice(&self) -> Option<ZoomNotice> {
        self.zoom_notice
    }

    pub fn reply(&self, chat: &ConversationId) -> Option<&Reply> {
        self.chats.get(chat)?.reply.as_ref()
    }

    pub fn parked_edit(&self, chat: &ConversationId) -> Option<&Editing> {
        self.chats.get(chat)?.parked_edit.as_ref()
    }

    /// The drafts parked for messages of `chat`.
    pub fn parked_drafts(&self, chat: &ConversationId) -> impl Iterator<Item = &Editing> {
        self.chats
            .get(chat)
            .into_iter()
            .flat_map(|c| c.parked_drafts.values())
    }

    pub fn scroll_anchor(&self, chat: &ConversationId) -> Option<&ScrollAnchor> {
        self.chats.get(chat)?.anchor.as_ref()
    }

    pub fn unread_marker(&self, chat: &ConversationId) -> Option<Seq> {
        self.chats.get(chat)?.unread_marker
    }

    pub fn scrolled_up(&self, chat: &ConversationId) -> bool {
        self.chats.get(chat).is_some_and(|c| c.scrolled_up)
    }

    pub fn chat_covered(&self) -> bool {
        self.covers > 0 || self.modal.as_ref().is_some_and(Modal::is_full_screen)
    }

    /// Whether the user is looking at this chat: the window has focus, the chat is the open one,
    /// nothing covers it, and its newest messages are on screen. Notifications, read receipts and
    /// reading on arrival all ask this.
    pub fn viewing(&self, chat: &ConversationId) -> bool {
        self.window_focused
            && !self.chat_covered()
            && self.selected() == Some(chat)
            && !self.scrolled_up(chat)
    }

    fn chat_mut(&mut self, chat: &ConversationId) -> &mut PerChat {
        self.chats.entry(chat.clone()).or_default()
    }

    fn next_session(&mut self) -> EditSession {
        self.edit_sessions += 1;
        EditSession(self.edit_sessions)
    }

    pub fn set_themes_open(&mut self, open: bool) {
        self.themes_open = open;
    }

    pub fn show_zoom_notice(&mut self, percent: u32) {
        self.zoom_notices += 1;
        self.zoom_notice = Some(ZoomNotice {
            percent,
            id: self.zoom_notices,
        });
    }

    pub fn hide_zoom_notice(&mut self) {
        self.zoom_notice = None;
    }

    pub fn select_place(&mut self, place: Place) {
        self.place = place;
    }

    /// Opens the chat, in `place` or where the user is.
    pub fn select_conversation(&mut self, chat: &ConversationId, place: Option<Place>) {
        // An edit with typed text waits for its chat; the chat being opened gets its own back.
        let back = self.chats.get_mut(chat).and_then(|c| c.parked_edit.take());
        if self.editing.as_ref().is_none_or(|e| e.chat != *chat) {
            if let Some(leaving) = self.editing.take().filter(|e| e.draft.is_some()) {
                let chat = leaving.chat.clone();
                self.chat_mut(&chat).parked_edit = Some(leaving);
            }
            self.editing = back.map(|back| Editing {
                session: self.next_session(),
                ..back
            });
        }
        if let Some(place) = place {
            self.place = place;
        }
        self.open.insert(self.place.clone(), chat.clone());
    }

    /// Makes `place` show the chat as its open one, without going there.
    pub fn remember_conversation(&mut self, chat: &ConversationId, place: Place) {
        self.open.insert(place, chat.clone());
    }

    /// Closes the chat that is open in the place on show.
    pub fn close_conversation(&mut self) {
        self.open.remove(&self.place);
    }

    /// The chat is gone for good: no place has it open, and everything held for it goes.
    pub fn forget_conversation(&mut self, chat: &ConversationId) {
        self.chats.remove(chat);
        self.open.retain(|_, open| open != chat);
        if self.editing.as_ref().is_some_and(|e| e.chat == *chat) {
            self.editing = None;
        }
        if self.reveal.as_ref().is_some_and(|r| r.chat == *chat) {
            self.reveal = None;
        }
    }

    pub fn toggle_member_list(&mut self) {
        self.member_list_open = !self.member_list_open;
    }

    pub fn set_member_list_open(&mut self, open: bool) {
        self.member_list_open = open;
    }

    pub fn open_modal(&mut self, modal: Modal) {
        self.modal = Some(modal);
    }

    pub fn close_modal(&mut self) {
        self.modal = None;
    }

    /// Opens the chat and asks its list to scroll to the message.
    pub fn request_reveal(&mut self, reveal: Reveal, place: Option<Place>) {
        self.select_conversation(&reveal.chat, place);
        self.reveal = Some(reveal);
    }

    pub fn clear_reveal(&mut self) {
        self.reveal = None;
    }

    /// `source` is kept only if it is the message replied to.
    pub fn set_reply(
        &mut self,
        chat: &ConversationId,
        to: Option<MessageId>,
        source: Option<Rc<Message>>,
    ) {
        self.chat_mut(chat).reply = to.map(|to| Reply {
            source: source.filter(|m| m.id == to),
            to,
        });
    }

    /// Opens the editor on a message. What was typed into it before comes back, and what was
    /// typed into another message's editor is kept for when that one is edited again.
    pub fn start_edit(&mut self, chat: &ConversationId, message: &MessageId) {
        let session = self.next_session();
        if let Some(open) = &mut self.editing
            && open.chat == *chat
            && open.message == *message
        {
            open.session = session;
            return;
        }
        let back = self
            .chats
            .get_mut(chat)
            .and_then(|c| c.parked_drafts.remove(message));
        self.close_edit_keeping_draft();
        self.editing = Some(match back {
            Some(back) => Editing { session, ..back },
            None => Editing {
                chat: chat.clone(),
                message: message.clone(),
                draft: None,
                mentions: None,
                dismissed_preview: None,
                session,
            },
        });
    }

    /// Closes the editor and drops what was typed: it was saved, or cancelled.
    pub fn stop_edit(&mut self) {
        self.editing = None;
    }

    /// Closes the editor, keeping what was typed for when that message is edited again.
    pub fn close_edit_keeping_draft(&mut self) {
        if let Some(open) = self.editing.take().filter(|e| e.draft.is_some()) {
            let (chat, message) = (open.chat.clone(), open.message.clone());
            self.chat_mut(&chat).parked_drafts.insert(message, open);
        }
    }

    pub fn set_edit_draft(&mut self, draft: String) {
        if let Some(editing) = &mut self.editing {
            editing.draft = Some(draft);
        }
    }

    pub fn set_edit_mentions(&mut self, mentions: Vec<DraftMention>) {
        if let Some(editing) = &mut self.editing {
            editing.mentions = Some(mentions);
        }
    }

    pub fn dismiss_edit_preview(&mut self, url: String) {
        if let Some(editing) = &mut self.editing {
            editing.dismissed_preview = Some(url);
        }
    }

    pub fn set_scroll_anchor(&mut self, chat: &ConversationId, anchor: Option<ScrollAnchor>) {
        self.chat_mut(chat).anchor = anchor;
    }

    pub fn window_focused(&self) -> bool {
        self.window_focused
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    pub fn set_unread_marker(&mut self, chat: &ConversationId, seq: Option<Seq>) {
        self.chat_mut(chat).unread_marker = seq;
    }

    pub fn set_scrolled_up(&mut self, chat: &ConversationId, scrolled_up: bool) {
        self.chat_mut(chat).scrolled_up = scrolled_up;
    }

    pub fn set_signing_out(&mut self, signing_out: bool) {
        self.signing_out = signing_out;
    }

    pub fn set_relinking(&mut self, relinking: bool) {
        self.relinking = relinking;
    }

    pub fn set_archive_open_in(&mut self, place: Option<Place>) {
        self.archive_open_in = place;
    }

    /// A space is gone: forget the chat that was open there and its archive view.
    pub fn forget_space(&mut self, space: &SpaceId) {
        let place = Place::Space(space.clone());
        self.open.remove(&place);
        if self.archive_open_in.as_ref() == Some(&place) {
            self.archive_open_in = None;
        }
    }

    pub fn push_toast(&mut self, toast: NewToast) -> ToastId {
        self.toast_ids += 1;
        let id = ToastId(self.toast_ids);
        self.toasts.push(Toast {
            id,
            message: toast.message,
            kind: toast.kind,
            source: toast.source,
            action: toast.action,
        });
        let excess = self.toasts.len().saturating_sub(MAX_TOASTS);
        self.toasts.drain(..excess);
        id
    }

    pub fn dismiss_toast(&mut self, id: ToastId) {
        self.toasts.retain(|t| t.id != id);
    }
}
