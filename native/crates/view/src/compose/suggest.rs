//! What is offered for what is typed at the caret: people in the chat, emoji and commands.

use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::custom_emoji::{CustomEmoji, EmojiBody};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::fuzzy::fuzzy_filter;
use snowdrop_domain::text::is_space;
use snowdrop_domain::{ContactId, ConversationId};

use super::names;
use super::trigger::{self, Kind};
use crate::face::Face;
use crate::look::Look;

/// The most that is offered at once.
const MOST: usize = 8;

#[derive(Clone, PartialEq, Eq)]
pub enum Suggestion {
    Person {
        who: ContactId,
        face: Face,
        name: String,
        /// What they call themselves, if the user calls them something else.
        calls_themselves: Option<String>,
        /// How the text names them, with the "@".
        label: String,
    },
    Emoji {
        emoji: &'static str,
        name: &'static str,
    },
    /// One of the user's own: a picture, as a `data:` URI.
    Picture { name: String, url: Rc<str> },
    /// One of the user's own that is text.
    Text { name: String, text: Rc<str> },
    /// Of a plugin, such as "/shrug".
    Command {
        name: &'static str,
        usage: &'static str,
        description: &'static str,
        /// The name of the plugin.
        from: &'static str,
    },
}

/// Quiet about who.
impl fmt::Debug for Suggestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Person { .. } => "Person",
            Self::Emoji { .. } => "Emoji",
            Self::Picture { .. } => "Picture",
            Self::Text { .. } => "Text",
            Self::Command { .. } => "Command",
        })
    }
}

impl Suggestion {
    /// What goes into the text. After an emoji the user types their own space.
    pub fn text(&self) -> String {
        match self {
            Self::Person { label, .. } => format!("{label} "),
            Self::Emoji { emoji, .. } => (*emoji).to_owned(),
            Self::Picture { name, .. } => format!(":{name}:"),
            Self::Text { text, .. } => text.to_string(),
            Self::Command { name, .. } => format!("/{name} "),
        }
    }
}

/// The suggestions on show.
#[derive(Clone, PartialEq, Eq)]
pub struct Offered {
    pub kind: Kind,
    pub query: String,
    pub items: Vec<Suggestion>,
    /// The one that Enter takes.
    pub active: usize,
    /// What of the text they are for, in bytes.
    pub place: Range<usize>,
}

impl fmt::Debug for Offered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Offered")
            .field("items", &self.items.len())
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

impl Offered {
    /// "Members", or "Emoji matching".
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Mention => "Members",
            Kind::Emoji => "Emoji matching",
            Kind::Command => "Commands",
        }
    }
}

/// Keeps what is offered in step with the text and the caret.
#[derive(Debug, Default)]
pub struct Suggestions {
    offered: Option<Offered>,
    /// Where what is typed starts that the user wants nothing offered for. It holds until
    /// something else is typed.
    dismissed: Option<usize>,
}

impl Suggestions {
    pub fn offered(&self) -> Option<&Offered> {
        self.offered.as_ref()
    }

    /// `caret` is a byte of the text, or `None` when it is not being typed in.
    pub fn follow(
        &mut self,
        app: &Snowdrop,
        chat: &ConversationId,
        order: &TitleOrder,
        text: &str,
        caret: Option<usize>,
        has_commands: bool,
    ) {
        let before = self.offered.take();
        let Some(caret) = caret else { return };
        let Some(trigger) = trigger::find(&text[..caret], has_commands) else {
            self.dismissed = None;
            return;
        };
        if self.dismissed == Some(trigger.start) {
            return;
        }
        let items = match trigger.kind {
            Kind::Mention => people(app, chat, order, trigger.query),
            Kind::Emoji => emoji(app, order, trigger.query),
            Kind::Command => commands(app, trigger.query),
        };
        if items.is_empty() {
            return;
        }
        let end = match trigger.kind {
            // What was written after the name stays.
            Kind::Command => text
                .char_indices()
                .find(|(_, c)| is_space(*c))
                .map_or(text.len(), |(at, c)| at + c.len_utf8()),
            Kind::Mention | Kind::Emoji => caret,
        };
        // The arrows chose one of these, unless what is looked for is another by now.
        let same = before.filter(|before| {
            before.kind == trigger.kind
                && before.query == trigger.query
                && before.place.start == trigger.start
        });
        self.offered = Some(Offered {
            kind: trigger.kind,
            query: trigger.query.to_owned(),
            active: same.map_or(0, |same| same.active.min(items.len() - 1)),
            items,
            place: trigger.start..end,
        });
    }

    pub fn go(&mut self, down: bool) {
        if let Some(offered) = &mut self.offered {
            let count = offered.items.len();
            let step = if down { 1 } else { count - 1 };
            offered.active = (offered.active + step) % count;
        }
    }

    pub fn point_at(&mut self, item: usize) {
        if let Some(offered) = self.offered.as_mut().filter(|o| item < o.items.len()) {
            offered.active = item;
        }
    }

    pub fn dismiss(&mut self) {
        self.dismissed = self.offered.take().map(|offered| offered.place.start);
    }
}

fn people(
    app: &Snowdrop,
    chat: &ConversationId,
    order: &TitleOrder,
    query: &str,
) -> Vec<Suggestion> {
    let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
    let (contacts, me) = (&look.contacts, look.session.self_id());
    let members = look
        .conversations
        .get(chat)
        .map(|chat| chat.member_ids.iter());
    let others = members.into_iter().flatten();
    let others = others.filter(|who| Some(*who) != me);
    let mut people: Vec<&Contact> = others
        .filter_map(|who| contacts.get(who).map(AsRef::as_ref))
        .collect();
    let found: Vec<&Contact> = if query.is_empty() {
        people.sort_by(|a, b| order.compare(&a.name, &b.name));
        people.iter().copied().take(MOST).collect()
    } else {
        let found = fuzzy_filter(query, &people, |person| person.name.as_str());
        found.into_iter().take(MOST).map(|(who, _)| *who).collect()
    };
    let shares_name = |who: &Contact| people.iter().filter(|p| p.name == who.name).count() > 1;
    found
        .into_iter()
        .map(|who| Suggestion::Person {
            who: who.id.clone(),
            face: Face::of_person(&look, who, Some(chat)),
            name: who.name.clone(),
            calls_themselves: calls_themselves(who).map(str::to_owned),
            label: if shares_name(who) {
                format!("@{} ({})", who.name, told_apart_by(who))
            } else {
                format!("@{}", who.name)
            },
        })
        .collect()
}

fn calls_themselves(who: &Contact) -> Option<&str> {
    let name = who.profile_name.as_deref();
    name.filter(|name| !name.is_empty() && *name != who.name)
}

/// What to tell someone by from another of the same name.
fn told_apart_by(who: &Contact) -> &str {
    calls_themselves(who).unwrap_or_else(|| {
        let id = who.number.as_deref().unwrap_or(who.id.as_ref());
        let last = id.char_indices().rev().nth(3).map_or(0, |(at, _)| at);
        &id[last..]
    })
}

fn commands(app: &Snowdrop, query: &str) -> Vec<Suggestion> {
    let query = query.to_ascii_lowercase();
    let mut all = app.plugins.slots.slash.all();
    all.retain(|command| command.name.starts_with(&query));
    all.sort_by_key(|command| command.name);
    let shown = all.iter().take(MOST).map(|command| Suggestion::Command {
        name: command.name,
        usage: command.usage,
        description: command.description,
        from: command.from,
    });
    shown.collect()
}

/// The user's own come first.
fn emoji(app: &Snowdrop, order: &TitleOrder, query: &str) -> Vec<Suggestion> {
    let query = query.to_lowercase();
    let local = app.stores.local.get();
    let own = local.custom_emoji().iter();
    let mut own: Vec<&CustomEmoji> = own.filter(|own| own.name().contains(&query)).collect();
    own.sort_by(|a, b| {
        let begins = |own: &CustomEmoji| own.name().starts_with(&query);
        let first = begins(b).cmp(&begins(a));
        first.then_with(|| order.compare(a.name(), b.name()))
    });
    let own = own.into_iter().map(|own| match own.body() {
        EmojiBody::Image(url) => Suggestion::Picture {
            name: own.name().to_owned(),
            url: Rc::clone(url),
        },
        EmojiBody::Text(text) => Suggestion::Text {
            name: own.name().to_owned(),
            text: Rc::clone(text),
        },
    });
    let known = names::search(&query, MOST).into_iter();
    let known = known.map(|(emoji, name)| Suggestion::Emoji { emoji, name });
    own.chain(known).take(MOST).collect()
}
