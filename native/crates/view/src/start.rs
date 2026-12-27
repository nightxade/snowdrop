//! What is above the oldest message that is loaded.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::ConversationKind;

use crate::face::Face;
use crate::look::Look;

/// How many placeholders stand in for what is still to come.
const FIRST_PAGE: usize = 8;
const NEXT_PAGE: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// More is to come: that many rows stand in for it.
    Loading(usize),
    /// There is nothing older.
    Intro(Intro),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Intro {
    /// None if the user wants no pictures in chats.
    pub face: Option<Face>,
    pub title: String,
    pub text: String,
    /// Only a person has a safety number.
    pub safety: Option<&'static str>,
    /// Signal hands no older messages to a computer that is linked.
    pub older: Option<&'static str>,
}

impl fmt::Debug for Intro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Intro").finish_non_exhaustive()
    }
}

impl Start {
    /// Of a chat, unless it is gone.
    pub fn of(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let messages = app.stores.messages.get();
        let window = messages.window(chat);
        match window.filter(|window| window.loaded) {
            None => return Some(Self::Loading(FIRST_PAGE)),
            Some(window) if window.has_more_before => return Some(Self::Loading(NEXT_PAGE)),
            Some(_) => {}
        }
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let chat = look.conversations.get(chat)?;
        let is_group = chat.kind == ConversationKind::Group;
        let name = look.peer(chat).map_or(&chat.title, |peer| &peer.name);
        // Kept apart from the text around it, whichever way it is written.
        let name = format!("\u{2068}{name}\u{2069}");
        let how = if is_group { "in" } else { "with" };
        Some(Self::Intro(Intro {
            face: Face::among_messages(&look).then(|| Face::of_chat(&look, chat)),
            title: chat.title.clone(),
            text: format!("This is the start of your history {how} {name} on this device."),
            safety: (!is_group).then_some(
                "Compare safety numbers in the Signal app on your phone to be sure it’s really them.",
            ),
            older: (app.app().backend.kind() == "signal-cli").then_some(
                "Messages from before you linked Snowdrop aren’t available on this computer.",
            ),
        }))
    }
}
