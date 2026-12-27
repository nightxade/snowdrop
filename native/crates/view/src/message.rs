//! One message in the chat.

use std::fmt;

use snowdrop_core::stores::messages::Window;
use snowdrop_core::stores::privacy::effective_privacy;
use snowdrop_core::stores::ui::EditSession;
use snowdrop_domain::attachments::describe_quoted;
use snowdrop_domain::color::initials_for;
use snowdrop_domain::ids::{ContactId, MessageId, Millis};
use snowdrop_domain::mentions::mentions_contact;
use snowdrop_domain::message::{Message, MessageKind, MessageStatus, Quote, QuotedSticker};
use snowdrop_domain::message_actions::{MessagePermissions, RetryCopy, retry_copy};
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::segments::{Spoilers, plain_text};
use snowdrop_domain::text::{Utf16Text, is_space};
use snowdrop_domain::time::{Clock, DAY, DateFormat, HOUR, MINUTE, format_clock};

use crate::body::{Body, Drawing};
use crate::face::{Face, Shape};
use crate::files::{Attached, Sticker};
use crate::look::Look;
use crate::poll::Poll;
use crate::preview::Preview;
use crate::reactions::Reacted;

/// The longest part of a quote in the name of its button, in UTF-16 units.
const QUOTE_LABEL: i64 = 80;

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, PartialEq, Eq)]
pub struct MessageRow {
    pub id: MessageId,
    pub author: ContactId,
    pub name: String,
    /// A CSS colour, for the name and the face.
    pub color: String,
    pub face: Face,
    /// It opens a group, with a face and a name; the others only continue it.
    pub opens: bool,
    pub mentions_me: bool,
    pub pending: bool,
    /// An own message that did not go out.
    pub failed: bool,
    pub clock: String,
    /// With its day, for the first of a group.
    pub time: String,
    /// In full, for a tooltip.
    pub sent: String,
    /// How far an own message came, unless the user does not want to see it.
    pub status: Option<MessageStatus>,
    /// When it will be gone, for a tooltip.
    pub disappears: Option<String>,
    pub pinned: bool,
    /// When it was edited, for a tooltip.
    pub edited: Option<String>,
    pub quote: Option<Quoted>,
    pub said: Said,
    pub preview: Option<Preview>,
    pub files: Option<Attached>,
    pub sticker: Option<Sticker>,
    /// The pack of its sticker can be looked at.
    pub opens_pack: bool,
    pub poll: Option<Poll>,
    pub problems: Problems,
    pub reactions: Vec<Reacted>,
}

/// The text of a message.
#[derive(Clone, PartialEq, Eq)]
pub enum Said {
    Nothing,
    Text(Body),
    /// It is being edited.
    Editing(EditSession),
    /// It was deleted, and this says by whom.
    Deleted(String),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Problems {
    pub unsent: Option<Unsent>,
    /// Some people a group message did not get to: how many, and who for a tooltip.
    pub undelivered: Option<(String, String)>,
}

/// A failed send, and what can be done about it. It can always be deleted.
#[derive(Clone, PartialEq, Eq)]
pub struct Unsent {
    /// What the app knows it by; one from before it had these can't be sent again.
    pub nonce: Option<String>,
    pub copy: RetryCopy,
    /// Nothing goes into a chat that was blocked or left since.
    pub can_retry: bool,
    /// Whose changed safety number is to be looked at first.
    pub review: Option<Vec<ContactId>>,
}

/// The message this one answers.
#[derive(Clone, PartialEq, Eq)]
pub struct Quoted {
    pub target: MessageId,
    pub author: ContactId,
    pub name: String,
    pub color: String,
    /// Of the small dot in place of a face.
    pub dot: String,
    pub snippet: Snippet,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Snippet {
    Text(String),
    Deleted(String),
    Sticker(Option<String>),
    File(String),
    /// There is nothing to say about it.
    Other,
}

impl MessageRow {
    pub(crate) fn of(
        look: &Look<'_>,
        dates: &DateFormat,
        window: &Window,
        message: &Message,
        may: &MessagePermissions,
        opens_pack: bool,
        opens: bool,
    ) -> Self {
        let clock = clock_of(look);
        let me = look.session.self_id();
        let own = me == Some(&message.author_id);
        let author = look.contacts.get(&message.author_id);
        let name = look.contacts.display_name(&message.author_id).to_owned();
        let color = author.map_or("var(--snowdrop-avatar-1)", |a| &a.color);
        let quote = message.quote.as_ref().filter(|_| !message.deleted);
        let pending = message.id.is_pending() && message.status == MessageStatus::Pending;
        Self {
            id: message.id.clone(),
            author: message.author_id.clone(),
            face: Face {
                initials: initials_for(&name),
                color: color.to_owned(),
                shape: Shape::Circle,
            },
            name,
            color: color.to_owned(),
            opens,
            mentions_me: !own && me.is_some_and(|me| mentions_contact(&message.ranges, me)),
            pending,
            failed: own && message.status == MessageStatus::Failed,
            clock: format_clock(message.sent_at, clock, dates.zone()),
            time: dates.message(message.sent_at, look.now, clock),
            sent: dates.full(message.sent_at, clock),
            status: status_of(look, message, own),
            disappears: opens.then(|| disappears(message, look.now)).flatten(),
            pinned: opens && message.pinned == Some(true),
            edited: message
                .edited_at
                .map(|at| format!("Edited {}", dates.full(at, clock))),
            quote: quote.map(|quote| Quoted::of(look, window, quote)),
            said: Said::of(look, message, own),
            preview: Preview::of(look, message),
            files: Attached::of(look, message, pending),
            sticker: Sticker::of(look, message),
            opens_pack,
            poll: Poll::of(look, message, may),
            problems: Problems::of(look, message),
            reactions: Reacted::all(look, message),
        }
    }

    /// What a screen reader calls the row.
    pub fn label(&self) -> String {
        let edited = if self.edited.is_some() {
            ", edited"
        } else {
            ""
        };
        format!("{}, {}{edited}", self.name, self.clock)
    }

    /// The editor takes the place of what the message says, and of all about that.
    pub(crate) fn edited_in(mut self, session: EditSession) -> Self {
        self.said = Said::Editing(session);
        self.preview = None;
        self.problems = Problems::default();
        self
    }
}

pub(crate) fn clock_of(look: &Look<'_>) -> Clock {
    if look.settings.appearance.clock24h {
        Clock::H24
    } else {
        Clock::H12
    }
}

fn status_of(look: &Look<'_>, message: &Message, own: bool) -> Option<MessageStatus> {
    let shown = effective_privacy(&look.settings.behaviour, look.session.phone_privacy);
    // A failed one says so itself, whatever the setting.
    let says =
        own && message.kind == MessageKind::Normal && message.status != MessageStatus::Failed;
    (says && shown.show_read_receipts).then_some(message.status)
}

fn disappears(message: &Message, now: Millis) -> Option<String> {
    if let Some(at) = message.expires_at {
        return Some(format!(
            "Disappears in {}",
            countdown(at.saturating_sub(now))
        ));
    }
    let after = message.expires_after_read_ms?;
    Some(format!("Disappears {} after you read it", countdown(after)))
}

fn countdown(ms: Millis) -> String {
    let nearest = |unit: Millis| (ms + unit / 2) / unit;
    if ms <= MINUTE {
        "less than a minute".to_owned()
    } else if ms < HOUR {
        // Rounded up: time is left until the last one is over.
        format!("{} minutes", (ms + MINUTE - 1) / MINUTE)
    } else if ms < DAY {
        format!("{} hours", nearest(HOUR))
    } else {
        format!("{} days", nearest(DAY))
    }
}

impl Said {
    fn of(look: &Look<'_>, message: &Message, own: bool) -> Self {
        if message.deleted {
            return Self::Deleted(deleted_text(look, message));
        }
        if message.body.is_empty() {
            return Self::Nothing;
        }
        // Nothing leads out of a request before it is accepted.
        let links =
            own || look.request_state(&message.conversation_id) == MessageRequestState::Accepted;
        Self::Text(Body::new(
            &message.body,
            &message.ranges,
            &Drawing {
                name_of: &|id| look.contacts.display_name(id).to_owned(),
                has_emoji: &|_| false,
                links,
            },
        ))
    }
}

/// What a deleted message says in its row, and in a quote of it.
fn deleted_text(look: &Look<'_>, message: &Message) -> String {
    let me = look.session.self_id();
    match &message.deleted_by {
        Some(admin) if me == Some(admin) => "This message was deleted by you (admin).".to_owned(),
        Some(admin) => {
            let name = look.contacts.display_name(admin);
            format!("This message was deleted by {name} (admin).")
        }
        None if me == Some(&message.author_id) => "You deleted this message.".to_owned(),
        None => "This message was deleted.".to_owned(),
    }
}

impl Problems {
    fn of(look: &Look<'_>, message: &Message) -> Self {
        if message.deleted {
            return Self::default();
        }
        let unsent = (message.status == MessageStatus::Failed).then(|| {
            let can_retry = look.can_send(&message.conversation_id);
            let review = message.blocked_by_identity.clone();
            Unsent {
                nonce: message.nonce.clone(),
                copy: retry_copy(message),
                can_retry,
                review: review.filter(|_| can_retry && message.nonce.is_some()),
            }
        });
        let missed = message.failed_recipients.as_deref().unwrap_or_default();
        let undelivered = (!missed.is_empty()).then(|| {
            let names: Vec<_> = missed
                .iter()
                .map(|id| look.contacts.display_name(id))
                .collect();
            let people = if missed.len() == 1 {
                "person"
            } else {
                "people"
            };
            (
                format!("Not delivered to {} {people}", missed.len()),
                format!(
                    "Couldn't deliver to {}. They may have changed devices or left Signal.",
                    names.join(", ")
                ),
            )
        });
        Self {
            unsent,
            undelivered,
        }
    }
}

impl Quoted {
    fn of(look: &Look<'_>, window: &Window, quote: &Quote) -> Self {
        let target = MessageId::new(&quote.author_id, quote.sent_at);
        // The quote keeps the text it came with; once that is deleted, it says so instead.
        let original = window.message(&target).filter(|m| m.deleted);
        let author = look.contacts.get(&quote.author_id);
        let color = |or: &str| author.map_or(or, |a| &a.color).to_owned();
        Self {
            target,
            author: quote.author_id.clone(),
            name: look.contacts.display_name(&quote.author_id).to_owned(),
            color: color("var(--snowdrop-text-strong)"),
            dot: color("var(--snowdrop-avatar-1)"),
            snippet: original.map_or_else(
                || Snippet::of(look, quote),
                |original| Snippet::Deleted(deleted_text(look, original)),
            ),
        }
    }

    /// What a screen reader calls it.
    pub fn label(&self) -> String {
        let said = match &self.snippet {
            Snippet::Text(text) | Snippet::Deleted(text) => clip(text),
            Snippet::Sticker(_) => "sticker".to_owned(),
            Snippet::File(_) | Snippet::Other => "attachment".to_owned(),
        };
        format!("Reply to {}: {said} (jump to message)", self.name)
    }
}

impl Snippet {
    fn of(look: &Look<'_>, quote: &Quote) -> Self {
        let name_of = |id: &ContactId| look.contacts.display_name(id).to_owned();
        let ranges = quote.ranges.as_deref().unwrap_or_default();
        let text = plain_text(&quote.text, ranges, &name_of, Spoilers::Mask);
        let words: Vec<_> = text.split(is_space).filter(|w| !w.is_empty()).collect();
        if !words.is_empty() {
            return Self::Text(words.join(" "));
        }
        if let Some(QuotedSticker { emoji }) = &quote.sticker {
            return Self::Sticker(emoji.clone());
        }
        let file = quote.attachments.as_ref().and_then(|files| files.first());
        file.map_or(Self::Other, |f| Self::File(describe_quoted(f).to_owned()))
    }

    pub fn words(&self) -> &str {
        match self {
            Self::Text(text) | Self::Deleted(text) | Self::File(text) => text,
            Self::Sticker(_) => "Sticker",
            Self::Other => "Click to see the original message",
        }
    }
}

fn clip(text: &str) -> String {
    let units = Utf16Text::new(text);
    if units.snap(QUOTE_LABEL) == units.len() {
        return text.to_owned();
    }
    let start = units.slice(0, units.snap(QUOTE_LABEL - 1));
    format!("{}…", start.trim_end_matches(is_space))
}

/// Quiet about who wrote what.
macro_rules! quiet {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

quiet!(MessageRow, Said, Problems, Unsent, Quoted, Snippet);
