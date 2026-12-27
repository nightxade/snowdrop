//! The rows of the open chat, kept up to date.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::Feature;
use snowdrop_core::stores::messages::Window;
use snowdrop_core::{Emitter, Store, Subscription, Timer};
use snowdrop_domain::group_messages::{GroupOptions, RenderItem, group_messages};
use snowdrop_domain::ids::{ContactId, ConversationId, MessageId};
use snowdrop_domain::message::SystemAction;
use snowdrop_domain::text::lowercase;
use snowdrop_domain::time::{DateFormat, format_clock};

use crate::look::Look;
use crate::message::{MessageRow, clock_of};

/// How often the times that count from now are looked at again.
const TICK: Duration = Duration::from_secs(60);

/// One row, by a name that it keeps when a message that was on its way gets its id.
#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    pub key: String,
    pub shows: Shows,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Shows {
    Day(String),
    /// Where the messages begin that are new.
    New,
    System(MessageId),
    /// `opens`: with the face and name of its author, unlike the ones after it.
    Message {
        id: MessageId,
        opens: bool,
    },
}

impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Line").finish_non_exhaustive()
    }
}

impl fmt::Debug for Shows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Day(_) => "Day",
            Self::New => "New",
            Self::System(_) => "System",
            Self::Message { .. } => "Message",
        })
    }
}

/// Something that happened in the chat, told in one line.
#[derive(Clone, PartialEq, Eq)]
pub struct SystemRow {
    pub text: String,
    pub icon: SystemIcon,
    pub button: Option<SystemButton>,
    pub clock: String,
}

impl fmt::Debug for SystemRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemRow")
            .field("icon", &self.icon)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemIcon {
    Safety,
    Pin,
    Timer,
    Joined,
    Left,
    Changed,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemButton {
    SafetyNumber(ContactId),
    /// `gone`: there is nothing left to go to, and the button says so.
    Message {
        id: MessageId,
        gone: bool,
    },
}

impl SystemIcon {
    /// By its button, or else by its words: Signal sends nothing but the text.
    fn of(text: &str, action: Option<&SystemAction>) -> Self {
        match action {
            Some(SystemAction::SafetyNumber { .. }) => return Self::Safety,
            Some(SystemAction::GoToMessage { .. }) => return Self::Pin,
            None => {}
        }
        let text = lowercase(text);
        let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
        if says(&["disappearing", "timer"]) {
            Self::Timer
        } else if says(&["joined", "added"]) {
            Self::Joined
        } else if says(&["left", "removed"]) {
            Self::Left
        } else if says(&["changed", "name"]) {
            Self::Changed
        } else {
            Self::Other
        }
    }
}

/// The messages of one chat, as far as they are loaded.
pub struct OpenChat {
    pub chat: ConversationId,
    pub lines: Store<Vec<Line>>,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

impl fmt::Debug for OpenChat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenChat").finish_non_exhaustive()
    }
}

struct Inner {
    app: Rc<Snowdrop>,
    dates: Rc<DateFormat>,
    chat: ConversationId,
    lines: Store<Vec<Line>>,
    changed: Emitter<()>,
    due: Cell<bool>,
    tick: RefCell<Option<Timer>>,
}

impl OpenChat {
    pub fn new(app: &Rc<Snowdrop>, dates: Rc<DateFormat>, chat: ConversationId) -> Self {
        let lines = Store::new(Vec::new());
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            dates,
            chat: chat.clone(),
            lines: lines.clone(),
            changed: Emitter::default(),
            due: Cell::new(false),
            tick: RefCell::default(),
        });
        inner.update();
        inner.wait_for_tick();
        let watching = inner.watch();
        Self {
            chat,
            lines,
            inner,
            _watching: watching,
        }
    }

    /// Calls `f` when what a row shows may be different, after the lines have changed.
    pub fn on_change(&self, f: impl Fn() + 'static) -> Subscription {
        self.inner.changed.subscribe(move |()| f())
    }

    /// What a message shows now, unless it is gone.
    pub fn message(&self, id: &MessageId, opens: bool) -> Option<MessageRow> {
        let inner = &self.inner;
        let messages = inner.app.stores.messages.get();
        let window = messages.window(&inner.chat)?;
        let message = window.message(id)?;
        let may = inner.app.permissions(message);
        let look = inner.look();
        let row = MessageRow::of(
            &look,
            &inner.dates,
            window,
            message,
            &may,
            inner.app.app().can(Feature::Stickers),
            opens,
        );
        let badges = inner.app.plugins.slots.badges_of(message);
        let row = row.with_badges(badges, &inner.dates.relative(message.sent_at, look.now));
        let ui = inner.app.stores.ui.get();
        let editing = ui.editing().filter(|editing| editing.message == *id);
        Some(match editing {
            Some(editing) => row.edited_in(editing.session),
            None => row,
        })
    }

    pub fn system(&self, id: &MessageId) -> Option<SystemRow> {
        let inner = &self.inner;
        let messages = inner.app.stores.messages.get();
        let window = messages.window(&inner.chat)?;
        let message = window.message(id)?;
        let look = inner.look();
        let knows_numbers = inner.app.app().can(Feature::SafetyNumbers);
        let text = message.system_text.as_ref().unwrap_or(&message.body);
        let action = message.system_action.as_ref();
        let button = action.and_then(|action| match action {
            SystemAction::SafetyNumber { contact_id } => {
                knows_numbers.then(|| SystemButton::SafetyNumber(contact_id.clone()))
            }
            SystemAction::GoToMessage { message_id } => Some(SystemButton::Message {
                gone: window.message(message_id).is_some_and(|m| m.deleted),
                id: message_id.clone(),
            }),
        });
        Some(SystemRow {
            icon: SystemIcon::of(text, action),
            text: text.clone(),
            button,
            clock: format_clock(message.sent_at, clock_of(&look), inner.dates.zone()),
        })
    }
}

impl Inner {
    fn look(&self) -> Look<'_> {
        Look::at(&self.app.app().runtime, &self.app.stores, &self.app.spaces)
    }

    fn watch(self: &Rc<Self>) -> Vec<Subscription> {
        let soon = || {
            let this = Rc::downgrade(self);
            move || with(&this, Self::update_soon)
        };
        let stores = &self.app.stores;
        vec![
            stores.messages.subscribe(soon()),
            stores.contacts.subscribe(soon()),
            stores.conversations.subscribe(soon()),
            stores.local.subscribe(soon()),
            stores.session.subscribe(soon()),
            stores.settings.subscribe(soon()),
            stores.ui.subscribe(soon()),
        ]
    }

    fn update_soon(self: &Rc<Self>) {
        if !self.due.replace(true) {
            let this = Rc::downgrade(self);
            let update = async move {
                with(&this, |this| {
                    this.due.set(false);
                    this.update();
                });
            };
            self.app.app().runtime.spawn(update).detach();
        }
    }

    fn update(&self) {
        let lines = {
            let stores = &self.app.stores;
            let messages = stores.messages.get();
            let session = stores.session.get();
            messages.window(&self.chat).map(|window| {
                let options = GroupOptions {
                    read_cursor: stores.ui.get().unread_marker(&self.chat),
                    self_id: session.self_id(),
                    ..GroupOptions::default()
                };
                lines_of(window, &options, &self.dates, &self.lines.get())
            })
        };
        let lines = lines.unwrap_or_default();
        let same = *self.lines.get() == lines;
        if !same {
            self.lines.update(|now| *now = lines);
        }
        self.changed.emit(&());
    }

    fn wait_for_tick(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let timer = self.app.app().runtime.after(TICK, move || {
            with(&this, |this| {
                this.wait_for_tick();
                this.changed.emit(&());
            });
        });
        self.tick.replace(Some(timer));
    }
}

fn with(this: &Weak<Inner>, run: impl FnOnce(&Rc<Inner>)) {
    if let Some(this) = this.upgrade() {
        run(&this);
    }
}

fn lines_of(
    window: &Window,
    options: &GroupOptions<'_>,
    dates: &DateFormat,
    before: &[Line],
) -> Vec<Line> {
    // A row that had a header keeps it when older messages come in above it, even of the same
    // author: without it the row would shrink, and what is being read would jump.
    let opened: HashSet<&str> = before
        .iter()
        .filter(|line| matches!(line.shows, Shows::Message { opens: true, .. }))
        .map(|line| line.key.as_str())
        .collect();
    let mut items = group_messages(window.messages(), options, dates.zone());
    // The first message loaded need not be the first of its day.
    if window.has_more_before && matches!(items.first(), Some(RenderItem::DayDivider { .. })) {
        items.remove(0);
    }
    let lines = items.into_iter().map(|item| match item {
        RenderItem::DayDivider { key, at } => Line {
            key,
            shows: Shows::Day(dates.day_divider(at)),
        },
        RenderItem::NewDivider { key, .. } => Line {
            key: key.to_owned(),
            shows: Shows::New,
        },
        RenderItem::System { key, id } => Line {
            key: key.to_owned(),
            shows: Shows::System(id.clone()),
        },
        RenderItem::Message {
            key,
            id,
            continuation,
            ..
        } => Line {
            key: key.to_owned(),
            shows: Shows::Message {
                id: id.clone(),
                opens: !continuation || opened.contains(key),
            },
        },
    });
    lines.collect()
}
