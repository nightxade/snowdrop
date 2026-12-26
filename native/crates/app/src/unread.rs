//! The unread total outside the window: on the tray icon, the taskbar and in the title.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_core::services::Stores;
use snowdrop_core::stores::local::Local;
use snowdrop_core::stores::views::{Attention, next_mute_end, total_unread};
use snowdrop_core::{Runtime, Subscription, Timer};
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::MuteState;

/// Short enough to feel live; a burst of messages, or marking a lot as read, is told once.
const SETTLE: Duration = Duration::from_millis(250);

struct Inner {
    runtime: Runtime,
    stores: Stores,
    tell: Box<dyn Fn(Attention)>,
    told: Cell<Option<Attention>>,
    soon: RefCell<Option<Timer>>,
    /// Goes off when the next timed mute ends, which changes the total with no store changing.
    mute_end: RefCell<Option<Timer>>,
}

/// Tells the unread total, now and whenever it changes, until dropped.
#[must_use = "dropping it stops the telling"]
pub struct UnreadTotal {
    _watching: [Subscription; 2],
}

impl fmt::Debug for UnreadTotal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnreadTotal").finish_non_exhaustive()
    }
}

/// What the total depends on of what the user set for each chat. Drafts change with every key and
/// pins never matter.
fn organisation(local: &Local) -> Vec<(ConversationId, bool, MuteState, bool)> {
    let chats = local.conversations().iter();
    chats
        .map(|(id, chat)| (id.clone(), chat.archived, chat.muted, chat.marked_unread))
        .filter(|(_, archived, muted, marked)| *archived || *marked || *muted != MuteState::Unmuted)
        .collect()
}

impl UnreadTotal {
    pub fn new(runtime: Runtime, stores: &Stores, tell: impl Fn(Attention) + 'static) -> Self {
        let inner = Rc::new(Inner {
            runtime,
            stores: stores.clone(),
            tell: Box::new(tell),
            told: Cell::default(),
            soon: RefCell::default(),
            mute_end: RefCell::default(),
        });
        inner.update();
        let (chats, set) = (Rc::clone(&inner), inner);
        Self {
            _watching: [
                stores.conversations.subscribe(move || chats.update_soon()),
                stores.local.watch(organisation, move |_| set.update_soon()),
            ],
        }
    }
}

impl Inner {
    fn after(self: &Rc<Self>, delay: Duration, then: fn(&Rc<Self>)) -> Timer {
        let this: Weak<Self> = Rc::downgrade(self);
        self.runtime.after(delay, move || {
            if let Some(this) = this.upgrade() {
                then(&this);
            }
        })
    }

    fn update_soon(self: &Rc<Self>) {
        if self.soon.borrow().is_none() {
            let timer = self.after(SETTLE, |this| {
                this.soon.take();
                this.update();
            });
            self.soon.replace(Some(timer));
        }
    }

    fn update(self: &Rc<Self>) {
        let now = self.runtime.now();
        let (total, mute_end) = {
            let conversations = self.stores.conversations.get();
            let local = self.stores.local.get();
            let local = local.conversations();
            let chats = conversations.all().map(|chat| &chat.id);
            (
                total_unread(&conversations, local, chats, now),
                next_mute_end(local, now),
            )
        };
        let wait = mute_end.and_then(|at| u64::try_from(at - now).ok());
        let timer = wait.map(|ms| self.after(Duration::from_millis(ms), Self::update));
        self.mute_end.replace(timer);
        let same = |told: Attention| (told.count, told.mentions) == (total.count, total.mentions);
        if !self.told.get().is_some_and(same) {
            self.told.set(Some(total));
            (self.tell)(total);
        }
    }
}
