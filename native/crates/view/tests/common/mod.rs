//! The changes the oracle's made-up runs are made of (`native/oracle/sidebar-play.ts`).
#![allow(dead_code, reason = "each test uses its part")]

pub mod app;
pub mod cassette;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::Store;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_core::stores::spaces::{SpacePatch, Spaces};
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId, Message};

pub const NOW: Millis = 1000;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    Chats {
        chats: Vec<Conversation>,
    },
    Remove {
        chat: ConversationId,
    },
    Bump {
        chat: ConversationId,
        at: Millis,
    },
    Unread {
        chat: ConversationId,
        count: u32,
        mentions: u32,
    },
    Latest {
        message: Box<Message>,
    },
    Pinned {
        chat: ConversationId,
        on: bool,
    },
    Archived {
        chat: ConversationId,
        on: bool,
    },
    Unarchive {
        chat: ConversationId,
    },
    Marked {
        chat: ConversationId,
        on: bool,
    },
    Mute {
        chat: ConversationId,
        on: bool,
    },
    Timed {
        chat: ConversationId,
        until: Millis,
    },
    Accept {
        chat: ConversationId,
    },
    Contacts {
        contacts: Vec<Contact>,
    },
    Typing {
        chat: ConversationId,
        who: ContactId,
        on: bool,
    },
    Select {
        chat: ConversationId,
    },
    Place {
        space: String,
    },
    CatchingUp {
        on: bool,
    },
    Released {
        chat: ConversationId,
    },
    Synced,
    Link {
        link: ConnectionStatus,
    },
    Import {
        on: bool,
        percent: u8,
    },
    SpaceMuted {
        space: String,
        on: bool,
    },
}

pub fn apply(stores: &Stores, spaces: &Store<Spaces>, op: Op) {
    let Stores {
        conversations,
        local,
        session,
        ui,
        ..
    } = stores;
    match op {
        Op::Chats { chats } => conversations.update(|c| c.upsert_many(chats)),
        Op::Remove { chat } => conversations.update(|c| c.remove_many(&[chat])),
        Op::Bump { chat, at } => conversations.update(|c| c.bump_activity(&chat, at)),
        Op::Unread {
            chat,
            count,
            mentions,
        } => {
            conversations.update(|c| c.set_unread(&chat, Unread { count, mentions }));
        }
        Op::Latest { message } => conversations.update(|c| c.note_latest(Rc::new(*message))),
        Op::Pinned { chat, on } => local.update(|l| l.set_pinned(&chat, on)),
        Op::Archived { chat, on } => local.update(|l| l.set_archived(&chat, on)),
        Op::Unarchive { chat } => local.update(|l| l.unarchive(&chat)),
        Op::Marked { chat, on } => local.update(|l| l.set_marked_unread(&chat, on)),
        Op::Mute { chat, on } => {
            let muted = if on {
                MuteState::Forever
            } else {
                MuteState::Unmuted
            };
            local.update(|l| l.set_muted(&chat, muted));
        }
        Op::Timed { chat, until } => {
            local.update(|l| l.set_muted(&chat, MuteState::Until(until)));
        }
        Op::Accept { chat } => local.update(|l| l.mark_accepted(&chat, 1)),
        Op::Contacts { contacts } => stores.contacts.update(|c| c.upsert_many(contacts)),
        Op::Typing { chat, who, on } => stores.typing.update(|t| t.set(&chat, &who, on, NOW)),
        Op::Select { chat } => ui.update(|ui| ui.select_conversation(&chat, None)),
        Op::Place { space } => ui.update(|ui| ui.select_place(place(&space))),
        Op::CatchingUp { on } => session.update(|s| s.set_catching_up(on)),
        Op::Released { chat } => session.update(|s| s.release_held([chat])),
        Op::Synced => session.update(Session::mark_synced),
        Op::Link { link } => session.update(|s| s.set_link(link)),
        Op::Import { on, percent } => {
            let import = HistoryImport::Importing {
                percent,
                imported: 0,
            };
            let import = if on { import } else { HistoryImport::Idle };
            session.update(|s| s.history_import = import);
        }
        Op::SpaceMuted { space, on } => {
            let patch = SpacePatch {
                muted: Some(on),
                ..SpacePatch::default()
            };
            spaces.update(|s| s.update_space(&space.into(), &patch));
        }
    }
}

/// Who the user is in every run.
pub fn me() -> Contact {
    Contact {
        id: "me".into(),
        name: "Sam Park".to_owned(),
        color: "var(--snowdrop-avatar-3)".to_owned(),
        ..Contact::default()
    }
}

fn place(space: &str) -> Place {
    match space {
        "home" => Place::Home,
        id => Place::Space(id.into()),
    }
}

pub fn place_name(place: &Place) -> &str {
    match place {
        Place::Home => "home",
        Place::Space(id) => id.as_str(),
    }
}
