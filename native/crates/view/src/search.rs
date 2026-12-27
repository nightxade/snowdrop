//! The search in one chat: what is typed, and which messages of its history have every word of it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::contacts::UNKNOWN_CONTACT_NAME;
use snowdrop_core::stores::messages::Messages;
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::{Scan, Search as Wanted};

use crate::found::{Found, signature};
use crate::look::Look;

const MOST: usize = 50;
const PAUSE: Duration = Duration::from_millis(200);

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
}

impl fmt::Debug for Search {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Search").finish_non_exhaustive()
    }
}

/// Ends a search in the history with the question it is for.
struct Until(Arc<AtomicBool>);

impl Drop for Until {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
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
        Self {
            inner,
            _watching: watching,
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
            let until = Until(Arc::default());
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
        let names: HashMap<ContactId, String> = {
            let contacts = self.app.stores.contacts.get();
            let named = contacts.all().map(|c| (c.id.clone(), c.name.clone()));
            named.collect()
        };
        let (chat, stop) = (self.chat.clone(), Arc::clone(&until.0));
        self.app.app().archive.run(move |history| {
            let unknown = || UNKNOWN_CONTACT_NAME.to_owned();
            let name_for = |id: &ContactId| names.get(id).cloned().unwrap_or_else(unknown);
            let wanted = Wanted {
                conversation: Some(&chat),
                limit: MOST,
                name_for: Some(&name_for),
            };
            history.search(&query, wanted, &mut Scan::new(stop))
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
