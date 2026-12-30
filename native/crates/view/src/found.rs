//! Lists of messages from anywhere in the history: what is pinned, who mentioned the user.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::messages::{Messages, Window};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::poll::{POLL_EMOJI, poll_preview_text};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};

use crate::body::{Body, Drawing};
use crate::each_minute::EachMinute;
use crate::face::Face;
use crate::look::Look;
use crate::message::clock_of;

const MOST_PINS: usize = 50;
const MOST_MENTIONS: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// In this chat.
    Pinned(ConversationId),
    Mentions,
}

/// A message on its own, to be opened where it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    pub id: MessageId,
    pub chat: ConversationId,
    /// Which chat it is in, if that is not clear.
    pub context: Option<String>,
    /// Where that chat is opened. `None`: it is open.
    pub place: Option<Place>,
    pub name: String,
    /// A CSS colour, for the name.
    pub color: String,
    /// None if the user wants no pictures in chats.
    pub face: Option<Face>,
    pub time: String,
    pub body: Body,
}

impl fmt::Debug for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Found").finish_non_exhaustive()
    }
}

impl Found {
    /// `elsewhere`: it may be in any chat, so it says in which.
    pub(crate) fn of(
        look: &Look<'_>,
        dates: &DateFormat,
        message: &Message,
        elsewhere: bool,
    ) -> Self {
        let chat = look.conversations.get(&message.conversation_id);
        let is_group = chat.is_some_and(|chat| chat.kind == ConversationKind::Group);
        let (context, place) = if elsewhere {
            let sign = if is_group { "#" } else { "" };
            let space = look.spaces.space_of(&message.conversation_id);
            let space = space.filter(|_| is_group).map(|s| s.id.clone());
            (
                chat.map(|chat| format!("{sign}{}", chat.title)),
                Some(space.map_or(Place::Home, Place::Space)),
            )
        } else {
            (None, None)
        };
        let author = look.contacts.get(&message.author_id);
        let name = look.contacts.display_name(&message.author_id).to_owned();
        let color = |unknown: &str| author.map_or(unknown, |a| &a.color).to_owned();
        let drawing = Drawing {
            name_of: &|id| look.contacts.display_name(id).to_owned(),
            has_emoji: &|_| false,
            // The whole of it is one thing to press.
            links: false,
        };
        // A poll has no text of its own.
        let poll = message.poll.as_ref().filter(|_| message.body.is_empty());
        let body = match poll {
            Some(poll) => {
                let question = poll_preview_text(&poll.question);
                Body::new(&format!("{POLL_EMOJI} {question}"), &[], &drawing)
            }
            None => Body::new(&message.body, &message.ranges, &drawing),
        };
        Self {
            id: message.id.clone(),
            chat: message.conversation_id.clone(),
            context,
            place,
            face: Face::in_chat(look, &message.author_id, &message.conversation_id),
            name,
            color: color("var(--snowdrop-text-strong)"),
            time: dates.message(message.sent_at, look.now, clock_of(look)),
            body,
        }
    }

    /// What a screen reader says for it.
    pub fn label(&self) -> String {
        let text = self.body.pieces.iter().map(|piece| {
            if piece.look.spoiler.is_some() {
                "…"
            } else {
                piece.text.as_str()
            }
        });
        let context = self.context.iter().map(|context| format!("{context}, "));
        let text: String = text.collect();
        let context: String = context.collect();
        format!("{context}{}, {}: {text}", self.name, self.time)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    Loading,
    Failed,
    Here(Vec<Found>),
}

enum State {
    Loading,
    Failed,
    Here(Vec<Message>),
}

struct Inner {
    app: Rc<Snowdrop>,
    dates: Rc<DateFormat>,
    what: What,
    state: RefCell<State>,
    /// Only the last question is still waited for.
    asking: RefCell<Option<Task>>,
    changed: Emitter<()>,
}

/// One such list, for as long as it is open.
pub struct Results {
    inner: Rc<Inner>,
    _watching: Option<Subscription>,
    _each_minute: EachMinute,
}

impl fmt::Debug for Results {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Results").finish_non_exhaustive()
    }
}

/// What decides a list of messages of a chat: a message that comes, goes, is edited or, for the
/// pinned ones, (un)pinned, and not a receipt or a reaction.
pub(crate) fn signature(
    messages: &Messages,
    chat: &ConversationId,
    pins: bool,
) -> Vec<(MessageId, bool, u32, bool)> {
    let window = messages.window(chat);
    let messages = window.into_iter().flat_map(Window::messages);
    messages
        .map(|m| {
            let edits = m.edits.unwrap_or(0);
            (
                m.id.clone(),
                m.deleted,
                edits,
                pins && m.pinned == Some(true),
            )
        })
        .collect()
}

impl Results {
    pub fn new(app: &Rc<Snowdrop>, dates: &Rc<DateFormat>, what: What) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            dates: Rc::clone(dates),
            what,
            state: RefCell::new(State::Loading),
            asking: RefCell::default(),
            changed: Emitter::default(),
        });
        let watching = match &inner.what {
            What::Mentions => {
                inner.load();
                None
            }
            // The list follows the chat while it is open.
            What::Pinned(chat) => {
                let (of, chat) = (Rc::downgrade(&inner), chat.clone());
                let select = move |messages: &Messages| signature(messages, &chat, true);
                Some(app.stores.messages.watch(select, move |_| {
                    if let Some(inner) = of.upgrade() {
                        inner.load();
                    }
                }))
            }
        };
        let of = Rc::downgrade(&inner);
        let each_minute = EachMinute::new(&app.app().runtime, move || {
            if let Some(inner) = of.upgrade() {
                inner.changed.emit(&());
            }
        });
        Self {
            inner,
            _watching: watching,
            _each_minute: each_minute,
        }
    }

    /// The list is another now.
    pub fn changed(&self) -> &Emitter<()> {
        &self.inner.changed
    }

    pub fn listing(&self) -> Listing {
        match &*self.inner.state.borrow() {
            State::Loading => Listing::Loading,
            State::Failed => Listing::Failed,
            State::Here(messages) => {
                let app = &self.inner.app;
                let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
                let dates = &self.inner.dates;
                let elsewhere = self.inner.what == What::Mentions;
                let found = messages.iter();
                let found = found.map(|m| Found::of(&look, dates, m, elsewhere));
                Listing::Here(found.collect())
            }
        }
    }

    pub fn retry(&self) {
        self.inner.retry();
    }

    /// What reads it again, for a button of the list.
    pub fn retrier(&self) -> impl Fn() + use<> {
        let of = Rc::downgrade(&self.inner);
        move || {
            if let Some(inner) = of.upgrade() {
                inner.retry();
            }
        }
    }
}

impl Inner {
    fn retry(self: &Rc<Self>) {
        self.state.replace(State::Loading);
        self.changed.emit(&());
        self.load();
    }

    /// What is there stays until the answer comes.
    fn load(self: &Rc<Self>) {
        let app = self.app.app();
        let what = self.what.clone();
        let me = self.app.stores.session.get().self_id().cloned();
        let messages = app.archive.run(move |history| match (what, me) {
            (What::Pinned(chat), _) => history.pinned(&chat, MOST_PINS),
            (What::Mentions, Some(me)) => history.mentions(&me, None, MOST_MENTIONS),
            (What::Mentions, None) => Ok(Vec::new()),
        });
        let of = Rc::downgrade(self);
        let task = app.runtime.spawn(async move {
            let messages = messages.await;
            let Some(inner) = of.upgrade() else { return };
            let state = match messages {
                Ok(messages) => State::Here(messages),
                Err(error) => {
                    log::warn!("reading a list of messages failed: {:?}", error.kind);
                    State::Failed
                }
            };
            inner.state.replace(state);
            inner.changed.emit(&());
        });
        self.asking.replace(Some(task));
    }
}
