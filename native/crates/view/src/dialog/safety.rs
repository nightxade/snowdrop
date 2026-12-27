//! Safety numbers: comparing one, and what to do when some changed.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_core::Emitter;
use snowdrop_core::backend::IdentityTrust;
use snowdrop_core::services::identities::{Loaded, Verification};
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_domain::text::{is_space, strip_bidi_controls};
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;
use crate::members::known;

/// More people than this are only listed once the user asks for it.
const LISTED: usize = 5;
/// How many digits belong together.
const BLOCK: usize = 5;

/// A safety number to compare. It is never logged, and kept no longer than it is on screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Number {
    pub name: String,
    /// What the other phone scans.
    pub qr: Option<Vec<u8>>,
    pub blocks: Vec<String>,
    pub is_verified: bool,
    pub state: &'static str,
    /// What the button does.
    pub change: &'static str,
    pub problem: Option<String>,
    pub hints: Vec<String>,
}

impl fmt::Debug for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Number").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Viewed {
    Loading,
    Failed,
    /// They have no key yet.
    Nothing,
    Number(Box<Number>),
}

impl fmt::Debug for Viewed {
    /// Without the number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Failed => "Failed",
            Self::Nothing => "Nothing",
            Self::Number(_) => "Number",
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Problem {
    Changed,
    Failed,
}

/// Shows the safety number the user has with someone.
#[derive(Clone)]
pub struct SafetyNumber(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    who: ContactId,
    loaded: RefCell<Option<Loaded>>,
    busy: Cell<bool>,
    problem: Cell<Option<Problem>>,
    changed: Emitter<()>,
}

impl fmt::Debug for SafetyNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SafetyNumber").finish_non_exhaustive()
    }
}

/// The digits in groups, however they were spaced.
pub fn blocks(digits: &str) -> Vec<String> {
    let digits: Vec<char> = digits.chars().filter(|&c| !is_space(c)).collect();
    digits.chunks(BLOCK).map(|b| b.iter().collect()).collect()
}

impl SafetyNumber {
    /// Asks for it at once.
    pub fn new(app: &Rc<Snowdrop>, who: &ContactId) -> Self {
        let this = Self(Rc::new(Inner {
            app: Rc::clone(app),
            who: who.clone(),
            loaded: RefCell::default(),
            busy: Cell::default(),
            problem: Cell::default(),
            changed: Emitter::default(),
        }));
        let load = app.identities.load(who.clone());
        let to = Rc::downgrade(&this.0);
        let work = async move {
            let loaded = load.await;
            if let Some(inner) = to.upgrade() {
                inner.loaded.replace(Some(loaded));
                inner.changed.emit(&());
            }
        };
        app.app().runtime.spawn(work).detach();
        this
    }

    pub fn changed(&self) -> &Emitter<()> {
        &self.0.changed
    }

    pub fn is_busy(&self) -> bool {
        self.0.busy.get()
    }

    pub fn view(&self) -> Viewed {
        let inner = &self.0;
        let loaded = inner.loaded.borrow();
        let number = match &*loaded {
            None => return Viewed::Loading,
            Some(Loaded::Failed) => return Viewed::Failed,
            Some(Loaded::None) => return Viewed::Nothing,
            Some(Loaded::Ready(number)) => number,
        };
        let stores = &inner.app.stores;
        let name = {
            let contacts = stores.contacts.get();
            let name = contacts.get(&inner.who).map_or("this person", |c| &c.name);
            strip_bidi_controls(name).into_owned()
        };
        // As it is by now: marking it changes that.
        let trust = match stores.identities.get().trust(&inner.who) {
            Some(KnownTrust::Key(trust)) => trust,
            _ => number.trust,
        };
        let is_verified = trust == IdentityTrust::Verified;
        let problem = inner.problem.get().map(|problem| match problem {
            Problem::Changed => format!(
                "The safety number you are trying to verify has changed. Please review your new \
                 safety number with {name}. Remember, this change could mean that someone is trying \
                 to intercept your communication or that {name} has simply reinstalled Signal."
            ),
            Problem::Failed => {
                let what = if is_verified {
                    "clear the verification"
                } else {
                    "mark it as verified"
                };
                format!("Couldn’t {what}. Check the connection and try again.")
            }
        });
        let mut hints = Vec::new();
        if trust == IdentityTrust::Untrusted {
            hints.push(format!(
                "Their new safety number isn’t approved yet, so messages with {name} don’t go \
                 through until you mark it verified, or choose Send anyway after a message fails \
                 to send."
            ));
        }
        hints.push(format!(
            "To verify end-to-end encryption with {name}, compare the numbers above with their \
             device. They can also scan your code on their device."
        ));
        Viewed::Number(Box::new(Number {
            name,
            qr: number.qr.clone(),
            blocks: blocks(&number.digits),
            is_verified,
            state: match trust {
                IdentityTrust::Verified => "Verified",
                IdentityTrust::Untrusted => "Not approved yet",
                IdentityTrust::Default => "Not verified",
            },
            change: if is_verified {
                "Clear verification"
            } else {
                "Mark as verified"
            },
            problem,
            hints,
        }))
    }

    /// Marks the number that is on screen as verified, or takes that back.
    pub fn change(&self) {
        let digits = match &*self.0.loaded.borrow() {
            Some(Loaded::Ready(number)) => number.digits.clone(),
            _ => return,
        };
        let Viewed::Number(shown) = self.view() else {
            return;
        };
        if self.0.busy.replace(true) {
            return;
        }
        self.0.problem.set(None);
        self.0.changed.emit(&());
        let inner = Rc::clone(&self.0);
        let work = async move {
            let problem = inner.do_change(shown.is_verified, digits).await;
            inner.problem.set(problem);
            inner.busy.set(false);
            inner.changed.emit(&());
        };
        self.0.app.app().runtime.spawn(work).detach();
    }
}

impl Inner {
    async fn do_change(&self, is_verified: bool, digits: String) -> Option<Problem> {
        let identities = &self.app.identities;
        if is_verified {
            let cleared = identities.clear_verification(self.who.clone()).await;
            return (!cleared).then_some(Problem::Failed);
        }
        match identities.verify(self.who.clone(), digits).await {
            Verification::Done => None,
            Verification::Failed => Some(Problem::Failed),
            Verification::Changed => {
                let now = identities.load(self.who.clone()).await;
                self.loaded.replace(Some(now));
                Some(Problem::Changed)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    List,
    /// There are many: the user can go through them, or not.
    Many,
    Review,
    Reviewed,
}

/// Someone whose safety number changed.
#[derive(Clone, PartialEq, Eq)]
pub struct Changed {
    pub who: ContactId,
    pub name: String,
    pub about: Option<String>,
    pub face: Face,
}

impl fmt::Debug for Changed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Changed").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub description: String,
    /// Those to look at, while they are listed.
    pub people: Vec<Changed>,
    /// The button that goes on, and whether it sends.
    pub next: &'static str,
    pub sends: bool,
    pub can_review: bool,
    pub is_busy: bool,
    pub failure: Option<&'static str>,
}

/// A message was held back since some of those it goes to have another safety number now.
#[derive(Clone)]
pub struct SafetyReview(Rc<Review>);

struct Review {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    nonce: String,
    who: Vec<ContactId>,
    step: Cell<Step>,
    busy: Cell<bool>,
    failed: Cell<bool>,
    changed: Emitter<()>,
}

impl fmt::Debug for SafetyReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SafetyReview").finish_non_exhaustive()
    }
}

impl SafetyReview {
    pub fn new(app: &Rc<Snowdrop>, chat: &ConversationId, nonce: &str, who: &[ContactId]) -> Self {
        let step = if who.len() > LISTED {
            Step::Many
        } else {
            Step::List
        };
        Self(Rc::new(Review {
            app: Rc::clone(app),
            chat: chat.clone(),
            nonce: nonce.to_owned(),
            who: who.to_vec(),
            step: Cell::new(step),
            busy: Cell::default(),
            failed: Cell::default(),
            changed: Emitter::default(),
        }))
    }

    pub fn changed(&self) -> &Emitter<()> {
        &self.0.changed
    }

    /// The chat still takes messages. Without that there is nothing to send again.
    pub fn is_possible(&self) -> bool {
        let app = &self.0.app;
        Look::at(&app.app().runtime, &app.stores, &app.spaces).can_send(&self.0.chat)
    }

    pub fn is_busy(&self) -> bool {
        self.0.busy.get()
    }

    pub fn view(&self) -> Changes {
        let review = &self.0;
        let step = review.step.get();
        let stores = &review.app.stores;
        let identities = stores.identities.get();
        let all_verified = review.who.iter().all(|who| identities.is_verified(who));
        let look = Look::at(&review.app.app().runtime, stores, &review.app.spaces);
        let person = |who: &ContactId| {
            let contact = known(&look, who);
            let verified = identities.is_verified(who).then(|| "Verified".to_owned());
            let about: Vec<_> = contact.number.iter().cloned().chain(verified).collect();
            Changed {
                who: who.clone(),
                name: strip_bidi_controls(&contact.name).into_owned(),
                about: (!about.is_empty()).then(|| about.join(" · ")),
                face: Face::of_person(&look, &contact, Some(&ConversationId::direct(who))),
            }
        };
        let is_listing = matches!(step, Step::List | Step::Review);
        Changes {
            description: match step {
                Step::Many => format!(
                    "You have {} connections who may have reinstalled Signal or changed devices. \
                     You can optionally review their safety numbers before sending.",
                    review.who.len()
                ),
                Step::Reviewed => {
                    "All connections have been reviewed, click send to continue.".to_owned()
                }
                Step::List | Step::Review => {
                    "The following people may have reinstalled Signal or changed devices. Click a \
                     recipient to confirm their new safety number. This is optional."
                        .to_owned()
                }
            },
            people: if is_listing {
                review.who.iter().map(person).collect()
            } else {
                Vec::new()
            },
            next: match step {
                Step::Review => "Done",
                _ if review.busy.get() => "Sending…",
                Step::Reviewed => "Send",
                Step::List if all_verified => "Send",
                Step::Many | Step::List => "Send anyway",
            },
            sends: step != Step::Review,
            can_review: step == Step::Many,
            is_busy: review.busy.get(),
            failure: review.failed.get().then_some(
                "Couldn’t accept the new safety number. Check the connection and try again.",
            ),
        }
    }

    /// Goes through those there are.
    pub fn review(&self) {
        if !self.0.busy.get() {
            self.0.step.set(Step::Review);
            self.0.changed.emit(&());
        }
    }

    pub fn reviewed(&self) {
        self.0.step.set(Step::Reviewed);
        self.0.changed.emit(&());
    }

    /// Accepts the numbers, does `then`, and sends the message again.
    pub fn send(&self, then: impl FnOnce() + 'static) {
        if self.0.busy.replace(true) {
            return;
        }
        self.0.failed.set(false);
        self.0.changed.emit(&());
        let review = Rc::clone(&self.0);
        let work = async move {
            let who = review.who.clone();
            let accepted = review.app.identities.approve_all(who).await;
            review.busy.set(false);
            review.failed.set(!accepted);
            if accepted {
                then();
                let nonce = review.nonce.clone();
                review.app.act(Action::Retry(nonce));
            }
            review.changed.emit(&());
        };
        self.0.app.app().runtime.spawn(work).detach();
    }
}
