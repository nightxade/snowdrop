//! What can be done with a message where it stands: with its bar, its menu, and its keys.
//!
//! The keyboard goes from message to message. Enter goes into one, to its buttons, and Escape back
//! out of it; before that Tab passes them by.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_domain::MessageId;
use snowdrop_view::menu::message_menu;
use snowdrop_view::{HoverBar, Stroke, quick_delete};

use super::Here;
use super::bar::{Bar, is_quick_delete};
use crate::menu::{self, Menu};
use crate::style::Mark;

/// How far the bar stands out above the message, and stays away from its end, in px at 100%.
const ABOVE: f64 = 16.0;
const FROM_END: f64 = 16.0;

pub struct AtHand(Rc<Inner>);

struct Inner {
    here: Here,
    /// What has the focus when the message has it.
    row: gtk::Overlay,
    id: RefCell<Option<MessageId>>,
    /// The pointer is on it.
    hovered: Cell<bool>,
    /// The keyboard is among its buttons.
    entered: Cell<bool>,
    /// Its menu is open, from a right click or a key.
    menu_open: Cell<bool>,
    bar: RefCell<Option<Bar>>,
}

impl AtHand {
    pub fn new(here: &Here, row: &gtk::Overlay) -> Self {
        let inner = Rc::new(Inner {
            here: here.clone(),
            row: row.clone(),
            id: RefCell::default(),
            hovered: Cell::default(),
            entered: Cell::default(),
            menu_open: Cell::default(),
            bar: RefCell::default(),
        });
        inner.place_bar();
        inner.follow_pointer();
        inner.follow_focus();
        inner.listen();
        let this = Rc::downgrade(&inner);
        menu::on_right_click(row, &here.context, move |_| match this.upgrade() {
            Some(this) => this.own_menu(),
            None => Menu::new("", Vec::new()),
        });
        Self(inner)
    }

    /// The message it is about, which is known by another id once it is sent.
    pub fn is_about(&self, id: &MessageId) {
        self.0.id.replace(Some(id.clone()));
        self.refresh();
    }

    /// What can be done may have changed, or what there is to go to in the message.
    pub fn refresh(&self) {
        self.0.refresh();
    }
}

impl Inner {
    fn id(&self) -> Option<MessageId> {
        self.id.borrow().clone()
    }

    fn entries(&self, label: &str) -> Menu {
        let app = &self.here.context.app;
        let entries = self.id().map(|id| message_menu(app, &self.here.chat, &id));
        Menu::new(label, entries.unwrap_or_default())
    }

    /// The bar makes way for it.
    fn own_menu(self: &Rc<Self>) -> Menu {
        let menu = self.entries("Message actions");
        self.menu_open.set(!menu.entries.is_empty());
        self.refresh();
        let this = Rc::downgrade(self);
        menu.once_closed(move || {
            if let Some(this) = this.upgrade() {
                this.menu_open.set(false);
                this.refresh();
            }
        })
    }

    /// The one the last button of the bar opens, which keeps the bar there.
    fn more_menu(self: &Rc<Self>) -> Menu {
        let set_open = |this: &Rc<Self>, open| {
            if let Some(bar) = &*this.bar.borrow() {
                bar.set_more_open(open);
            }
        };
        let menu = self.entries("More message actions");
        set_open(self, !menu.entries.is_empty());
        let this = Rc::downgrade(self);
        menu.once_closed(move || {
            if let Some(this) = this.upgrade() {
                set_open(&this, false);
                this.refresh();
            }
        })
    }

    fn place_bar(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.row.connect_get_child_position(move |row, bar| {
            let this = this.upgrade()?;
            let zoom = this.here.context.app.stores.settings.get().appearance.zoom;
            #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
            let px = |at_100: f64| (at_100 * zoom).round() as i32;
            let (_, size) = bar.preferred_size();
            let x = row.width() - px(FROM_END) - size.width();
            Some(gdk::Rectangle::new(
                x.max(0),
                -px(ABOVE),
                size.width(),
                size.height(),
            ))
        });
    }

    // Whether there is a bar

    fn focus(&self) -> Option<gtk::Widget> {
        let window = self.row.root().and_downcast::<gtk::Window>()?;
        gtk::prelude::GtkWindowExt::focus(&window)
    }

    /// The focus is on something in the message.
    fn has_focus_inside(&self) -> bool {
        self.focus()
            .is_some_and(|focus| focus.is_ancestor(&self.row))
    }

    /// What is being written answers it.
    fn is_answered(&self) -> bool {
        let ui = self.here.context.app.stores.ui.get();
        let id = self.id.borrow();
        ui.reply(&self.here.chat).map(|reply| &reply.to) == id.as_ref()
    }

    fn refresh(self: &Rc<Self>) {
        let more_open = self.bar.borrow().as_ref().is_some_and(Bar::is_more_open);
        let inside = self.has_focus_inside();
        let entered = self.entered.get();
        let active = self.hovered.get()
            || self.menu_open.get()
            || more_open
            || inside
            || self.row.is_focus();
        self.row.mark("message-active", active);
        self.row.mark("reply-target", self.is_answered());
        // Not for a message the keyboard is only passing: the bar covers the one above.
        let wanted = self.hovered.get() || entered || more_open || inside;
        let here = &self.here;
        let id = self.id().filter(|_| wanted && !self.menu_open.get());
        let shows = id
            .as_ref()
            .and_then(|id| HoverBar::of(&here.context.app, &here.chat, id));
        if self.bar.borrow().as_ref().map(|bar| &bar.shows) != shows.as_ref() {
            self.replace_bar(id.zip(shows));
            // The focus was on it. It goes to the message, never to nothing.
            if inside && !self.has_focus_inside() {
                self.leave();
            }
        }
        self.set_reachable(self.entered.get());
    }

    fn replace_bar(self: &Rc<Self>, shows: Option<(MessageId, HoverBar)>) {
        if let Some(before) = self.bar.take() {
            self.row.remove_overlay(&before.root);
        }
        let window = self.row.root().and_downcast::<gtk::Window>();
        let Some((window, (id, shows))) = window.zip(shows) else {
            return;
        };
        let this = Rc::downgrade(self);
        let more = move || match this.upgrade() {
            Some(this) => this.more_menu(),
            None => Menu::new("", Vec::new()),
        };
        let bar = Bar::new(&self.here, &id, shows, more, &window);
        self.row.add_overlay(&bar.root);
        self.bar.replace(Some(bar));
    }

    // Into the message, and out of it

    fn set_reachable(&self, reachable: bool) {
        if let Some(bar) = &*self.bar.borrow() {
            bar.set_reachable(reachable);
        }
        if let Some(content) = self.row.child() {
            for control in controls(&content) {
                control.set_focusable(reachable);
            }
        }
    }

    fn enter(self: &Rc<Self>) {
        self.entered.set(true);
        self.refresh();
        let bar = self.bar.borrow().as_ref().map(|bar| bar.root.clone());
        let first = bar
            .and_then(|bar| controls(&bar).into_iter().next())
            .or_else(|| controls(&self.row).into_iter().next());
        match first {
            Some(first) => drop(first.grab_focus()),
            None => self.entered.set(false),
        }
    }

    fn leave(self: &Rc<Self>) {
        self.entered.set(false);
        self.row.grab_focus();
        self.refresh();
    }

    // What happens to it

    fn follow_pointer(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        let hover = |hovered| {
            let this = Rc::downgrade(self);
            move |motion: &gtk::EventControllerMotion| {
                if let Some(this) = this.upgrade() {
                    this.hovered.set(hovered);
                    this.refresh();
                    this.follow_keys(motion);
                }
            }
        };
        let entered = hover(true);
        motion.connect_enter(move |motion, _, _| entered(motion));
        motion.connect_leave(hover(false));
        let this = Rc::downgrade(self);
        motion.connect_motion(move |motion, _, _| {
            if let Some(this) = this.upgrade() {
                this.follow_keys(motion);
            }
        });
        self.row.add_controller(motion);

        // Any button, and before whatever is under the pointer.
        let press = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let this = Rc::downgrade(self);
        press.connect_pressed(move |_, _, x, y| {
            let Some(this) = this.upgrade() else { return };
            let on = this.row.pick(x, y, gtk::PickFlags::DEFAULT);
            let on_button = on.is_some_and(|on| {
                let button = on.ancestor(gtk::Button::static_type());
                button.is_some_and(|button| button.is_ancestor(&this.row))
            });
            if !on_button && let Some(id) = this.id() {
                this.here.rows.focus(&id);
            }
        });
        self.row.add_controller(press);
    }

    /// Which keys are held may only be known from the pointer: they went down before there was a
    /// bar, or in another window.
    fn follow_keys(&self, motion: &gtk::EventControllerMotion) {
        if let Some(bar) = &*self.bar.borrow() {
            bar.keys_held(motion.current_event_state());
        }
    }

    fn follow_focus(self: &Rc<Self>) {
        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_contains_focus_notify(move |focus| {
            let Some(this) = this.upgrade() else { return };
            let more_open = this.bar.borrow().as_ref().is_some_and(Bar::is_more_open);
            // A menu opened from it gives the focus back.
            if !focus.contains_focus() && !more_open {
                this.entered.set(false);
            }
            this.refresh_soon();
        });
        self.row.add_controller(focus);
    }

    /// Not while the focus is on its way.
    fn refresh_soon(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.refresh();
            }
        });
    }

    fn listen(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let held = held & gtk::accelerator_get_default_mod_mask();
            let taken = this.upgrade().is_some_and(|this| this.key(key, held));
            taken.into()
        });
        self.row.add_controller(keys);
    }

    fn key(self: &Rc<Self>, key: gdk::Key, held: gdk::ModifierType) -> bool {
        use gdk::Key;
        if !self.row.is_focus() {
            return match key {
                Key::Escape if self.entered.get() => {
                    self.leave();
                    true
                }
                // They go from message to message, and there is none in here.
                Key::Up | Key::Down | Key::Left | Key::Right => self.entered.get(),
                _ => false,
            };
        }
        let Some(id) = self.id() else { return false };
        let quick = is_quick_delete(held);
        match key {
            Key::Delete | Key::KP_Delete if quick => {
                let whom = quick_delete(&self.here.context.app, &self.here.chat, &id);
                if let Some(whom) = whom {
                    self.here.rows.delete(&id, whom);
                }
                return true;
            }
            // As in Signal's own app.
            Key::s | Key::S if quick => return self.stroke(Stroke::Forward, &id),
            _ => {}
        }
        if !held.difference(gdk::ModifierType::SHIFT_MASK).is_empty() {
            return false;
        }
        let stroke = match key {
            Key::Return | Key::KP_Enter => {
                self.enter();
                return true;
            }
            Key::r | Key::R => Stroke::Reply,
            Key::e | Key::E => Stroke::Edit,
            Key::plus | Key::KP_Add | Key::equal => Stroke::React,
            Key::Delete | Key::KP_Delete => Stroke::Delete,
            // It deletes nothing, and is no typing either.
            Key::BackSpace => return true,
            _ => return false,
        };
        // A key of the message is one even where it does nothing.
        self.stroke(stroke, &id);
        true
    }

    fn stroke(&self, stroke: Stroke, id: &MessageId) -> bool {
        let context = &self.here.context;
        let choice = stroke.choice(&context.app, &self.here.chat, id);
        if let Some(choice) = &choice {
            context.choose(choice);
        }
        choice.is_some()
    }
}

/// The buttons in a widget, in order.
fn controls(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = root.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is_visible() {
            continue;
        }
        if widget.is::<gtk::Button>() {
            found.push(widget);
        } else {
            found.extend(controls(&widget));
        }
    }
    found
}
