//! What plugins add to. The rest of the app reads it without knowing them.

use std::fmt;
use std::rc::Rc;

use snowdrop_core::commands::key_layer::KeyLayers;
use snowdrop_core::list::List;
use snowdrop_core::services::send::{DraftPipeline, OutgoingDraft};
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::{Message, MessageKind};
use snowdrop_domain::text::{is_space, trim};

/// What a command such as "/shrug" makes of what follows it.
#[derive(Clone, PartialEq, Eq)]
pub enum Said {
    /// This is sent instead, and read as Markdown whatever the user has set.
    Send(String),
    Wrong(&'static str),
}

/// Quiet about what the user writes.
impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Send(_) => "Send",
            Self::Wrong(_) => "Wrong",
        })
    }
}

pub struct Slash {
    /// Without the "/", in lower case.
    pub name: &'static str,
    pub description: &'static str,
    /// What follows it, for the suggestions.
    pub usage: &'static str,
    /// The name of the plugin it is from.
    pub from: &'static str,
    pub run: Box<dyn Fn(&str) -> Said>,
}

impl fmt::Debug for Slash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Slash").field(&self.name).finish()
    }
}

/// "/me waves" is the command "me" with "waves".
pub fn parse_slash(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start_matches(is_space).strip_prefix('/')?;
    let end = text.find(is_space).unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let is_name = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(fits);
    is_name.then(|| (name.to_ascii_lowercase(), trim(rest)))
}

/// Beside the name of who wrote a message.
#[derive(Clone, PartialEq, Eq)]
pub enum Badge {
    /// How long ago that was, instead of the time or along with it.
    Ago { replaces_time: bool },
    /// What the user noted about them.
    Note {
        text: String,
        whole: String,
        is_pill: bool,
    },
    /// The word the user wants to be told of.
    Keyword(String),
}

/// Quiet about what the user wrote.
impl fmt::Debug for Badge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ago { .. } => "Ago",
            Self::Note { .. } => "Note",
            Self::Keyword(_) => "Keyword",
        })
    }
}

/// Something else that can be done with a message that has text.
pub struct Tool {
    pub kind: ToolKind,
    /// It is a button in the bar over the message, too.
    pub in_bar: Box<dyn Fn() -> bool>,
    pub in_menu: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    CopyMarkdown,
    CountWords,
}

impl fmt::Debug for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tool").field(&self.kind).finish()
    }
}

use crate::builtin::vim_mode::VimMode;

type Badges = Box<dyn Fn(&Message) -> Option<Badge>>;
type Transform = Box<dyn Fn(OutgoingDraft) -> OutgoingDraft>;
type Booster = Box<dyn Fn(&Message) -> Option<String>>;

/// Cheap to clone: the clones share what is in them.
#[derive(Clone, Default)]
pub struct Slots {
    /// Done to each message on its way out, in the order added.
    pub transforms: List<Transform>,
    /// Why a message is important, as a mention is.
    pub boosters: List<Booster>,
    pub slash: List<Slash>,
    pub badges: List<Badges>,
    pub tools: List<Tool>,
    /// See keys before anything else does.
    pub keys: KeyLayers,
    /// One while Vim mode is on.
    pub vim: List<VimMode>,
}

impl fmt::Debug for Slots {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Slots").finish_non_exhaustive()
    }
}

impl Slots {
    pub fn boost(&self, message: &Message) -> Option<String> {
        self.boosters.all().iter().find_map(|why| why(message))
    }

    /// What is beside the name in this message.
    pub fn badges_of(&self, message: &Message) -> Vec<Badge> {
        let all = self.badges.all();
        all.iter().filter_map(|badge| badge(message)).collect()
    }

    /// What can be done with this message: nothing with one that says nothing.
    pub fn tools_for(&self, message: &Message) -> Vec<Rc<Tool>> {
        let is_said = !message.deleted && message.kind == MessageKind::Normal;
        if is_said && !trim(&message.body).is_empty() {
            self.tools.all()
        } else {
            Vec::new()
        }
    }

    pub fn find_slash(&self, name: &str) -> Option<Rc<Slash>> {
        let all = self.slash.all();
        all.into_iter().find(|command| command.name == name)
    }
}

impl DraftPipeline for Slots {
    fn transform(&self, draft: OutgoingDraft) -> OutgoingDraft {
        let chat = draft.chat.clone();
        let transforms = self.transforms.all();
        let draft = transforms.iter().fold(draft, |draft, change| change(draft));
        // Wherever a plugin would send it, it goes where the user wrote it.
        OutgoingDraft { chat, ..draft }
    }

    fn allows_typing(&self, _: &ConversationId) -> bool {
        true
    }
}
