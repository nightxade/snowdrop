//! The messages of a chat, as a list that keeps the reader's place.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::Feature;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::{Subscription, Timer};
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_list::{Align, List, RowKey};
use snowdrop_view::{Line, OpenChat, Opening, Position, Reading, Shows, pages_wanted};

use super::Here;
use super::lines::Row;
use crate::context::Context;
use crate::style::Mark;

/// How far below the top the new messages begin in a chat that opens there, in px at 100%.
const ABOVE_NEW: f64 = 48.0;
/// How long the message that was gone to stands out.
const FLASH: Duration = Duration::from_millis(1600);
/// Free below the newest message, in px at 100%.
const BELOW_LAST: f64 = 24.0;

pub struct Pane {
    pub root: gtk::ScrolledWindow,
    inner: Rc<Inner>,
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

struct Inner {
    here: Here,
    chat: OpenChat,
    list: List,
    /// The rows that have a widget.
    rows: RefCell<HashMap<RowKey, Rc<Row>>>,
    reading: Reading,
    /// It went to where it opens, which takes the first messages to be there.
    opened: Cell<bool>,
    /// It moved, and what follows from that is still to be done.
    moved: Cell<bool>,
    /// The message to go to, once it is loaded.
    target: RefCell<Option<MessageId>>,
    /// The row to show which one it is, once it is there, and until when one does.
    flash: RefCell<Option<RowKey>>,
    flashing: RefCell<Option<Timer>>,
}

impl Pane {
    pub fn new(context: &Context, id: &ConversationId) -> Self {
        let app = &context.app;
        let safety = app.app().can(Feature::SafetyNumbers);
        let inner = Rc::new_cyclic(|inner: &std::rc::Weak<Inner>| {
            let make = inner.clone();
            let list = List::new(move |key| {
                let inner = make.upgrade().expect("the list goes with the chat");
                inner.make_row(key)
            });
            list.hook("message-log");
            let reveal = inner.clone();
            Inner {
                here: Here {
                    context: context.clone(),
                    chat: id.clone(),
                    reveal: Rc::new(move |message| {
                        if let Some(inner) = reveal.upgrade() {
                            inner.reveal(message);
                        }
                    }),
                },
                chat: OpenChat::new(
                    app.app().runtime.clone(),
                    &app.stores,
                    &app.spaces,
                    Rc::clone(&context.dates),
                    safety,
                    id.clone(),
                ),
                reading: Reading::new(app, id.clone()),
                list,
                rows: RefCell::default(),
                opened: Cell::default(),
                moved: Cell::default(),
                target: RefCell::default(),
                flash: RefCell::default(),
                flashing: RefCell::default(),
            }
        });
        let label = format!("Messages in {}", context.title(id));
        crate::parts::name(&inner.list, &label);
        let root = gtk::ScrolledWindow::builder()
            .child(&inner.list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        root.hook("message-pane");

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
        let zoom = |s: &snowdrop_core::stores::settings::Settings| s.appearance.zoom;
        let zoomed = app.stores.settings.watch(zoom, move |zoom| {
            if let Some(this) = this.upgrade() {
                this.list.set_space_after(BELOW_LAST * zoom);
            }
        });
        inner.deselect_on_press();
        inner.update();
        Self {
            root,
            inner,
            _watching: vec![changed, zoomed],
        }
    }

    /// The text selected in one of the messages.
    pub fn selected(&self) -> Option<String> {
        let rows = self.inner.rows.borrow();
        rows.values().find_map(|row| row.selected())
    }
}

impl Inner {
    fn make_row(&self, key: &RowKey) -> gtk::Widget {
        let lines = self.chat.lines.get();
        let line = lines.iter().find(|line| line.key == **key);
        let line = line.expect("the list has the rows of the chat");
        let row = Rc::new(Row::new(&self.here, &self.chat, &line.shows));
        let root = row.root();
        self.rows.borrow_mut().insert(key.clone(), row);
        root
    }

    /// The rows are the ones there are now, and show what they say now.
    fn update(self: &Rc<Self>) {
        let lines = self.chat.lines.get();
        self.list.set_follows(self.window().at_present);
        self.list
            .set_rows(lines.iter().map(|line| line.key.as_str().into()).collect());
        if !lines.is_empty() && !self.opened.replace(true) {
            match Opening::of(&lines) {
                Opening::End => self.list.go_to_end(),
                Opening::New(key) => {
                    let above = ABOVE_NEW * self.zoom();
                    self.list.go_to(&key.as_str().into(), Align::Start(above));
                }
            }
        }
        self.go_to_target(&lines);
        let rows = self.rows.borrow();
        for line in lines.iter() {
            if let Some(row) = rows.get(line.key.as_str()) {
                row.draw(&self.chat, &line.shows);
            }
        }
        drop((lines, rows));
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

    fn zoom(&self) -> f64 {
        self.here.context.app.stores.settings.get().appearance.zoom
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
        let Loaded {
            at_present,
            more_before,
        } = self.window();
        let is_held = list.is_held();
        self.reading.moved_to(Position {
            follows: at_present && !is_held && list.is_near_end(),
            at_end: at_present && !is_held && list.is_at_end(),
        });
        let Some((upper, lower)) = list.rows_in_view() else {
            return;
        };
        let lines = self.chat.lines.get();
        let index = |key: &RowKey| lines.iter().position(|line| line.key == **key);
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

    // Going to a message

    /// Loads the history around the message first, if it is not there.
    fn reveal(self: &Rc<Self>, id: &MessageId) {
        self.target.replace(Some(id.clone()));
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
            if !found && this.target.borrow().as_ref() == Some(&id) {
                this.target.take();
                let message = "The original message isn't available on this device.";
                this.here.context.app.tell(ToastKind::Info, message);
            }
        };
        context.app.app().runtime.spawn(tell).detach();
    }

    fn go_to_target(self: &Rc<Self>, lines: &[Line]) -> bool {
        let key = {
            let target = self.target.borrow();
            let Some(target) = &*target else { return false };
            let line = lines.iter().find(|line| match &line.shows {
                Shows::Message { id, .. } | Shows::System(id) => id == target,
                _ => false,
            });
            let Some(line) = line else { return false };
            RowKey::from(line.key.as_str())
        };
        self.target.take();
        self.list.go_to(&key, Align::Center);
        self.flash.replace(Some(key));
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
