//! Tells a screen reader about messages that come in. The list itself does not: rows that appear
//! while the user reads old messages are no news.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::services::inbox::News;
use snowdrop_core::{Subscription, Timer};
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::summary::{PollIcon, message_summary};
use snowdrop_domain::{ContactId, ConversationId, Message};

use crate::look::Look;

/// What comes in within this time is told together, so that a busy group does not flood the user.
const TOGETHER: Duration = Duration::from_millis(1500);
/// More than this are only counted.
const TOLD_IN_FULL: usize = 3;
const NAMES: usize = 3;
/// In characters.
const LONGEST: usize = 140;

/// Announces the messages of one chat until it is dropped.
pub struct Announcer {
    _watching: Subscription,
    _inner: Rc<Inner>,
}

impl fmt::Debug for Announcer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Announcer").finish_non_exhaustive()
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    say: Box<dyn Fn(&str)>,
    waiting: RefCell<Vec<Rc<Message>>>,
    timer: RefCell<Option<Timer>>,
}

impl Announcer {
    pub fn new(app: &Rc<Snowdrop>, chat: ConversationId, say: impl Fn(&str) + 'static) -> Self {
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            say: Box::new(say),
            waiting: RefCell::default(),
            timer: RefCell::default(),
        });
        let to = Rc::downgrade(&inner);
        let watching = app.sync.news().subscribe(move |news| {
            let News::Message { message, .. } = news else {
                return;
            };
            if let Some(inner) = to.upgrade()
                && message.conversation_id == chat
            {
                inner.add(message);
            }
        });
        Self {
            _watching: watching,
            _inner: inner,
        }
    }
}

impl Inner {
    fn add(self: &Rc<Self>, message: &Rc<Message>) {
        let is_own = self.app.stores.session.get().self_id() == Some(&message.author_id);
        if is_own || message.kind != MessageKind::Normal {
            return;
        }
        self.waiting.borrow_mut().push(Rc::clone(message));
        if self.timer.borrow().is_none() {
            let this = Rc::downgrade(self);
            let timer = self.app.app().runtime.after(TOGETHER, move || {
                if let Some(this) = this.upgrade() {
                    this.timer.take();
                    let text = this.told(&this.waiting.take());
                    (this.say)(&text);
                }
            });
            self.timer.replace(Some(timer));
        }
    }

    fn told(&self, messages: &[Rc<Message>]) -> String {
        let app = &self.app;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        if messages.len() <= TOLD_IN_FULL {
            let told = messages.iter().map(|message| {
                let name_for = |who: &ContactId| look.name(who).to_owned();
                let says = message_summary(message, &name_for, PollIcon::Hidden);
                let says = match says.char_indices().nth(LONGEST) {
                    Some((end, _)) => format!("{}…", &says[..end]),
                    None if says.is_empty() => "sent a message".to_owned(),
                    None => says,
                };
                format!("{}: {says}", look.name(&message.author_id))
            });
            return told.collect::<Vec<_>>().join(". ");
        }
        let mut names: Vec<&str> = Vec::new();
        for message in messages {
            let name = look.name(&message.author_id);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let others = if names.len() > NAMES {
            " and others"
        } else {
            ""
        };
        names.truncate(NAMES);
        format!(
            "{} new messages from {}{others}",
            messages.len(),
            names.join(", ")
        )
    }
}
