//! The messages of a chat, as a list that keeps the reader's place.

mod roving;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::{ToastKind, Ui};
use snowdrop_core::{Subscription, Timer};
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_list::{Align, List, RowKey};
use snowdrop_view::compose::EditGuard;
use snowdrop_view::{
    Announcer, Around, Divider, Goal, Line, OpenChat, Opening, Pills, Position, Reading, Shows,
    Start, began_to_send, pages_wanted,
};

use super::lines::Row;
use super::pills::{Floating, Presses};
use super::start::Top;
use super::{Here, Rows};
use crate::context::{Context, scale};
use crate::parts::scrolling;
use crate::style::Mark;

/// How far below the top the new messages begin in a chat that opens there, in px at any
/// zoom.
const ABOVE_NEW: Align = Align::Start(48.0);
/// How long the message that was gone to stands out.
const FLASH: Duration = Duration::from_millis(1600);
/// Free below the newest message, in px at 100%.
const BELOW_LAST: f64 = 24.0;

/// The row above the first message.
const TOP: &str = "top";

pub struct Pane {
    pub root: gtk::Overlay,
    inner: Rc<Inner>,
    _announcer: Announcer,
    _guard: EditGuard,
    _watching: Vec<Subscription>,
}

/// What of the chat is loaded.
#[derive(Default)]
struct Loaded {
    /// To the newest message.
    at_present: bool,
    /// There are older ones.
    more_before: bool,
}

/// What a message does when the list comes to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrival {
    /// It is only shown.
    Shown,
    /// It has the focus.
    Focused,
    /// It has the focus, and stands out for a moment.
    StandsOut,
}

struct Inner {
    here: Here,
    chat: OpenChat,
    list: List,
    /// The rows that have a widget.
    rows: RefCell<HashMap<RowKey, Rc<Row>>>,
    /// As they were drawn last.
    drawn: RefCell<Vec<Line>>,
    reading: Reading,
    around: Around,
    /// It went to where it opens, which takes the first messages to be there.
    opened: Cell<bool>,
    /// It moved, and what follows from that is still to be done.
    moved: Cell<bool>,
    /// The message to go to, once it is loaded, and whether it then stands out.
    target: RefCell<Option<(MessageId, Arrival)>>,
    /// The row to show which one it is, once it is there, and until when one does.
    flash: RefCell<Option<RowKey>>,
    flashing: RefCell<Option<Timer>>,
    /// The message Tab comes to.
    current: RefCell<Option<RowKey>>,
    /// The one that is to have the focus once it is there.
    wanted: RefCell<Option<RowKey>>,
}

impl Pane {
    pub fn new(context: &Context, id: &ConversationId) -> Self {
        let app = &context.app;
        let inner = Rc::new_cyclic(|inner: &std::rc::Weak<Inner>| {
            let make = inner.clone();
            let list = List::new(move |key| {
                let inner = make.upgrade().expect("the list goes with the chat");
                inner.make_row(key)
            });
            list.hook("message-log");
            Inner {
                here: Here {
                    context: context.clone(),
                    chat: id.clone(),
                    rows: Rc::new(inner.clone()),
                    edited: Rc::default(),
                },
                chat: OpenChat::new(app, Rc::clone(&context.dates), id.clone()),
                drawn: RefCell::default(),
                reading: Reading::new(app, id.clone()),
                around: Around::new(app, Rc::clone(&context.dates), id.clone()),
                list,
                rows: RefCell::default(),
                opened: Cell::default(),
                moved: Cell::default(),
                target: RefCell::default(),
                flash: RefCell::default(),
                flashing: RefCell::default(),
                current: RefCell::default(),
                wanted: RefCell::default(),
            }
        });
        let label = format!("Messages in {}", context.title(id));
        crate::parts::name(&inner.list, &label);
        let scroller = scrolling()
            .child(&inner.list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let floating = Floating::new(inner.presses());
        let root = gtk::Overlay::builder().child(&scroller).build();
        root.add_overlay(&floating.news);
        root.add_overlay(&floating.latest);
        root.hook("message-pane");
        let list = inner.list.clone();
        let announcer = Announcer::new(app, id.clone(), move |text| {
            list.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        });
        let pills = inner.around.pills.watch(Pills::clone, move |now| {
            floating.draw(now);
        });

        let this = Rc::downgrade(&inner);
        inner.list.connect_moved(move |_| {
            if let Some(this) = this.upgrade() {
                this.moved_soon();
            }
        });
        let this = Rc::downgrade(&inner);
        let changed = inner.chat.on_change(move || {
            if let Some(this) = this.upgrade() {
                this.update();
            }
        });
        let this = Rc::downgrade(&inner);
        let scaled = app.stores.settings.watch(scale, move |scale| {
            if let Some(this) = this.upgrade() {
                this.list.set_space_after(BELOW_LAST * scale);
            }
        });
        let of = inner.list.downgrade();
        let clock = app.stores.settings.watch(
            |settings: &Settings| settings.appearance.clock24h,
            move |is_24h| {
                if let Some(list) = of.upgrade() {
                    list.mark("clock12", !is_24h);
                }
            },
        );
        let this = Rc::downgrade(&inner);
        let chat = id.clone();
        let written = move |ui: &Ui| {
            let answered = ui.reply(&chat).map(|reply| reply.to.clone());
            (
                answered,
                ui.editing().map(|editing| editing.message.clone()),
            )
        };
        let writing = app.stores.ui.watch(written, move |_| {
            if let Some(this) = this.upgrade() {
                this.rows.borrow().values().for_each(|row| row.refresh());
            }
        });
        inner.deselect_on_press();
        inner.listen();
        inner.update();
        Self {
            root,
            inner,
            _announcer: announcer,
            _guard: EditGuard::new(app, id),
            _watching: vec![changed, scaled, clock, pills, writing],
        }
    }

    pub fn here(&self) -> &Here {
        &self.inner.here
    }

    pub fn rows(&self) -> Rc<dyn Rows> {
        Rc::clone(&self.inner.here.rows)
    }

    /// The text selected in one of the messages.
    pub fn selected(&self) -> Option<String> {
        let rows = self.inner.rows.borrow();
        rows.values().find_map(|row| row.selected())
    }
}

impl Inner {
    fn presses(self: &Rc<Self>) -> Presses {
        let does = |run: fn(&Rc<Self>)| -> Rc<dyn Fn()> {
            let this = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(this) = this.upgrade() {
                    run(&this);
                }
            })
        };
        Presses {
            go_to_news: does(Self::go_to_news),
            mark_read: does(|this| this.around.mark_read()),
            go_to_latest: does(|this| {
                this.go_to_latest(false);
                this.here.context.chat.focus_below();
            }),
        }
    }

    fn make_row(&self, key: &RowKey) -> gtk::Widget {
        if &**key == TOP {
            let top = Top::new(&self.here.context.portraits);
            if let Some(start) = self.start() {
                top.draw(&start);
            }
            let row = Rc::new(Row::Top(top));
            let root = row.root();
            self.rows.borrow_mut().insert(key.clone(), row);
            return root;
        }
        let lines = self.chat.lines.get();
        let line = lines.iter().find(|line| line.key == **key);
        let line = line.expect("the list has the rows of the chat");
        let row = Rc::new(Row::new(&self.here, &self.chat, &line.shows));
        let root = row.root();
        self.rows.borrow_mut().insert(key.clone(), row);
        root
    }

    fn start(&self) -> Option<Start> {
        Start::of(&self.here.context.app, &self.here.chat)
    }

    /// The rows are the ones there are now, and show what they say now.
    fn update(self: &Rc<Self>) {
        let lines = self.chat.lines.get();
        let at_present = self.window().at_present;
        self.list.set_follows(at_present);
        let keys = std::iter::once(TOP).chain(lines.iter().map(|line| line.key.as_str()));
        self.list.set_rows(keys.map(RowKey::from).collect());
        self.settle(&self.drawn.borrow(), &lines);
        let sends = began_to_send(&self.drawn.borrow(), &lines);
        if at_present && sends {
            self.list.go_to_end();
        }
        if !lines.is_empty() && !self.opened.replace(true) {
            match Opening::of(&lines) {
                Opening::End => self.list.go_to_end(),
                Opening::New(key) => self.list.go_to(&key.into(), ABOVE_NEW),
            }
        }
        self.go_to_target(&lines);
        let rows = self.rows.borrow();
        for line in lines.iter() {
            if let Some(row) = rows.get(line.key.as_str()) {
                row.draw(&self.chat, &line.shows);
            }
        }
        if let (Some(Row::Top(top)), Some(start)) = (rows.get(TOP).map(AsRef::as_ref), self.start())
        {
            top.draw(&start);
        }
        drop(rows);
        self.drawn.replace(lines.clone());
        drop(lines);
        // Pages may have come, or become possible to ask for, without any row moving.
        self.moved_soon();
    }

    fn window(&self) -> Loaded {
        let messages = self.here.context.app.stores.messages.get();
        let window = messages.window(&self.here.chat).filter(|w| w.loaded);
        window.map_or_else(Loaded::default, |w| Loaded {
            at_present: w.at_present,
            more_before: w.has_more_before,
        })
    }

    /// Not while the list is being laid out: what follows changes other parts of the window.
    fn moved_soon(self: &Rc<Self>) {
        if !self.moved.replace(true) {
            let this = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(this) = this.upgrade() {
                    this.moved.set(false);
                    this.moved();
                }
            });
        }
    }

    fn moved(self: &Rc<Self>) {
        let list = &self.list;
        self.show_which();
        self.rows
            .borrow_mut()
            .retain(|key, _| list.row(key).is_some());
        self.mark_current();
        self.give_focus();
        let Loaded {
            at_present,
            more_before,
        } = self.window();
        let is_held = list.is_held();
        let position = Position {
            follows: at_present && !is_held && list.is_following(),
            at_end: at_present && !is_held && list.is_at_end(),
            far: self.is_far_from_end(),
            divider: self.divider(),
        };
        self.reading.moved_to(position);
        self.around.moved_to(position);
        let Some((upper, lower)) = list.rows_in_view() else {
            return;
        };
        let lines = self.chat.lines.get();
        let index = |key: &RowKey| match &**key {
            TOP => Some(0),
            key => lines.iter().position(|line| line.key == key),
        };
        let (Some(top), Some(bottom)) = (index(&upper), index(&lower)) else {
            return;
        };
        let (before, after) = pages_wanted(top, bottom, lines.len());
        drop(lines);
        let history = &self.here.context.app.history;
        let runtime = &self.here.context.app.app().runtime;
        // A list that is held where it opened stays there until the reader moves it.
        if before && more_before && !is_held {
            runtime.spawn(history.load_older(&self.chat.chat)).detach();
        }
        if after && !at_present {
            runtime.spawn(history.load_newer(&self.chat.chat)).detach();
        }
    }

    fn is_far_from_end(&self) -> bool {
        let scroll = self.list.vadjustment();
        scroll.is_some_and(|s| s.upper() - s.page_size() - s.value() > s.page_size())
    }

    /// Where the row is with which the new messages begin.
    fn divider(&self) -> Option<Divider> {
        let lines = self.chat.lines.get();
        let at = lines.iter().position(|line| line.shows == Shows::New)?;
        let place = self
            .list
            .row(&lines[at].key.as_str().into())
            .filter(WidgetExt::is_mapped)
            .and_then(|row| row.compute_bounds(&self.list));
        if let Some(place) = place {
            #[allow(clippy::cast_precision_loss, reason = "the height of a window")]
            let height = self.list.height() as f32;
            return Some(if place.y() + place.height() < 0.0 {
                Divider::Above
            } else if place.y() > height {
                Divider::Below
            } else {
                Divider::Visible
            });
        }
        // It is too far away to have a widget.
        let (first, _) = self.list.rows_in_view()?;
        let first = lines.iter().position(|line| line.key == *first);
        Some(if first.is_some_and(|first| at < first) {
            Divider::Above
        } else {
            Divider::Below
        })
    }

    // Going to a message

    /// `focuses` gives the newest message the focus.
    fn go_to_latest(self: &Rc<Self>, focuses: bool) {
        if self.window().at_present {
            self.arrive_at_latest(focuses);
            return;
        }
        let context = &self.here.context;
        let load = context.app.history.jump_to_present(&self.here.chat);
        let this = Rc::downgrade(self);
        let go = async move {
            load.await;
            if let Some(this) = this.upgrade() {
                this.update();
                this.arrive_at_latest(focuses);
            }
        };
        context.app.app().runtime.spawn(go).detach();
    }

    fn arrive_at_latest(self: &Rc<Self>, focuses: bool) {
        self.list.go_to_end();
        if focuses {
            self.focus_newest();
        }
        self.around.went_to_latest();
        self.moved_soon();
    }

    fn go_to_news(self: &Rc<Self>) {
        match self.around.goal() {
            Goal::Present => self.go_to_latest(false),
            Goal::Divider => {
                let lines = self.chat.lines.get();
                let new = lines.iter().find(|line| line.shows == Shows::New);
                if let Some(new) = new {
                    self.list.glide_to(&new.key.as_str().into(), ABOVE_NEW);
                }
            }
            Goal::FirstUnread => self.go_to_first_unread(),
        }
    }

    fn go_to_first_unread(self: &Rc<Self>) {
        let app = &self.here.context.app;
        let chat = &self.here.chat;
        let Some(marker) = app.stores.ui.get().unread_marker(chat) else {
            return;
        };
        let me = app.stores.session.get().self_id().cloned();
        let jump = app.history.jump_to_first_unread(chat, marker, me);
        let this = Rc::downgrade(self);
        let go = async move {
            if let (Some(id), Some(this)) = (jump.await, this.upgrade()) {
                this.target.replace(Some((id, Arrival::Shown)));
                this.go_to_target(&this.chat.lines.get());
            }
        };
        app.app().runtime.spawn(go).detach();
    }

    /// Loads the history around the message first, if it is not there.
    fn reveal(self: &Rc<Self>, id: &MessageId) {
        self.travel_to(id, Arrival::StandsOut);
    }

    /// Goes to a message without those in between, which need not be loaded.
    fn travel_to(self: &Rc<Self>, id: &MessageId, arrival: Arrival) {
        self.target.replace(Some((id.clone(), arrival)));
        if self.go_to_target(&self.chat.lines.get()) {
            return;
        }
        let context = &self.here.context;
        let jump = context.app.history.jump_to(&self.here.chat, id);
        let (this, id) = (Rc::downgrade(self), id.clone());
        let tell = async move {
            let found = jump.await;
            let Some(this) = this.upgrade() else { return };
            // Unless the user went on to another one meanwhile.
            let is_latest = this.target.borrow().as_ref().is_some_and(|t| t.0 == id);
            if !found && is_latest {
                this.target.take();
                let message = "The original message isn't available on this device.";
                this.here.context.app.tell(ToastKind::Info, message);
            }
        };
        context.app.app().runtime.spawn(tell).detach();
    }

    fn go_to_target(self: &Rc<Self>, lines: &[Line]) -> bool {
        let (key, arrival) = {
            let target = self.target.borrow();
            let Some((target, arrival)) = &*target else {
                return false;
            };
            let line = lines.iter().find(|line| match &line.shows {
                Shows::Message { id, .. } | Shows::System(id) => id == target,
                _ => false,
            });
            let Some(line) = line else { return false };
            (RowKey::from(line.key.as_str()), *arrival)
        };
        self.target.take();
        // Not in a chat that opens, or among messages that were loaded for this.
        let was_there = self.drawn.borrow().iter().any(|line| line.key == *key);
        if was_there {
            self.list.glide_to(&key, Align::Center);
        } else {
            self.list.go_to(&key, Align::Center);
        }
        if arrival != Arrival::Shown {
            self.set_current(Some(key.clone()));
            self.wanted.replace(Some(key.clone()));
        }
        self.flash
            .replace((arrival == Arrival::StandsOut).then_some(key));
        self.moved_soon();
        true
    }

    /// Lets the row that was gone to stand out for a moment.
    fn show_which(self: &Rc<Self>) {
        let row = {
            let flash = self.flash.borrow();
            flash.as_ref().and_then(|key| self.list.row(key))
        };
        let Some(row) = row else { return };
        self.flash.take();
        for row in self.rows.borrow().values() {
            row.root().mark("flash", false);
        }
        row.mark("flash", true);
        let runtime = &self.here.context.app.app().runtime;
        let timer = runtime.after(FLASH, move || row.mark("flash", false));
        self.flashing.replace(Some(timer));
    }

    /// A press ends what was selected, in whatever message that was.
    fn deselect_on_press(self: &Rc<Self>) {
        let press = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let this = Rc::downgrade(self);
        press.connect_pressed(move |_, _, _, _| {
            if let Some(this) = this.upgrade() {
                this.rows.borrow().values().for_each(|row| row.deselect());
            }
        });
        self.list.add_controller(press);
    }
}
