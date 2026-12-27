//! The rail, the list of chats and the account, kept up to date.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::is_muted;
use snowdrop_core::stores::spaces::Spaces;
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::{Row, TitleOrder, attention_of, conversation_rows};
use snowdrop_core::{Runtime, Store, Subscription, Timer};
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::MuteState;

use crate::account::Account;
use crate::hold::Hold;
use crate::look::Look;
use crate::rail::Rail;
use crate::row::ChatRow;
use crate::sections::{ChatList, ShownSection, archived_in, sections_of};
use crate::walk::{step, step_unread};

/// Many changes in a row are taken together: the parts change once, before the next frame.
pub struct Overview {
    pub rail: Store<Rail>,
    pub chats: Store<ChatList>,
    pub account: Store<Account>,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

impl fmt::Debug for Overview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Overview").finish_non_exhaustive()
    }
}

struct Inner {
    runtime: Runtime,
    stores: Stores,
    spaces: Store<Spaces>,
    order: Rc<TitleOrder>,
    demo: bool,
    hold: RefCell<Hold>,
    /// What to tell when it is time.
    parts: (Store<Rail>, Store<ChatList>, Store<Account>),
    due: Cell<bool>,
    /// Goes off when the next timed mute ends, which no store says.
    mute_end: RefCell<Option<Timer>>,
}

impl Overview {
    pub fn new(
        runtime: Runtime,
        stores: &Stores,
        spaces: &Store<Spaces>,
        order: Rc<TitleOrder>,
        demo: bool,
    ) -> Self {
        let mut hold = Hold::default();
        let (rail, chats, account) = {
            let look = Look::at(&runtime, stores, spaces);
            hold.follow(&look, &order);
            let place = stores.ui.get().place().clone();
            (
                Store::new(Rail::of(&look, &hold, &place)),
                Store::new(list(&look, &hold, stores, &order)),
                Store::new(Account::of(&look.session, demo)),
            )
        };
        let inner = Rc::new(Inner {
            runtime,
            stores: stores.clone(),
            spaces: spaces.clone(),
            order,
            demo,
            hold: RefCell::new(hold),
            parts: (rail.clone(), chats.clone(), account.clone()),
            due: Cell::new(false),
            mute_end: RefCell::default(),
        });
        inner.wait_for_mute_end();
        let watching = inner.watch();
        Self {
            rail,
            chats,
            account,
            inner,
            _watching: watching,
        }
    }

    /// Calls `see` with all of the stores.
    pub(crate) fn look<T>(&self, see: impl FnOnce(&Look<'_>, &TitleOrder) -> T) -> T {
        let Inner {
            runtime,
            stores,
            spaces,
            order,
            ..
        } = &*self.inner;
        see(&Look::at(runtime, stores, spaces), order)
    }

    /// The row of any chat, listed or not.
    pub fn row(&self, chat: &ConversationId) -> Option<ChatRow> {
        let Inner {
            runtime,
            stores,
            spaces,
            hold,
            ..
        } = &*self.inner;
        ChatRow::of(&Look::at(runtime, stores, spaces), &hold.borrow(), chat)
    }

    /// Shows what changed right now, for whoever has to see it on the screen at once.
    pub fn catch_up(&self) {
        self.inner.catch_up();
    }

    /// The chat below or above the open one in the list, unless there is no other.
    pub fn next_in_list(&self, forward: bool) -> Option<ConversationId> {
        self.catch_up();
        let chats = self.chats.get();
        let selected = chats.selected.as_ref();
        let next = step(&chats.order().collect::<Vec<_>>(), selected, forward);
        next.filter(|next| Some(*next) != selected).cloned()
    }

    /// The next chat with something new, in Home and then in every space, and round again. What
    /// is new is what arrived, also while the list keeps still.
    pub fn next_unread(&self, forward: bool) -> Option<(Place, ConversationId)> {
        let Inner {
            runtime,
            stores,
            spaces,
            order,
            ..
        } = &*self.inner;
        let look = Look::at(runtime, stores, spaces);
        let rows = conversation_rows(&look.conversations, look.local.conversations(), order);
        let split = stores.settings.get().appearance.split_home_by_type;
        let everywhere = std::iter::once(Place::Home)
            .chain(look.spaces.ordered_ids().cloned().map(Place::Space))
            .flat_map(|place| {
                let sections = sections_of(&place, &rows, &look.spaces, split);
                let chats = sections.into_iter().flat_map(|section| section.chats);
                chats.map(|chat| (place.clone(), chat)).collect::<Vec<_>>()
            })
            .collect();
        let ui = stores.ui.get();
        let current = ui.selected().map(|chat| (ui.place().clone(), chat.clone()));
        step_unread(everywhere, current.as_ref(), forward, |chat| {
            let marked = look.organisation(chat).marked_unread;
            attention_of(look.conversations.unread(chat), look.is_muted(chat), marked).is_needed()
        })
    }
}

impl Inner {
    fn watch(self: &Rc<Self>) -> Vec<Subscription> {
        let soon = || {
            let this = Rc::downgrade(self);
            move || with(&this, Self::update_soon)
        };
        // The hold must know what was there before the next change.
        let hold = || {
            let this = Rc::downgrade(self);
            move || {
                with(&this, |this| {
                    let look = Look::at(&this.runtime, &this.stores, &this.spaces);
                    this.hold.borrow_mut().follow(&look, &this.order);
                    drop(look);
                    this.update_soon();
                });
            }
        };
        let stores = &self.stores;
        vec![
            stores.conversations.subscribe(hold()),
            stores.session.subscribe(hold()),
            stores.contacts.subscribe(soon()),
            stores.local.subscribe(soon()),
            stores.typing.subscribe(soon()),
            stores.settings.subscribe(soon()),
            stores.ui.subscribe(soon()),
            self.spaces.subscribe(soon()),
        ]
    }

    fn update_soon(self: &Rc<Self>) {
        if !self.due.replace(true) {
            let this = Rc::downgrade(self);
            let update = async move { with(&this, Self::catch_up) };
            self.runtime.spawn(update).detach();
        }
    }

    fn catch_up(self: &Rc<Self>) {
        if self.due.replace(false) {
            self.update();
        }
    }

    fn update(self: &Rc<Self>) {
        let (rail, chats, account) = {
            let look = Look::at(&self.runtime, &self.stores, &self.spaces);
            let hold = self.hold.borrow();
            let place = self.stores.ui.get().place().clone();
            (
                Rail::of(&look, &hold, &place),
                list(&look, &hold, &self.stores, &self.order),
                Account::of(&look.session, self.demo),
            )
        };
        self.wait_for_mute_end();
        let (rail_now, chats_now, account_now) = &self.parts;
        put(rail_now, rail);
        put(chats_now, chats);
        put(account_now, account);
    }

    fn wait_for_mute_end(self: &Rc<Self>) {
        let now = self.runtime.now();
        let next = {
            let local = self.stores.local.get();
            let chats = local.conversations().values();
            chats
                .filter(|chat| is_muted(chat.muted, now))
                .filter_map(|chat| match chat.muted {
                    MuteState::Until(end) => u64::try_from(end - now).ok(),
                    _ => None,
                })
                .min()
        };
        let timer = next.map(|wait| {
            let this = Rc::downgrade(self);
            self.runtime.after(Duration::from_millis(wait), move || {
                with(&this, Self::update);
            })
        });
        self.mute_end.replace(timer);
    }
}

fn with(this: &Weak<Inner>, run: impl FnOnce(&Rc<Inner>)) {
    if let Some(this) = this.upgrade() {
        run(&this);
    }
}

fn put<T: PartialEq + 'static>(store: &Store<T>, now: T) {
    let same = *store.get() == now;
    if !same {
        store.update(|value| *value = now);
    }
}

fn list(look: &Look<'_>, hold: &Hold, stores: &Stores, order: &TitleOrder) -> ChatList {
    let ui = stores.ui.get();
    let place = ui.place().clone();
    let selected = ui.selected().cloned();
    let split = stores.settings.get().appearance.split_home_by_type;
    let rows: Vec<Row> = hold.rows(look, order);
    let needs_attention = |chat: &ConversationId| {
        let marked = look.organisation(chat).marked_unread;
        attention_of(hold.counted(look, chat), look.is_muted(chat), marked).is_needed()
    };
    let row = |chat: &ConversationId| ChatRow::of(look, hold, chat);
    let sections = sections_of(&place, &rows, &look.spaces, split);
    let archived = archived_in(&place, &rows, &look.spaces);
    let archive = (ui.archive_open_in() == Some(&place)).then_some(&archived);
    ChatList {
        ready: look.session.phase().is_synced(),
        busy: look.session.is_catching_up(),
        sections: sections
            .into_iter()
            .map(|section| ShownSection {
                rows: section
                    .visible(selected.as_ref(), needs_attention)
                    .filter_map(row)
                    .collect(),
                chats: section.chats.len(),
                id: section.id,
                title: section.title,
                collapsed: section.collapsed,
            })
            .collect(),
        archived: archived.len(),
        archive: archive.map(|chats| chats.iter().filter_map(row).collect()),
        place,
        selected,
    }
}
