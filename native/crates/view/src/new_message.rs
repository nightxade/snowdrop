//! Whom to write to: a contact, or someone who is looked up by phone number or username.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Lookup};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::{Emitter, Subscription, Task};
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::{Contact, format_phone};
use snowdrop_domain::contacts::composable_contacts;
use snowdrop_domain::fuzzy::{FuzzyMatch, fuzzy_match};
use snowdrop_domain::recipient::{RecipientQuery, classify_recipient_input};
use snowdrop_domain::text::{is_space, trim};
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;

/// A contact who was found.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub id: ContactId,
    pub name: String,
    /// Which characters of the name were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
    pub number: Option<String>,
    pub face: Face,
}

/// Someone who may be on Signal.
#[derive(Clone, PartialEq, Eq)]
pub struct Stranger {
    /// By number, or else by username.
    pub by_phone: bool,
    pub label: String,
}

/// All there is to see.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Whom {
    pub offers_group: bool,
    pub stranger: Option<Stranger>,
    pub people: Vec<Person>,
    /// Said where nothing is listed.
    pub nothing: String,
    /// "Looking up +1 202 555 0123…"
    pub busy: Option<String>,
    pub failure: Option<String>,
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
quiet!(Person, Stranger, Whom, NewMessage);

/// Which of `contacts` a text finds, and whom it could look up.
#[derive(Debug, PartialEq)]
pub struct Matches<'a> {
    pub people: Vec<(&'a Contact, Vec<usize>)>,
    pub stranger: Option<RecipientQuery>,
    pub needs_country_code: bool,
}

/// `contacts` are in the order to list them in.
pub fn matches<'a>(
    typed: &str,
    contacts: Vec<&'a Contact>,
    own_number: Option<&str>,
    order: &TitleOrder,
) -> Matches<'a> {
    let text = trim(typed);
    if text.is_empty() {
        return Matches {
            people: contacts.into_iter().map(|c| (c, Vec::new())).collect(),
            stranger: None,
            needs_country_code: false,
        };
    }
    let input = classify_recipient_input(text, own_number);
    let people = if let Some(phone) = &input.phone {
        let theirs = |c: &&Contact| c.number.as_ref() == Some(phone);
        let found = contacts.into_iter().filter(theirs);
        found.map(|c| (c, Vec::new())).collect()
    } else if input.username.is_some() {
        // Contacts have no usernames to compare with.
        Vec::new()
    } else {
        by_name(text, contacts, order)
    };
    let stranger = match (input.username, input.phone) {
        (Some(username), _) => Some(RecipientQuery::Username(username)),
        (None, Some(phone)) if people.is_empty() => Some(RecipientQuery::Phone(phone)),
        _ => None,
    };
    Matches {
        people,
        stranger,
        needs_country_code: input.needs_country_code,
    }
}

/// Whether a contact has `text` in their name, or it is a part of their number.
pub(crate) fn found_by(text: &str, contact: &Contact) -> Option<FuzzyMatch> {
    fuzzy_match(text, &contact.name).or_else(|| {
        let digits = digits_of(text);
        let mut all = text.chars();
        let is_number = digits.len() >= 3
            && all.all(|c| c.is_ascii_digit() || is_space(c) || "+().-".contains(c));
        let number = contact.number.as_deref().filter(|_| is_number)?;
        digits_of(number).contains(&digits).then(|| FuzzyMatch {
            score: 0.0,
            indices: Vec::new(),
        })
    })
}

fn by_name<'a>(
    text: &str,
    contacts: Vec<&'a Contact>,
    order: &TitleOrder,
) -> Vec<(&'a Contact, Vec<usize>)> {
    let found = contacts.into_iter();
    let mut found: Vec<_> = found
        .filter_map(|c| Some((c, found_by(text, c)?)))
        .collect();
    found.sort_by(|(one, a), (other, b)| {
        let by_score = b.score.total_cmp(&a.score);
        by_score.then_with(|| order.compare(&one.name, &other.name))
    });
    found
        .into_iter()
        .map(|(c, found)| (c, found.indices))
        .collect()
}

fn digits_of(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// "@ada.01", or the number. How other countries group theirs is not known.
fn label_of(query: &RecipientQuery) -> String {
    match query {
        RecipientQuery::Username(name) => format!("@{name}"),
        RecipientQuery::Phone(number) if number.starts_with("+1") => format_phone(number),
        RecipientQuery::Phone(number) => number.clone(),
    }
}

/// Why nobody was found, in the words of Signal Desktop.
#[derive(Clone, Copy)]
enum Failure {
    NotRegistered,
    RateLimited,
    Failed,
}

impl Failure {
    fn says(self, query: &RecipientQuery) -> String {
        let label = label_of(query);
        let is_phone = matches!(query, RecipientQuery::Phone(_));
        match self {
            Self::RateLimited => {
                "Too many lookups in a short time. Wait a little while, then try again.".to_owned()
            }
            Self::NotRegistered if is_phone => {
                format!("User not found. “{label}” is not a Signal user.")
            }
            Self::NotRegistered => format!(
                "{label} is not a Signal user. Make sure you’ve entered the complete username."
            ),
            Self::Failed => {
                let what = if is_phone { "phone number" } else { "username" };
                format!("Failed to fetch {what}. Check your connection and try again.")
            }
        }
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    order: Rc<TitleOrder>,
    typed: RefCell<String>,
    /// Who is looked up. Dropping the task forgets the answer.
    asking: RefCell<Option<(String, Task)>>,
    failure: RefCell<Option<String>>,
    changed: Emitter<()>,
    found: Emitter<ConversationId>,
}

/// For as long as its window is open.
pub struct NewMessage {
    inner: Rc<Inner>,
    _watching: [Subscription; 2],
}

impl NewMessage {
    pub fn new(app: &Rc<Snowdrop>, order: &Rc<TitleOrder>) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            order: Rc::clone(order),
            typed: RefCell::default(),
            asking: RefCell::default(),
            failure: RefCell::default(),
            changed: Emitter::default(),
            found: Emitter::default(),
        });
        let follow = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.changed.emit(&());
                }
            }
        };
        let stores = &app.stores;
        let watching = [
            stores.contacts.subscribe(follow()),
            stores.session.subscribe(follow()),
        ];
        Self {
            inner,
            _watching: watching,
        }
    }

    pub fn changed(&self) -> &Emitter<()> {
        &self.inner.changed
    }

    /// Someone who was looked up was found: this is the chat with them.
    pub fn found(&self) -> &Emitter<ConversationId> {
        &self.inner.found
    }

    /// Whether people can be looked up.
    pub fn can_look_up(&self) -> bool {
        self.inner.app.app().can(Feature::Lookup)
    }

    pub fn set_query(&self, typed: &str) {
        typed.clone_into(&mut self.inner.typed.borrow_mut());
        self.inner.asking.take();
        self.inner.failure.take();
        self.inner.changed.emit(&());
    }

    pub fn shown(&self) -> Whom {
        let app = &self.inner.app;
        let typed = self.inner.typed.borrow();
        let text = trim(&typed);
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        self.inner.with_matches(|found| {
            let stranger = found.stranger.filter(|_| self.can_look_up());
            let people: Vec<_> = found
                .people
                .into_iter()
                .map(|(contact, marks)| Person {
                    id: contact.id.clone(),
                    name: contact.name.clone(),
                    marks,
                    number: contact.number.as_deref().map(format_phone),
                    face: Face::of_person(&look, contact, None),
                })
                .collect();
            let nothing = match (text.is_empty(), self.can_look_up()) {
                (true, true) => {
                    "No contacts yet. Enter a phone number or a username to start a chat."
                        .to_owned()
                }
                (true, false) => "No contacts yet.".to_owned(),
                (false, true) if found.needs_country_code => {
                    "To look up a number, include its country code, like +1 202 555 0123."
                        .to_owned()
                }
                (false, _) => format!("No contacts match “{text}”."),
            };
            Whom {
                offers_group: text.is_empty() && app.groups.available(),
                stranger: stranger.map(|query| Stranger {
                    by_phone: matches!(query, RecipientQuery::Phone(_)),
                    label: label_of(&query),
                }),
                people,
                nothing,
                busy: self
                    .inner
                    .asking
                    .borrow()
                    .as_ref()
                    .map(|(who, _)| format!("Looking up {who}…")),
                failure: self.inner.failure.borrow().clone(),
            }
        })
    }

    /// Looks up whom the text names, unless that is being done.
    pub fn look_up(&self) {
        let inner = &self.inner;
        if inner.asking.borrow().is_some() || !self.can_look_up() {
            return;
        }
        let Some(query) = inner.with_matches(|found| found.stranger) else {
            return;
        };
        inner.failure.take();
        let label = label_of(&query);
        let backend = Rc::clone(&inner.app.app().backend);
        let this = Rc::downgrade(inner);
        let task = inner.app.app().runtime.spawn(async move {
            let answer = backend.look_up(query.clone()).await;
            if let Some(this) = this.upgrade() {
                this.answered(&query, answer.ok());
            }
        });
        inner.asking.replace(Some((label, task)));
        inner.changed.emit(&());
    }
}

impl Inner {
    fn with_matches<T>(&self, with: impl FnOnce(Matches<'_>) -> T) -> T {
        let stores = &self.app.stores;
        let contacts = stores.contacts.get();
        let session = stores.session.get();
        let me = session.me.as_ref();
        let listed = composable_contacts(
            contacts.all().map(AsRef::as_ref),
            me.map(|me| &me.id),
            &self.order,
        );
        let own_number = me.and_then(|me| me.number.as_deref());
        with(matches(
            &self.typed.borrow(),
            listed,
            own_number,
            &self.order,
        ))
    }

    fn answered(&self, query: &RecipientQuery, answer: Option<Lookup>) {
        // It runs in this task, which ends here.
        if let Some((_, task)) = self.asking.take() {
            task.detach();
        }
        let failure = match answer {
            Some(Lookup::Found {
                id, number, name, ..
            }) => {
                let contacts = &self.app.stores.contacts;
                if contacts.get().get(&id).is_none() {
                    let contact = Contact {
                        name: name.unwrap_or_else(|| label_of(query)),
                        color: color_for_id(id.as_str()),
                        number,
                        id: id.clone(),
                        ..Contact::default()
                    };
                    contacts.update(|c| c.upsert(contact));
                }
                if let Some(chat) = self.app.chat_with(&id) {
                    self.found.emit(&chat);
                }
                return;
            }
            Some(Lookup::NotRegistered) => Failure::NotRegistered,
            Some(Lookup::RateLimited) => Failure::RateLimited,
            None => Failure::Failed,
        };
        self.failure.replace(Some(failure.says(query)));
        self.changed.emit(&());
    }
}
