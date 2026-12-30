//! The search in one chat: what is typed, and which messages of its history have every word of it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::contacts::UNKNOWN_CONTACT_NAME;
use snowdrop_core::stores::messages::Messages;
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::Search as Wanted;

use crate::each_minute::EachMinute;
use crate::found::{Found, signature};
use crate::look::Look;
use crate::until::Until;

const MOST: usize = 50;
pub(crate) const PAUSE: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Searched {
    /// Nothing is typed.
    Idle,
    Searching,
    /// No message has every word of this.
    Nothing(String),
    Here {
        found: Vec<Found>,
        /// "3 results"
        count: String,
        /// They are for what is typed now. If not, others are on their way.
        current: bool,
    },
}

enum State {
    Idle,
    Searching,
    Done { query: String, found: Vec<Message> },
}

struct Inner {
    app: Rc<Snowdrop>,
    dates: Rc<DateFormat>,
    chat: ConversationId,
    typed: RefCell<String>,
    state: RefCell<State>,
    /// Only the last question is still waited for.
    asking: RefCell<Option<Task>>,
    changed: Emitter<()>,
}

/// One search, for as long as it is open.
pub struct Search {
    inner: Rc<Inner>,
    _watching: Subscription,
    _each_minute: EachMinute,
}

impl fmt::Debug for Search {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Search").finish_non_exhaustive()
    }
}

impl Search {
    pub fn new(app: &Rc<Snowdrop>, dates: &Rc<DateFormat>, chat: &ConversationId) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            dates: Rc::clone(dates),
            chat: chat.clone(),
            typed: RefCell::default(),
            state: RefCell::new(State::Idle),
            asking: RefCell::default(),
            changed: Emitter::default(),
        });
        let (of, chat) = (Rc::downgrade(&inner), chat.clone());
        let select = move |messages: &Messages| signature(messages, &chat, false);
        let begun = Cell::new(false);
        // What is found follows the chat.
        let watching = app.stores.messages.watch(select, move |_| {
            if begun.replace(true)
                && let Some(inner) = of.upgrade()
            {
                inner.ask();
            }
        });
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

    /// What there is to see is another now.
    pub fn changed(&self) -> &Emitter<()> {
        &self.inner.changed
    }

    pub fn set_query(&self, text: &str) {
        let text = text.trim();
        if *self.inner.typed.borrow() == text {
            return;
        }
        text.clone_into(&mut self.inner.typed.borrow_mut());
        self.inner.ask();
        self.inner.changed.emit(&());
    }

    pub fn shown(&self) -> Searched {
        let inner = &self.inner;
        match &*inner.state.borrow() {
            State::Idle if inner.typed.borrow().is_empty() => Searched::Idle,
            State::Idle | State::Searching => Searched::Searching,
            State::Done { query, found } => {
                let current = *query == *inner.typed.borrow();
                match (found.len(), current) {
                    (0, true) => Searched::Nothing(query.clone()),
                    // That there was nothing for something else is no answer.
                    (0, false) => Searched::Searching,
                    (many, _) => Searched::Here {
                        found: inner.found(found),
                        count: match many {
                            1 => "1 result".to_owned(),
                            MOST.. => format!("{MOST}+ results"),
                            many => format!("{many} results"),
                        },
                        current,
                    },
                }
            }
        }
    }

    /// The newest message found for what is typed now.
    pub fn best(&self) -> Option<MessageId> {
        match &*self.inner.state.borrow() {
            State::Done { query, found } if *query == *self.inner.typed.borrow() => {
                found.first().map(|message| message.id.clone())
            }
            _ => None,
        }
    }
}

/// What everyone is called now, to take along to the history.
pub(crate) fn names(app: &Snowdrop) -> impl Fn(&ContactId) -> String + Send + use<> {
    let contacts = app.stores.contacts.get();
    let people = contacts.all().map(|c| (c.id.clone(), c.name.clone()));
    let names: HashMap<ContactId, String> = people.collect();
    move |id| {
        let known = names.get(id).map(String::as_str);
        known.unwrap_or(UNKNOWN_CONTACT_NAME).to_owned()
    }
}

impl Inner {
    /// Searches once the user pauses. What was found for the same words stays until then.
    fn ask(self: &Rc<Self>) {
        let query = self.typed.borrow().clone();
        if query.is_empty() {
            self.asking.take();
            self.state.replace(State::Idle);
            return;
        }
        let of = Rc::downgrade(self);
        let runtime = self.app.app().runtime.clone();
        let task = runtime.clone().spawn(async move {
            runtime.sleep(PAUSE).await;
            let Some(inner) = of.upgrade() else { return };
            let again =
                matches!(&*inner.state.borrow(), State::Done { query: q, .. } if *q == query);
            if !again {
                inner.state.replace(State::Searching);
                inner.changed.emit(&());
            }
            let until = Until::default();
            let found = inner.search(query.clone(), &until);
            drop(inner);
            let found = found.await;
            let Some(inner) = of.upgrade() else { return };
            let found = match found {
                Ok(found) => found,
                Err(error) => {
                    log::warn!("searching a chat failed: {:?}", error.kind);
                    if again {
                        return;
                    }
                    Vec::new()
                }
            };
            inner.state.replace(State::Done { query, found });
            inner.changed.emit(&());
        });
        self.asking.replace(Some(task));
    }

    fn search(
        &self,
        query: String,
        until: &Until,
    ) -> impl Future<Output = snowdrop_core::Result<Vec<Message>>> + use<> {
        let name_for = names(&self.app);
        let (chat, scan) = (self.chat.clone(), until.scan());
        self.app.app().archive.run(move |history| {
            let wanted = Wanted {
                conversation: Some(&chat),
                limit: MOST,
                name_for: Some(&name_for),
            };
            history.search(&query, wanted, &mut scan())
        })
    }

    fn found(&self, messages: &[Message]) -> Vec<Found> {
        let app = &self.app;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let found = messages.iter();
        found
            .map(|message| Found::of(&look, &self.dates, message, false))
            .collect()
    }
}
