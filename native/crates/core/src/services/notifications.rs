//! Desktop notifications about what arrives.
//!
//! Something is announced when it is not the user's own doing, they are not looking at that chat,
//! and neither the chat nor its space is muted. A mention, or a plugin that finds the message
//! important, gets through a mute and through "mentions only". A chat has one notification at
//! most: a newer one takes its place, and it goes once what it says is read or gone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use futures_util::future::LocalBoxFuture;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::ids::{ConversationKind, Millis, Seq};
use snowdrop_domain::mentions::mentions_contact;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_requests::{MessageRequestState, is_conversation_blocked};
use snowdrop_domain::poll::{POLL_EMOJI, poll_ended_text};
use snowdrop_domain::summary::{PollIcon, message_summary};
use snowdrop_domain::text::{Utf16Text, strip_invisible, trim};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

use super::App;
use super::inbox::{Activity, News};
use crate::emitter::{Emitter, Subscription};
use crate::store::Store;
use crate::stores::contacts::UNKNOWN_CONTACT_NAME;
use crate::stores::conversations::is_muted;
use crate::stores::settings::NotificationMode;
use crate::stores::spaces::Spaces;

/// The longest text of a notification, in UTF-16 units.
const MAX_TEXT: usize = 140;

/// Said instead of the text when previews are off, or there is none.
const NEW_MESSAGE: &str = "New message";
/// Said instead of the text for someone the user has not accepted: a stranger's words don't reach
/// the desktop.
const MESSAGE_REQUEST: &str = "Message Request";

/// What shows notifications. Calls take effect in the order made.
pub trait Desktop {
    /// Shows one, in place of the one shown with the same `tag`. Answers whether anything took it.
    fn show(&self, tag: &str, title: &str, body: &str) -> LocalBoxFuture<'static, bool>;
    fn close(&self, tag: &str);
}

/// Why a plugin finds a message important, if one does.
pub type Boost = Box<dyn Fn(&Message) -> Option<String>>;

struct Announcement {
    chat: ConversationId,
    title: String,
    body: String,
    about: MessageId,
    until: Until,
}

/// When a notification has been read.
enum Until {
    /// The chat is read up to here. `read_to` is where it was read to so far.
    ReadTo {
        seq: Option<Seq>,
        read_to: Option<Seq>,
    },
    /// The reactions to, or votes on, the message sent then are no longer unread.
    Seen {
        sent_at: Millis,
        was_unread: bool,
        /// Who reacted, if it says that.
        reactor: Option<ContactId>,
    },
}

struct Shown {
    about: MessageId,
    until: Until,
}

struct Running {
    since: Millis,
    shown: HashMap<ConversationId, Shown>,
    _watching: [Subscription; 3],
}

struct Inner {
    app: Rc<App>,
    spaces: Store<Spaces>,
    news: Emitter<News>,
    desktop: Rc<dyn Desktop>,
    boost: Boost,
    running: RefCell<Option<Running>>,
}

pub struct NotificationService(Rc<Inner>);

impl fmt::Debug for NotificationService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationService")
            .finish_non_exhaustive()
    }
}

impl NotificationService {
    pub fn new(
        app: Rc<App>,
        spaces: Store<Spaces>,
        news: Emitter<News>,
        desktop: Rc<dyn Desktop>,
        boost: Boost,
    ) -> Self {
        Self(Rc::new(Inner {
            app,
            spaces,
            news,
            desktop,
            boost,
            running: RefCell::default(),
        }))
    }

    /// Announces what arrives from now on.
    pub fn start(&self) {
        let inner = &self.0;
        if inner.running.borrow().is_some() {
            return;
        }
        let on = |act: fn(&Inner)| {
            let inner = Rc::downgrade(inner);
            move || with(&inner, act)
        };
        let to = Rc::downgrade(inner);
        let stores = &inner.app.stores;
        let watching = [
            inner
                .news
                .subscribe(move |news| with(&to, |inner| inner.hear(news))),
            stores.conversations.subscribe(on(Inner::close_read)),
            stores.local.subscribe(on(Inner::close_seen)),
        ];
        inner.running.replace(Some(Running {
            since: inner.app.runtime.now(),
            shown: HashMap::new(),
            _watching: watching,
        }));
    }

    /// Takes down what is shown and announces nothing more.
    pub fn stop(&self) {
        let Some(running) = self.0.running.take() else {
            return;
        };
        for chat in running.shown.keys() {
            self.0.desktop.close(&tag(chat));
        }
    }

    /// Shows a sample. `false`: the desktop has nothing that shows notifications.
    pub fn test(&self) -> impl Future<Output = bool> + use<> {
        self.0.desktop.show(
            "snowdrop-test",
            "Snowdrop",
            "Notifications are working. This is how new messages will appear.",
        )
    }
}

fn with(inner: &Weak<Inner>, act: impl FnOnce(&Inner)) {
    if let Some(inner) = inner.upgrade() {
        act(&inner);
    }
}

fn tag(chat: &ConversationId) -> String {
    format!("snowdrop:{chat}")
}

fn clean(name: &str) -> Option<String> {
    let name = strip_invisible(name);
    Some(trim(&name).to_owned()).filter(|n| !n.is_empty())
}

struct ChatFacts {
    is_group: bool,
    title: Option<String>,
    is_request: bool,
}

impl Inner {
    fn hear(&self, news: &News) {
        match news {
            News::Message {
                message,
                live,
                server_at,
            } => {
                if self.is_new(*live, *server_at) {
                    self.show(self.of_message(message));
                }
            }
            News::Activity {
                what,
                message,
                who,
                live,
                server_at,
            } => {
                if matches!(
                    what,
                    Activity::Reacted { .. } | Activity::ReactionTakenBack { .. }
                ) {
                    // Whatever they had reacted with before is gone.
                    self.close_where(|shown| {
                        shown.about == message.id
                            && matches!(&shown.until, Until::Seen { reactor, .. } if reactor.as_ref() == Some(who))
                    });
                }
                if self.is_new(*live, *server_at) {
                    self.show(self.of_activity(what, message, who));
                }
            }
            News::Removed(message) => self.close_where(|shown| shown.about == message.id),
        }
    }

    /// Whether it happened just now. What waited on the server while the app was not running is
    /// old news, though it comes after the start: the server's time tells it apart. Without that
    /// it counts from when it came, never by the sender's clock, which can be wrong.
    fn is_new(&self, live: bool, server_at: Option<Millis>) -> bool {
        let since = self.running.borrow().as_ref().map(|r| r.since);
        let is_held = self.app.stores.session.get().is_catching_up();
        live && !is_held
            && since.is_some_and(|since| server_at.is_none_or(|server_at| server_at >= since))
    }

    fn show(&self, announcement: Option<Announcement>) {
        let Some(new) = announcement else { return };
        let mut running = self.running.borrow_mut();
        let Some(running) = running.as_mut() else {
            return;
        };
        let shown = self.desktop.show(&tag(&new.chat), &new.title, &new.body);
        let told = async move {
            if !shown.await {
                log::warn!("a desktop notification failed");
            }
        };
        self.app.runtime.spawn(told).detach();
        let (about, until) = (new.about, new.until);
        running.shown.insert(new.chat, Shown { about, until });
    }

    // Taking them down

    fn close_where(&self, is_over: impl Fn(&Shown) -> bool) {
        self.close_each(|_, shown| is_over(shown));
    }

    fn close_each(&self, mut is_over: impl FnMut(&ConversationId, &mut Shown) -> bool) {
        if let Some(running) = self.running.borrow_mut().as_mut() {
            running.shown.retain(|chat, shown| {
                let over = is_over(chat, shown);
                if over {
                    self.desktop.close(&tag(chat));
                }
                !over
            });
        }
    }

    /// Those of chats read past them, here or on another device.
    fn close_read(&self) {
        let conversations = self.app.stores.conversations.get();
        self.close_each(|chat, shown| match &mut shown.until {
            Until::ReadTo { seq, read_to } => {
                let now = conversations.read_cursor(chat);
                let moved = std::mem::replace(read_to, now) != now;
                moved && seq.is_some() && now >= *seq
            }
            Until::Seen { .. } => false,
        });
    }

    /// Those of reactions and votes that were seen.
    fn close_seen(&self) {
        let local = self.app.stores.local.get();
        self.close_each(|chat, shown| match &mut shown.until {
            Until::Seen {
                sent_at,
                was_unread,
                ..
            } => {
                let is_unread = local.unread_activity(chat).contains(sent_at);
                std::mem::replace(was_unread, is_unread) && !is_unread
            }
            Until::ReadTo { .. } => false,
        });
    }

    // What is announced, and how

    fn of_message(&self, message: &Message) -> Option<Announcement> {
        let me = self.app.self_id();
        if message.kind != MessageKind::Normal
            || message.deleted
            || Some(&message.author_id) == me.as_ref()
        {
            return None;
        }
        let chat = &message.conversation_id;
        let is_mention = me.is_some_and(|me| mentions_contact(&message.ranges, &me));
        let boost = (self.boost)(message).filter(|reason| !reason.is_empty());
        if !self.is_wanted(chat, &message.author_id, is_mention || boost.is_some()) {
            return None;
        }
        let facts = self.facts(chat);
        let author = self.name(&message.author_id);
        let mut text = self.text(message);
        if facts.is_group {
            text = format!("{author}: {text}");
        }
        // The reason names the word it found, so it shows only where the text does.
        if let Some(reason) = boost.filter(|_| !is_mention) {
            text = format!("{reason} · {text}");
        }
        Some(self.announcement(
            message,
            &facts,
            &author,
            text,
            self.read_to(chat, message.seq),
        ))
    }

    /// In the words of Signal Desktop.
    fn of_activity(
        &self,
        what: &Activity,
        message: &Message,
        who: &ContactId,
    ) -> Option<Announcement> {
        let chat = &message.conversation_id;
        if message.deleted || self.app.is_self(who) || !self.is_wanted(chat, who, false) {
            return None;
        }
        let actor = self.name(who);
        let question = message.poll.as_ref().map(|p| strip_invisible(&p.question));
        let seen = |reactor| Until::Seen {
            sent_at: message.sent_at,
            was_unread: {
                let local = self.app.stores.local.get();
                local.unread_activity(chat).contains(&message.sent_at)
            },
            reactor,
        };
        let (text, until) = match what {
            Activity::Reacted { emoji, .. } if self.app.is_self(&message.author_id) => {
                let text = format!("{actor} reacted {emoji} to: {}", self.text(message));
                (text, seen(Some(who.clone())))
            }
            Activity::Voted => {
                let text = format!("{actor} voted in the poll \"{}\"", question?);
                (text, seen(None))
            }
            Activity::PollEnded => {
                let text = format!("{POLL_EMOJI} {}", poll_ended_text(&actor, &question?));
                // The line that says so is the chat's newest message by now.
                let line = {
                    let conversations = self.app.stores.conversations.get();
                    conversations.last_message(chat).and_then(|m| m.seq)
                };
                (text, self.read_to(chat, line))
            }
            Activity::Reacted { .. } | Activity::ReactionTakenBack { .. } => return None,
        };
        Some(self.announcement(message, &self.facts(chat), &actor, text, until))
    }

    fn announcement(
        &self,
        about: &Message,
        facts: &ChatFacts,
        who: &str,
        text: String,
        until: Until,
    ) -> Announcement {
        let title = match &facts.title {
            _ if !facts.is_group => who.to_owned(),
            Some(title) if !facts.is_request => title.clone(),
            title => format!("{who} in {}", title.as_deref().unwrap_or("a group")),
        };
        let body = if !self.app.stores.settings.get().notifications.show_preview {
            NEW_MESSAGE.to_owned()
        } else if facts.is_request {
            MESSAGE_REQUEST.to_owned()
        } else {
            text
        };
        Announcement {
            chat: about.conversation_id.clone(),
            title,
            body,
            about: about.id.clone(),
            until,
        }
    }

    fn read_to(&self, chat: &ConversationId, seq: Option<Seq>) -> Until {
        let read_to = self.app.stores.conversations.get().read_cursor(chat);
        Until::ReadTo { seq, read_to }
    }

    /// The rules that do not depend on what happened.
    fn is_wanted(&self, chat: &ConversationId, who: &ContactId, important: bool) -> bool {
        let stores = &self.app.stores;
        let settings = stores.settings.get().notifications;
        if !settings.enabled
            || settings.mode == NotificationMode::None
            || stores.ui.get().viewing(chat)
            || self.is_blocked(chat, who)
        {
            return false;
        }
        let is_quiet = {
            let muted = stores.local.get().conversation(chat).map(|l| l.muted);
            muted.is_some_and(|muted| is_muted(muted, self.app.runtime.now()))
                || self.spaces.get().data().in_muted_space(chat)
                || settings.mode == NotificationMode::Mentions && self.facts(chat).is_group
        };
        important || !is_quiet
    }

    /// Blocked people and groups are silent, whatever would let them through.
    fn is_blocked(&self, chat: &ConversationId, who: &ContactId) -> bool {
        let contacts = self.app.stores.contacts.get();
        let contact = |id: &str| -> Option<&Contact> {
            contacts.get(&ContactId::from(id)).map(AsRef::as_ref)
        };
        let conversations = self.app.stores.conversations.get();
        contacts.get(who).is_some_and(|c| c.blocked)
            || conversations
                .get(chat)
                .is_some_and(|chat| is_conversation_blocked(chat, &contact))
    }

    /// A chat not listed yet (a group's message can come before the group) is taken for a request,
    /// so that nothing of it is shown, and for what its id says it is.
    fn facts(&self, chat: &ConversationId) -> ChatFacts {
        let known = self.app.stores.conversations.get().get(chat).cloned();
        if let Some(known) = known {
            return ChatFacts {
                is_group: known.kind == ConversationKind::Group,
                title: clean(&known.title),
                is_request: self.app.request_state(chat) != MessageRequestState::Accepted,
            };
        }
        ChatFacts {
            is_group: matches!(chat.parts(), Some((ConversationKind::Group, _))),
            title: None,
            is_request: !self.app.stores.local.get().accepted_here(chat),
        }
    }

    /// Cleaned here too: a title or a line of plain text shows whatever is in it.
    fn name(&self, who: &ContactId) -> String {
        let stores = &self.app.stores;
        let known = stores.contacts.get().get(who).map(|c| c.name.clone());
        let known = known.or_else(|| {
            let session = stores.session.get();
            let me = session.me.as_ref().filter(|me| me.id == *who);
            me.map(|me| me.name.clone())
        });
        let known = known.and_then(|name| clean(&name));
        known.unwrap_or_else(|| UNKNOWN_CONTACT_NAME.to_owned())
    }

    /// The message in one line, with its spoilers hidden.
    fn text(&self, message: &Message) -> String {
        let text = message_summary(message, &|who| self.name(who), PollIcon::Shown);
        if text.is_empty() {
            return NEW_MESSAGE.to_owned();
        }
        let units = Utf16Text::new(&text);
        if units.len() <= MAX_TEXT {
            return text;
        }
        let end = units.snap(i64::try_from(MAX_TEXT - 1).unwrap_or(i64::MAX));
        format!("{}…", units.slice(0, end))
    }
}
