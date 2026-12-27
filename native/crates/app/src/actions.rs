//! What the user does to their chats and spaces from a menu or a button.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::Store;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::local::Local;
use snowdrop_core::stores::spaces::{
    CategoryId, FolderId, RailEntry, Space, SpaceId, SpacePatch, SpacesData,
};
use snowdrop_core::stores::ui::{Modal, NewToast, Place, ToastAction, ToastId, ToastKind, Ui};
use snowdrop_core::stores::views::unread_conversations;
use snowdrop_domain::conversation::MuteState;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use crate::Snowdrop;
use crate::commands::mark_read_now;
use crate::failures::of_sending;
use crate::messages::OnMessage;

#[derive(Clone, PartialEq)]
pub enum Action {
    MarkRead(ConversationId),
    MarkUnread(ConversationId),
    /// Without a time until it is undone.
    Mute(ConversationId, Option<Duration>),
    Unmute(ConversationId),
    Pin(ConversationId),
    Unpin(ConversationId),
    Archive(ConversationId),
    Unarchive(ConversationId),
    /// Files the chat in a space.
    File(ConversationId, SpaceId),
    /// Takes the chat out of its space.
    Unfile(ConversationId),
    /// To the end of a category of its space.
    MoveToCategory(ConversationId, CategoryId),
    /// Seconds until messages disappear, for everyone in the chat; 0 is never.
    SetTimer(ConversationId, u32),

    MarkSpacesRead(Vec<SpaceId>),
    MuteSpace(SpaceId, bool),
    /// From one place on the rail to another.
    MoveOnRail(usize, usize),
    /// Puts `space` in the folder of `with`, or in a new one with it.
    PutTogether {
        space: SpaceId,
        with: SpaceId,
    },
    LeaveFolder(SpaceId),
    ToggleFolder(FolderId),
    DissolveFolder(FolderId),
    MoveCategory(SpaceId, CategoryId, usize),
    RemoveCategory(SpaceId, CategoryId),

    /// Sends the failed message of this nonce once more.
    Retry(String),
    /// Drops the failed message of this nonce.
    Discard(ConversationId, String),

    Message(ConversationId, MessageId, OnMessage),

    /// Opens the chat with someone, which may begin now.
    OpenChatWith(ContactId),

    Open(Modal),
}

impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Action").finish_non_exhaustive()
    }
}

/// The chats archived while one toast says so, for its Undo.
pub(crate) struct Archived {
    toast: ToastId,
    chats: Rc<[WasPinned]>,
}

#[derive(Clone)]
struct WasPinned {
    chat: ConversationId,
    pinned: bool,
}

impl Snowdrop {
    pub fn act(&self, action: Action) {
        let (local, spaces) = (&self.stores.local, &self.spaces);
        match action {
            Action::MarkRead(chat) => self.mark_read(vec![chat]),
            Action::MarkUnread(chat) => {
                local.update(|l| l.set_marked_unread(&chat, true));
                self.tell(ToastKind::Info, "Conversation marked as unread");
            }
            Action::Mute(chat, time) => {
                let muted = time.map_or(MuteState::Forever, |time| {
                    let time = Millis::try_from(time.as_millis()).unwrap_or(Millis::MAX);
                    MuteState::Until(self.app.runtime.now().saturating_add(time))
                });
                local.update(|l| l.set_muted(&chat, muted));
            }
            Action::Unmute(chat) => local.update(|l| l.set_muted(&chat, MuteState::Unmuted)),
            Action::Pin(chat) => local.update(|l| l.set_pinned(&chat, true)),
            Action::Unpin(chat) => local.update(|l| l.set_pinned(&chat, false)),
            Action::Archive(chat) => self.archive(chat),
            Action::Unarchive(chat) => local.update(|l| l.set_archived(&chat, false)),
            Action::File(chat, space) => spaces.update(|s| s.assign(&chat, &space, None)),
            Action::Unfile(chat) => spaces.update(|s| s.unassign(&chat)),
            Action::MoveToCategory(chat, category) => self.move_to_category(&chat, &category),
            Action::SetTimer(chat, seconds) => self.set_timer(&chat, seconds),

            Action::MarkSpacesRead(ids) => {
                let chats = ids.iter().flat_map(|id| self.unread_in(id, true));
                self.mark_read(chats.collect());
            }
            Action::MuteSpace(id, muted) => {
                let patch = SpacePatch {
                    muted: Some(muted),
                    ..SpacePatch::default()
                };
                spaces.update(|s| s.update_space(&id, &patch));
            }
            Action::MoveOnRail(from, to) => spaces.update(|s| s.move_rail_entry(from, to)),
            Action::PutTogether { space, with } => {
                spaces.update(|s| s.create_folder(&with, &space, None));
            }
            Action::LeaveFolder(space) => spaces.update(|s| s.remove_from_folder(&space)),
            Action::ToggleFolder(folder) => spaces.update(|s| s.toggle_folder(&folder)),
            Action::DissolveFolder(folder) => self.dissolve(&folder),
            Action::MoveCategory(space, category, to) => {
                spaces.update(|s| s.move_category(&space, &category, to));
            }
            Action::RemoveCategory(space, category) => self.remove_category(&space, &category),

            Action::Retry(nonce) => self.retry(&nonce),
            Action::Discard(chat, nonce) => self.discard(&chat, &nonce),

            Action::Message(chat, id, what) => self.on_message(&chat, &id, what),

            Action::OpenChatWith(who) => {
                if let Some(chat) = self.chat_with(&who) {
                    let ui = &self.stores.ui;
                    ui.update(|ui| ui.select_conversation(&chat, Some(Place::Home)));
                }
            }

            Action::Open(modal) => self.stores.ui.update(|ui| ui.open_modal(modal)),
        }
    }

    /// The chats of a space that have something unread.
    pub fn unread_in(&self, space: &SpaceId, include_archived: bool) -> Vec<ConversationId> {
        let conversations = self.stores.conversations.get();
        let local = self.stores.local.get();
        let spaces = self.spaces.get();
        let space = spaces.data().get(space);
        let chats = space
            .into_iter()
            .flat_map(|space| &space.categories)
            .flat_map(|category| &category.chats)
            // One that is not known shows nothing.
            .filter(|chat| conversations.get(chat).is_some());
        unread_conversations(
            &conversations,
            local.conversations(),
            chats,
            include_archived,
        )
    }

    /// The keys of a command, for people.
    pub fn shortcut(&self, command: &str) -> Option<String> {
        let settings = self.stores.settings.get();
        let keys = self.commands.shortcut(command, &settings.keybinds)?;
        Some(keys.label())
    }

    /// Says something about what the user just did.
    pub fn tell(&self, kind: ToastKind, message: impl Into<String>) {
        let toast = NewToast::new(kind, message);
        self.stores.ui.update(|ui| ui.push_toast(toast));
    }

    fn mark_read(&self, chats: Vec<ConversationId>) {
        mark_read_now(&self.app.runtime, &self.stores, self.sync.reads(), chats);
    }

    /// One toast stands for every chat archived while it still shows, and its Undo brings all of
    /// them back.
    fn archive(&self, chat: ConversationId) {
        let Stores { local, ui, .. } = &self.stores;
        let pinned = local.get().conversation(&chat).is_some_and(|c| c.pinned);
        local.update(|l| l.set_archived(&chat, true));
        // Nobody wants to keep looking at a chat they put away.
        if ui.get().selected() == Some(&chat) {
            ui.update(Ui::close_conversation);
        }
        let shown = |a: &Archived| ui.get().toasts().iter().any(|t| t.id == a.toast);
        let earlier = self.archived.take().filter(shown);
        let mut chats: Vec<WasPinned> = Vec::new();
        if let Some(earlier) = earlier {
            chats.extend_from_slice(&earlier.chats);
            ui.update(|ui| ui.dismiss_toast(earlier.toast));
        }
        chats.push(WasPinned { chat, pinned });
        let what = match chats.len() {
            1 => "Conversation archived. Find it".to_owned(),
            several => format!("{several} chats archived. Find them"),
        };
        let message = format!("{what} under Archived chats at the bottom of the list.");
        let chats: Rc<[WasPinned]> = chats.into();
        let undo = undo(local.clone(), Rc::clone(&chats));
        let toast = NewToast {
            action: Some(undo),
            ..NewToast::new(ToastKind::Info, message)
        };
        let toast = ui.update(|ui| ui.push_toast(toast));
        self.archived.replace(Some(Archived { toast, chats }));
    }

    /// A chat that is there already keeps its place.
    fn move_to_category(&self, chat: &ConversationId, to: &CategoryId) {
        let there = {
            let spaces = self.spaces.get();
            let mut categories = spaces.data().all().flat_map(|space| &space.categories);
            categories.any(|c| c.id == *to && c.chats.contains(chat))
        };
        if !there {
            self.spaces.update(|s| s.move_chat(chat, to, usize::MAX));
        }
    }

    fn set_timer(&self, chat: &ConversationId, seconds: u32) {
        let now = self.stores.conversations.get();
        let now = now.get(chat).map(|chat| chat.expire_timer_sec);
        if now == Some(seconds) {
            return;
        }
        if let Some(refusal) = self.send.change_refusal(chat) {
            self.tell(ToastKind::Error, refusal.message());
            return;
        }
        let set = self.send.set_expire_timer(chat, seconds);
        let ui = self.stores.ui.clone();
        let tell = async move {
            if !set.await {
                let message =
                    "Couldn’t change disappearing messages. Check the connection and try again.";
                ui.update(|ui| ui.push_toast(NewToast::new(ToastKind::Error, message)));
            }
        };
        self.app.runtime.spawn(tell).detach();
    }

    fn retry(&self, nonce: &str) {
        let (sent, ui) = (self.send.retry(nonce), self.stores.ui.clone());
        let tell = async move {
            let Err(error) = sent.await else { return };
            let message = of_sending(&error, "Couldn't send that message");
            ui.update(|ui| ui.push_toast(NewToast::new(ToastKind::Error, message)));
        };
        self.app.runtime.spawn(tell).detach();
    }

    fn discard(&self, chat: &ConversationId, nonce: &str) {
        let discard = self.send.discard(chat, nonce);
        let run = async move {
            if let Err(error) = discard.await {
                log::error!("dropping an unsent message failed: {error}");
            }
        };
        self.app.runtime.spawn(run).detach();
    }

    fn dissolve(&self, folder: &FolderId) {
        let name = folder_name(self.spaces.get().data(), folder);
        let Some(name) = name else { return };
        self.spaces.update(|s| s.dissolve_folder(folder));
        let message = format!("“{name}” dissolved; its spaces are back on the rail");
        self.tell(ToastKind::Info, message);
    }

    fn remove_category(&self, space: &SpaceId, id: &CategoryId) {
        let (name, moved) = {
            let spaces = self.spaces.get();
            let of = |space: &Space| space.categories.iter().find(|c| c.id == *id).cloned();
            let Some(category) = spaces.data().get(space).and_then(of) else {
                return;
            };
            // Only what the list showed. One that is not known moves too, unseen.
            let known = self.stores.conversations.get();
            let shown = category.chats.iter().filter(|c| known.get(c).is_some());
            (category.name, shown.count())
        };
        if !self.spaces.update(|s| s.remove_category(space, id)) {
            return;
        }
        let to = {
            let spaces = self.spaces.get();
            let first = spaces.data().get(space).and_then(|s| s.categories.first());
            first.map(|category| category.name.clone())
        };
        let message = match to.filter(|_| moved > 0) {
            Some(to) => {
                let s = if moved == 1 { "" } else { "s" };
                format!("Deleted “{name}”; its {moved} conversation{s} moved to {to}")
            }
            None => format!("Deleted “{name}”"),
        };
        self.tell(ToastKind::Info, message);
    }
}

fn undo(local: Store<Local>, chats: Rc<[WasPinned]>) -> ToastAction {
    let run = move || {
        for WasPinned { chat, pinned } in &*chats {
            // Not one that came back by itself since.
            let archived = local.get().conversation(chat).is_some_and(|c| c.archived);
            if archived {
                local.update(|l| l.undo_archive(chat, *pinned));
            }
        }
    };
    ToastAction {
        label: "Undo".to_owned(),
        run: Rc::new(run),
    }
}

fn folder_name(spaces: &SpacesData, id: &FolderId) -> Option<String> {
    spaces.rail().iter().find_map(|entry| match entry {
        RailEntry::Folder(folder) if folder.id == *id => Some(folder.name.clone()),
        _ => None,
    })
}

pub(crate) type LastArchived = RefCell<Option<Archived>>;
