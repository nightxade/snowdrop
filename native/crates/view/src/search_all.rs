//! The search over all chats: groups and people by name, and the messages of the whole history
//! that have every word of what is typed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_channel::mpsc;
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use snowdrop_app::Snowdrop;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::contacts::UNKNOWN_CONTACT_NAME;
use snowdrop_core::stores::messages::Window;
use snowdrop_core::stores::session::HistoryImport;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::search_text::{displayed_text, folded_terms};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::{Progress, Search as Wanted, matches_search};

use crate::face::Face;
use crate::look::Look;
use crate::message::clock_of;
use crate::overview::Overview;
use crate::search::{PAUSE, names};
use crate::snippet::Snippet;
use crate::switcher::{Hit, Places};
use crate::until::Until;

/// The most messages and, of each kind, names that are listed.
const MOST: usize = 50;
const MOST_NAMES: usize = 5;

/// All there is to see.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Everywhere {
    pub groups: Vec<Hit>,
    pub people: Vec<Hit>,
    /// The latest first.
    pub messages: Vec<FoundMessage>,
    /// More may come.
    pub searching: bool,
    /// "3 messages found", for a screen reader.
    pub status: String,
}

/// A message, to be opened where it is.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundMessage {
    pub id: MessageId,
    pub chat: ConversationId,
    pub place: Place,
    pub face: Face,
    pub author: String,
    /// "#Walks" or "@Ana", if the chat is known.
    pub context: Option<String>,
    pub time: String,
    pub snippet: Snippet,
}

macro_rules! quiet {
    ($($of:ident),*) => {$(
        impl fmt::Debug for $of {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($of)).finish_non_exhaustive()
            }
        }
    )*};
}
quiet!(Everywhere, FoundMessage, SearchAll);

impl Everywhere {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.people.is_empty() && self.messages.is_empty()
    }
}

/// What was found for the last words that were searched for.
#[derive(Default)]
struct Answer {
    query: String,
    messages: Vec<Rc<Message>>,
    /// It is all there is.
    is_whole: bool,
}

/// The messages the stores hold.
type Held = HashMap<MessageId, Rc<Message>>;

struct Inner {
    app: Rc<Snowdrop>,
    overview: Rc<Overview>,
    dates: Rc<DateFormat>,
    typed: RefCell<String>,
    answer: RefCell<Option<Answer>>,
    /// Those that were looked at, by the search or since.
    seen: RefCell<Held>,
    /// Only the last question is still waited for.
    asking: RefCell<Option<Task>>,
    due: Cell<bool>,
    changed: Emitter<()>,
}

/// One search, for as long as it is open.
pub struct SearchAll {
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

impl SearchAll {
    pub fn new(app: &Rc<Snowdrop>, overview: &Rc<Overview>, dates: &Rc<DateFormat>) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            overview: Rc::clone(overview),
            dates: Rc::clone(dates),
            typed: RefCell::default(),
            answer: RefCell::default(),
            seen: RefCell::default(),
            asking: RefCell::default(),
            due: Cell::default(),
            changed: Emitter::default(),
        });
        let follow = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.follow_soon();
                }
            }
        };
        let stores = &app.stores;
        let watching = vec![
            stores.messages.subscribe(follow()),
            stores.conversations.subscribe(follow()),
        ];
        Self {
            inner,
            _watching: watching,
        }
    }

    /// Other messages are found now. The names are looked up by [`Self::shown`] each time.
    pub fn changed(&self) -> &Emitter<()> {
        &self.inner.changed
    }

    /// What is searched for.
    pub fn query(&self) -> String {
        self.inner.typed.borrow().clone()
    }

    /// The phone's history is still coming in, so something may not be found yet.
    pub fn is_importing(&self) -> bool {
        let session = self.inner.app.stores.session.get();
        matches!(session.history_import, HistoryImport::Importing { .. })
    }

    pub fn set_query(&self, text: &str) {
        let text = text.trim();
        if *self.inner.typed.borrow() == text {
            return;
        }
        text.clone_into(&mut self.inner.typed.borrow_mut());
        self.inner.ask();
    }

    pub fn shown(&self) -> Everywhere {
        self.inner.shown()
    }
}

impl Inner {
    fn shown(&self) -> Everywhere {
        let query = self.typed.borrow();
        if query.is_empty() {
            return Everywhere::default();
        }
        let places = Places {
            commands: Vec::new(),
            ..self.overview.places(&self.app.commands)
        };
        let like = |kind| {
            let mut hits = places.chats_like(&query, kind);
            hits.truncate(MOST_NAMES);
            hits
        };
        let answer = self.answer.borrow();
        // What was found for something else is no answer.
        let answer = answer.as_ref().filter(|answer| answer.query == *query);
        let messages = answer.map_or(&[][..], |answer| &answer.messages);
        let searching = answer.is_none_or(|answer| !answer.is_whole);
        let status = match messages.len() {
            _ if searching => "Searching messages".to_owned(),
            1 => "1 message found".to_owned(),
            MOST => format!("{MOST}+ messages found"),
            many => format!("{many} messages found"),
        };
        let look = Look::at(&self.app.app().runtime, &self.app.stores, &self.app.spaces);
        let terms = folded_terms(&query);
        let found = messages.iter();
        Everywhere {
            groups: like(ConversationKind::Group),
            people: like(ConversationKind::Direct),
            messages: found.map(|m| self.found(&look, m, &terms)).collect(),
            searching,
            status,
        }
    }

    fn found(&self, look: &Look<'_>, message: &Message, terms: &[String]) -> FoundMessage {
        let chat = look.conversations.get(&message.conversation_id);
        let is_group = chat.is_some_and(|chat| chat.kind == ConversationKind::Group);
        let sign = if is_group { '#' } else { '@' };
        let space = look.spaces.space_of(&message.conversation_id);
        let space = space.filter(|_| is_group).map(|space| space.id.clone());
        let name = |id: &ContactId| look.contacts.display_name(id).to_owned();
        let text = displayed_text(message, Some(&name));
        FoundMessage {
            id: message.id.clone(),
            chat: message.conversation_id.clone(),
            place: space.map_or(Place::Home, Place::Space),
            face: Face::of_anyone(look, &message.author_id, Some(&message.conversation_id)),
            author: name(&message.author_id),
            context: chat.map(|chat| format!("{sign}{}", chat.title)),
            time: self
                .dates
                .message(message.sent_at, look.now, clock_of(look)),
            snippet: Snippet::of(&text, terms),
        }
    }

    /// Searches once the user pauses.
    fn ask(self: &Rc<Self>) {
        let query = self.typed.borrow().clone();
        if query.is_empty() {
            self.asking.take();
            return;
        }
        let of = Rc::downgrade(self);
        let runtime = self.app.app().runtime.clone();
        let task = runtime.clone().spawn(async move {
            runtime.sleep(PAUSE).await;
            let Some(inner) = of.upgrade() else { return };
            // The same again, after something else: what was found stays until this is done.
            let answer = inner.answer.take().filter(|answer| answer.query == query);
            let is_again = answer.as_ref().is_some_and(|answer| answer.is_whole);
            inner.seen.replace(held(&inner.app.stores));
            let begun = answer.filter(|_| is_again).unwrap_or_default();
            inner.answer.replace(Some(Answer {
                query: query.clone(),
                is_whole: false,
                ..begun
            }));
            inner.changed.emit(&());
            let until = Until::default();
            let (parts, whole) = inner.search(query.clone(), &until);
            drop(inner);

            let (mut parts, mut whole) = (parts, Box::pin(whole));
            let found = loop {
                match select(parts.next(), &mut whole).await {
                    Either::Left((Some(part), _)) => {
                        let Some(inner) = of.upgrade() else { return };
                        if !is_again {
                            inner.set(part, false);
                        }
                    }
                    Either::Left((None, whole)) => break whole.await,
                    Either::Right((whole, _)) => break whole,
                }
            };
            let Some(inner) = of.upgrade() else { return };
            match found {
                Ok(found) => inner.set(found, true),
                Err(error) => {
                    log::warn!("searching all chats failed: {:?}", error.kind);
                    if let Some(answer) = &mut *inner.answer.borrow_mut() {
                        answer.is_whole = true;
                    }
                }
            }
            // What came while it was searched for.
            inner.follow();
            inner.changed.emit(&());
        });
        self.asking.replace(Some(task));
    }

    fn set(&self, found: Vec<Message>, is_whole: bool) {
        if let Some(answer) = &mut *self.answer.borrow_mut() {
            answer.messages = found.into_iter().map(Rc::new).collect();
            answer.is_whole = is_whole;
        }
        if !is_whole {
            self.changed.emit(&());
        }
    }

    /// What is found so far, each time there is more, and in the end all of it.
    fn search(
        &self,
        query: String,
        until: &Until,
    ) -> (
        mpsc::UnboundedReceiver<Vec<Message>>,
        impl Future<Output = snowdrop_core::Result<Vec<Message>>> + use<>,
    ) {
        let (tell, parts) = mpsc::unbounded();
        let (name_for, scan) = (names(&self.app), until.scan());
        let whole = self.app.app().archive.run(move |history| {
            let wanted = Wanted {
                conversation: None,
                limit: MOST,
                name_for: Some(&name_for),
            };
            let mut scan = scan().on_progress(move |progress| {
                if let Progress::Matches(found) = progress {
                    // Nobody may be waiting any more.
                    let _ = tell.unbounded_send(found.to_vec());
                }
            });
            history.search(&query, wanted, &mut scan)
        });
        (parts, whole)
    }

    /// Once for a burst of changes.
    fn follow_soon(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let of = Rc::downgrade(self);
        let follow = async move {
            let Some(inner) = of.upgrade() else { return };
            inner.due.set(false);
            if inner.follow() {
                inner.changed.emit(&());
            }
        };
        self.app.app().runtime.spawn(follow).detach();
    }

    /// Brings what was found up to date with the stores, without searching again: what went or
    /// no longer matches leaves, and what is new and matches joins. True if that changed it.
    fn follow(&self) -> bool {
        let mut answer = self.answer.borrow_mut();
        let Some(answer) = &mut *answer else {
            return false;
        };
        if !answer.is_whole || answer.query != *self.typed.borrow() {
            return false;
        }
        let stores = &self.app.stores;
        let held = held(stores);
        let before = self.seen.replace(held.clone());
        let is_new = |message: &&Rc<Message>| {
            let known = before.get(&message.id);
            known.is_none_or(|known| !Rc::ptr_eq(known, message))
        };
        let fresh = held.values().filter(is_new);

        let messages = stores.messages.get();
        let contacts = stores.contacts.get();
        let name_for = |id: &ContactId| {
            let known = contacts.get(id).map(|contact| contact.name.as_str());
            known.unwrap_or(UNKNOWN_CONTACT_NAME).to_owned()
        };
        let terms = folded_terms(&answer.query);
        let is_found = |message: &Message| {
            !messages.removals().contains(&message.id)
                && matches_search(message, &terms, Some(&name_for))
        };
        let mut now: Vec<Rc<Message>> = answer
            .messages
            .iter()
            .map(|message| held.get(&message.id).unwrap_or(message))
            .filter(|message| is_found(message))
            .cloned()
            .collect();
        for message in fresh {
            let is_there = now.iter().any(|there| there.id == message.id);
            if !is_there && is_found(message) {
                now.push(Rc::clone(message));
            }
        }
        now.sort_by(|a, b| b.sent_at.cmp(&a.sent_at).then(b.seq.cmp(&a.seq)));
        now.truncate(MOST);
        let is_same = now.len() == answer.messages.len()
            && now.iter().zip(&answer.messages).all(|(a, b)| a == b);
        answer.messages = now;
        !is_same
    }
}

/// Every message in memory: what is loaded, and the last one of each chat.
fn held(stores: &Stores) -> Held {
    let (messages, chats) = (stores.messages.get(), stores.conversations.get());
    let last = chats.all().filter_map(|chat| chats.last_message(&chat.id));
    let windows = chats.all().filter_map(|chat| messages.window(&chat.id));
    let loaded = windows.flat_map(Window::messages);
    // The loaded ones are the newer versions.
    let all = last.chain(loaded);
    all.map(|m| (m.id.clone(), Rc::clone(m))).collect()
}
