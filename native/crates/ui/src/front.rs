//! Dialogs in front of the rest: they take the keyboard, and go with Escape or a click beside
//! them.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::arrange::Scale;
use crate::behind::{Around, Behind};
use crate::modal::Dialog;
use crate::stage::{Place, Stage};

type TurnedAway = Box<dyn Fn(&Rc<Front>)>;

pub struct Front {
    scale: Scale,
    pub root: gtk::Box,
    stage: Stage,
    behind: Behind,
    /// The last is what the user sees. The others wait for it to go.
    open: RefCell<Vec<Open>>,
    /// The user turned away from the one they see.
    turned_away: TurnedAway,
}

struct Open {
    dialog: Rc<dyn Dialog>,
    /// What had the focus when another came over it.
    had_focus: glib::WeakRef<gtk::Widget>,
}

/// How what is in the settings opens a dialog over them.
#[derive(Clone, Default)]
pub struct Handle(pub Rc<RefCell<Weak<Front>>>);

impl Handle {
    pub fn open(&self, dialog: Rc<dyn Dialog>) {
        if let Some(front) = self.front() {
            front.add(dialog);
        }
    }

    /// Closes the one the user sees.
    pub fn close(&self) {
        if let Some(front) = self.front() {
            front.close();
        }
    }

    /// Where the keyboard goes on once all are closed, when what opened them is gone.
    pub fn go_back_to(&self, widget: &gtk::Widget) {
        if let Some(front) = self.front().filter(|front| front.current().is_some()) {
            front.behind.set_opener(widget);
        }
    }

    pub fn close_all(&self) {
        if let Some(front) = self.front() {
            front.clear();
        }
    }

    fn front(&self) -> Option<Rc<Front>> {
        self.0.borrow().upgrade()
    }
}

impl Front {
    pub fn new(
        around: &Around,
        behind: &impl IsA<gtk::Widget>,
        turned_away: impl Fn(&Rc<Self>) + 'static,
    ) -> Rc<Self> {
        let stage = Stage::default();
        let root = gtk::Box::builder()
            .css_classes(["modal-layer"])
            .visible(false)
            .build();
        root.append(&stage);
        let front = Rc::new(Self {
            scale: Rc::clone(&around.scale),
            root,
            stage,
            behind: Behind::new(around, behind),
            open: RefCell::default(),
            turned_away: Box::new(turned_away),
        });
        front.listen();
        front
    }

    pub fn current(&self) -> Option<Rc<dyn Dialog>> {
        self.open
            .borrow()
            .last()
            .map(|open| Rc::clone(&open.dialog))
    }

    /// In place of what is open.
    pub fn replace(self: &Rc<Self>, dialog: Rc<dyn Dialog>) {
        let gone = self.open.take();
        self.show(dialog, gone.is_empty());
    }

    /// Over what is open, which comes back after it.
    pub fn add(self: &Rc<Self>, dialog: Rc<dyn Dialog>) {
        let focus = self.root.root().and_then(|root| root.focus());
        if let Some(below) = self.open.borrow().last() {
            below.had_focus.set(focus.as_ref());
        }
        let is_first = self.open.borrow().is_empty();
        self.show(dialog, is_first);
    }

    fn show(self: &Rc<Self>, dialog: Rc<dyn Dialog>, is_first: bool) {
        if is_first {
            self.behind.note_opener();
        }
        let this = Rc::downgrade(self);
        dialog.frame().close.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.turn_away();
            }
        });
        self.stage(&*dialog);
        self.root.set_visible(true);
        let first = dialog.first();
        match first.downcast_ref::<gtk::Text>() {
            // Typing adds to what is there, as in any field.
            Some(text) => {
                text.grab_focus_without_selecting();
                text.set_position(-1);
            }
            None => drop(first.grab_focus()),
        }
        // Tab stays in the dialog.
        self.behind.cut_off();
        self.open.borrow_mut().push(Open {
            dialog,
            had_focus: glib::WeakRef::new(),
        });
    }

    fn stage(&self, dialog: &dyn Dialog) {
        self.stage.set_scale((self.scale)());
        let frame = dialog.frame();
        self.stage
            .show(Some(&frame.root), frame.size.width(), frame.place);
    }

    /// Closes the one the user sees.
    pub fn close(&self) {
        let gone = self.open.borrow_mut().pop();
        let Some(_gone) = gone else { return };
        let below = {
            let open = self.open.borrow();
            open.last()
                .map(|open| (Rc::clone(&open.dialog), open.had_focus.upgrade()))
        };
        let Some((dialog, had_focus)) = below else {
            self.leave();
            return;
        };
        self.stage(&*dialog);
        let back = had_focus.is_some_and(|widget| widget.is_sensitive() && widget.grab_focus());
        if !back {
            dialog.first().grab_focus();
        }
    }

    pub fn clear(&self) {
        if !self.open.take().is_empty() {
            self.leave();
        }
    }

    fn leave(&self) {
        self.behind.give_back();
        self.root.set_visible(false);
        self.stage.show(None, 0, Place::Middle);
    }

    /// The user turns away from the dialog, which goes unless it is busy.
    fn turn_away(self: &Rc<Self>) {
        let open = self.current();
        if !open.is_some_and(|dialog| dialog.is_busy() || dialog.turn_back()) {
            (self.turned_away)(self);
        }
    }

    fn listen(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| match this.upgrade() {
            Some(this) if key == gdk::Key::Escape => {
                this.turn_away();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.root.add_controller(keys);

        let click = gtk::GestureClick::new();
        let this = Rc::downgrade(self);
        click.connect_pressed(move |_, _, x, y| {
            let Some(this) = this.upgrade() else { return };
            let on = this.root.pick(x, y, gtk::PickFlags::DEFAULT);
            let beside = on.is_none_or(|on| on == this.root || on == this.stage);
            if beside && !this.behind.is_stray() {
                this.turn_away();
            }
        });
        self.root.add_controller(click);
    }
}
