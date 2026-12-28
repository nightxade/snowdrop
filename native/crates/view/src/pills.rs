//! What floats over an open chat: how many messages are new above, and the way to the latest.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;

use snowdrop_core::{Store, Subscription};
use snowdrop_domain::group_messages::message_key;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::time::{DateFormat, format_clock};
use snowdrop_domain::{ConversationId, Seq};
use snowdrop_theme::engine::Shell;

use crate::look::Look;
use crate::message::clock_of;
use crate::reading::{Divider, Position};

/// More are "99+".
const MOST: u32 = 99;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pills {
    /// Leads to where the new messages begin.
    pub news: Option<String>,
    /// Leads to the end.
    pub latest: Option<Latest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Latest {
    pub label: String,
    pub has_news: bool,
}

/// Where a press on the news goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Divider,
    /// It is not loaded yet.
    FirstUnread,
    /// The older ones were marked as read: what is new now is at the end.
    Present,
}

pub struct Around {
    pub pills: Store<Pills>,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

impl fmt::Debug for Around {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Around").finish_non_exhaustive()
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    pills: Store<Pills>,
    dates: Rc<DateFormat>,
    /// Not known before the messages are laid out.
    position: Cell<Option<Position>>,
    /// What was unread when the chat was opened counts until the reader has seen where it begins.
    opened_with: u32,
    seen: Cell<bool>,
    /// Marked as read, and that has not come through.
    dismissed: Cell<bool>,
    /// Marked as read once: what counts from then on is what is unread.
    released: Cell<bool>,
    /// Something of someone else's arrived below.
    below: Cell<bool>,
    /// The messages last looked at, if they reached to the newest one.
    shown: RefCell<Option<HashSet<String>>>,
}

impl Around {
    pub fn new(app: &Rc<Snowdrop>, dates: Rc<DateFormat>, chat: ConversationId) -> Self {
        let pills = Store::new(Pills::default());
        let opened_with = app.stores.conversations.get().unread(&chat).count;
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            chat,
            pills: pills.clone(),
            dates,
            position: Cell::default(),
            opened_with,
            seen: Cell::default(),
            dismissed: Cell::default(),
            released: Cell::default(),
            below: Cell::default(),
            shown: RefCell::default(),
        });
        let update = || {
            let inner = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = inner.upgrade() {
                    inner.update();
                }
            }
        };
        let look = Rc::downgrade(&inner);
        let stores = &app.stores;
        let watching = vec![
            stores.messages.subscribe(move || {
                if let Some(inner) = look.upgrade() {
                    inner.look_below();
                    inner.update();
                }
            }),
            stores.conversations.subscribe(update()),
            stores.settings.subscribe(update()),
            stores.ui.subscribe(update()),
        ];
        inner.look_below();
        inner.update();
        Self {
            pills,
            inner,
            _watching: watching,
        }
    }

    pub fn moved_to(&self, position: Position) {
        let inner = &self.inner;
        if inner.position.replace(Some(position)) == Some(position) {
            return;
        }
        if position.divider == Some(Divider::Visible) {
            inner.seen.set(true);
        }
        if position.follows {
            inner.below.set(false);
        }
        inner.update();
    }

    /// The reader was taken to the end.
    pub fn went_to_latest(&self) {
        self.inner.below.set(false);
        self.inner.update();
    }

    pub fn goal(&self) -> Goal {
        if self.inner.released.get() {
            Goal::Present
        } else if self.inner.divider().is_some() {
            Goal::Divider
        } else {
            Goal::FirstUnread
        }
    }

    /// The divider stays where it is: the reader keeps their place.
    pub fn mark_read(&self) {
        let inner = &self.inner;
        inner.dismissed.set(true);
        inner.released.set(true);
        inner.app.act(Action::MarkRead(inner.chat.clone()));
        inner.update();
    }
}

impl Inner {
    /// Whether a message of someone else's came in at the end while the reader is further up.
    fn look_below(&self) {
        let now = {
            let messages = self.app.stores.messages.get();
            let window = messages.window(&self.chat);
            window.filter(|w| w.loaded && w.at_present).map(|window| {
                let keys = window.messages().iter().map(|m| message_key(m).to_owned());
                let last = window.messages().last().cloned();
                (keys.collect::<HashSet<_>>(), last)
            })
        };
        let Some((keys, last)) = now else {
            self.shown.take();
            self.below.set(false);
            return;
        };
        let before = self.shown.replace(Some(keys));
        let shown = self.shown.borrow();
        let is_same_list = before
            .as_ref()
            .zip(shown.as_ref())
            .is_some_and(|(before, now)| !before.is_disjoint(now));
        if !is_same_list {
            self.below.set(false);
            return;
        }
        let session = self.app.stores.session.get();
        let is_news = last.is_some_and(|m| {
            m.kind == MessageKind::Normal
                && !m.id.is_pending()
                && session.self_id() != Some(&m.author_id)
                && before.is_some_and(|before| !before.contains(message_key(&m)))
        });
        if is_news && !self.position.get().is_some_and(|p| p.follows) {
            self.below.set(true);
        }
    }

    fn update(&self) {
        let unread = {
            let conversations = self.app.stores.conversations.get();
            conversations.unread(&self.chat).count
        };
        if unread == 0 {
            self.dismissed.set(false);
        }
        let pills = Pills {
            news: self.news(unread),
            latest: self.latest(unread),
        };
        if *self.pills.get() != pills {
            self.pills.update(|now| *now = pills);
        }
    }

    fn news(&self, unread: u32) -> Option<String> {
        let marker = self.app.stores.ui.get().unread_marker(&self.chat)?;
        self.position.get()?;
        let divider = self.divider();
        let is_out_of_sight = matches!(divider, None | Some(Divider::Above));
        let counts_from_opening = !self.seen.get() && !self.released.get();
        let count = if counts_from_opening {
            unread.max(self.opened_with)
        } else {
            unread
        };
        if self.dismissed.get() || count == 0 || !is_out_of_sight {
            return None;
        }
        if self.is_boxed() {
            return Some(format!("[{} new ↓]", counted(count)));
        }
        let since = divider
            .filter(|_| !self.released.get())
            .and_then(|_| self.first_after(marker));
        let since = since.map_or_else(String::new, |clock| format!(" since {clock}"));
        Some(format!("{}{since}", new_messages(count)))
    }

    /// When the first message came that is new.
    fn first_after(&self, marker: Seq) -> Option<String> {
        let messages = self.app.stores.messages.get();
        let session = self.app.stores.session.get();
        let first = messages.window(&self.chat)?.messages().iter().find(|m| {
            m.kind == MessageKind::Normal
                && m.seq.is_some_and(|seq| seq > marker)
                && session.self_id() != Some(&m.author_id)
        })?;
        let look = Look::at(&self.app.app().runtime, &self.app.stores, &self.app.spaces);
        Some(format_clock(
            first.sent_at,
            clock_of(&look),
            self.dates.zone(),
        ))
    }

    /// Then there is room for a few words only.
    fn is_boxed(&self) -> bool {
        self.app.stores.settings.get().appearance.shell == Shell::Tui
    }

    fn divider(&self) -> Option<Divider> {
        self.position.get()?.divider
    }

    fn latest(&self, unread: u32) -> Option<Latest> {
        let at_present = {
            let messages = self.app.stores.messages.get();
            messages.window(&self.chat).filter(|w| w.loaded)?.at_present
        };
        let position = self.position.get().unwrap_or_default();
        if at_present && !position.far && !self.below.get() {
            return None;
        }
        let count = if position.follows { 0 } else { unread };
        let label = match (self.is_boxed(), count) {
            (true, 0) => "[latest ↓]".to_owned(),
            (true, count) => format!("[{} new ↓]", counted(count)),
            (false, 0) => "Jump to latest".to_owned(),
            (false, count) => new_messages(count),
        };
        Some(Latest {
            label,
            has_news: count > 0,
        })
    }
}

fn counted(count: u32) -> String {
    if count > MOST {
        format!("{MOST}+")
    } else {
        count.to_string()
    }
}

fn new_messages(count: u32) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} new message{plural}", counted(count))
}
