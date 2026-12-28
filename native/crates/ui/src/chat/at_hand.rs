//! What can be done with a message where it stands: with its bar, its menu, and its keys.
//!
//! The keyboard goes from message to message. Enter goes into one, to its buttons, and Escape back
//! out of it; before that Tab passes them by.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_domain::MessageId;
use snowdrop_view::menu::message_menu;
use snowdrop_view::{HoverBar, Stroke, ages_in, quick_delete};

use super::Here;
use super::bar::{Bar, Opens, is_quick_delete};
use super::files::Settled;
use crate::emoji;
use crate::keys::is_text_field;
use crate::menu::{self, Menu};
use crate::popover::{self, At};
use crate::style::Mark;

/// How far the bar stands out above the message, and stays away from its end, in px at 100%.
const ABOVE: f64 = 16.0;
const FROM_END: f64 = 16.0;
/// Between the emoji picker and its button.
const BESIDE_PICKER: i32 = 8;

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
    /// The user is picking an emoji to react with, or will be once the bar is there to show it at.
    picking: Cell<bool>,
    picker: RefCell<Option<gtk::Popover>>,
    bar: RefCell<Option<Bar>>,
    /// Looks again once the message is so old that the bar offers less.
    aging: RefCell<Option<glib::SourceId>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(picker) = self.picker.take() {
            popover::close_soon(&picker);
        }
        self.stop_aging();
    }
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
            picking: Cell::default(),
            picker: RefCell::default(),
            bar: RefCell::default(),
            aging: RefCell::default(),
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

    pub fn pick_reaction(&self) {
        self.0.pick_reaction();
    }

    /// For what changes in the message by itself. It says whether what had the focus went.
    pub fn settled(&self) -> Settled {
        let this = Rc::downgrade(&self.0);
        Settled(Rc::new(move |lost| {
            if let Some(this) = this.upgrade() {
                if lost {
                    this.leave();
                } else {
                    this.refresh();
                }
            }
        }))
    }

    pub fn has_focus_inside(&self) -> bool {
        self.0.has_focus_inside()
    }

    /// Gives the focus from something in the message to the message.
    pub fn leave(&self) {
        self.0.leave();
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

    // The emoji picker

    fn pick_reaction(self: &Rc<Self>) {
        self.picking.set(true);
        self.refresh();
        let button = self.react_button();
        let Some(button) = button else {
            self.picking.set(false);
            return;
        };
        // A bar that was not there has no place before the window is laid out.
        let this = Rc::downgrade(self);
        button.add_tick_callback(move |button, _| {
            let Some(this) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if button.width() == 0 {
                return glib::ControlFlow::Continue;
            }
            this.open_picker(button);
            glib::ControlFlow::Break
        });
    }

    fn react_button(&self) -> Option<gtk::Button> {
        self.bar.borrow().as_ref().and_then(Bar::react).cloned()
    }

    fn open_picker(self: &Rc<Self>, button: &gtk::Button) {
        if !self.picking.get() || self.picker.borrow().is_some() {
            return;
        }
        let (picking, closing) = (Rc::downgrade(self), Rc::downgrade(self));
        let react = move |emoji: &str| {
            let Some(this) = picking.upgrade() else {
                return;
            };
            if let Some(id) = this.id() {
                let react = OnMessage::React(emoji.to_owned());
                let react = Action::Message(this.here.chat.clone(), id, react);
                this.here.context.app.act(react);
            }
        };
        let closed = move || {
            if let Some(this) = closing.upgrade() {
                this.picker_closed();
            }
        };
        let at = At::Before(BESIDE_PICKER);
        let context = &self.here.context;
        let picker = emoji::open(context, button.upcast_ref(), at, react, closed);
        self.picking.set(picker.is_some());
        self.picker.replace(picker);
        self.refresh();
    }

    fn picker_closed(self: &Rc<Self>) {
        self.picker.take();
        self.picking.set(false);
        self.refresh();
        // The button it came from may have gone with the bar.
        let is_lost = self
            .focus()
            .is_none_or(|focus| focus.ancestor(gtk::Popover::static_type()).is_some());
        if is_lost {
            self.leave();
        }
    }

    fn place_bar(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.row.connect_get_child_position(move |row, bar| {
            let this = this.upgrade()?;
            let scale = this.here.context.scale();
            #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
            let px = |at_100: f64| (at_100 * scale).round() as i32;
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
            || self.picking.get()
            || inside
            || self.row.is_focus();
        self.row.mark("message-active", active);
        self.row.mark("reply-target", self.is_answered());
        // Not for a message the keyboard is only passing: the bar covers the one above.
        let wanted = self.hovered.get() || entered || more_open || self.picking.get() || inside;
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
        self.age();
        self.set_reachable(self.entered.get());
        let react = self.react_button();
        if let Some(button) = &react {
            button.mark("active", self.picking.get());
        }
        // There is nothing to react to any more.
        if react.is_none() && self.picking.replace(false) {
            let picker = self.picker.take();
            if let Some(picker) = picker {
                picker.popdown();
            }
        }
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
        let menu = move || match this.upgrade() {
            Some(this) => this.more_menu(),
            None => Menu::new("", Vec::new()),
        };
        let this = Rc::downgrade(self);
        let picker = move || {
            if let Some(this) = this.upgrade() {
                this.pick_reaction();
            }
        };
        let opens = Opens {
            menu: Box::new(menu),
            picker: Box::new(picker),
        };
        let bar = Bar::new(&self.here, &id, shows, opens, &window);
        self.row.add_overlay(&bar.root);
        self.bar.replace(Some(bar));
    }

    /// The day may end while the bar is there.
    fn age(self: &Rc<Self>) {
        self.stop_aging();
        let id = self.id().filter(|_| self.bar.borrow().is_some());
        let left = id.and_then(|id| ages_in(&self.here.context.app, &self.here.chat, &id));
        let Some(left) = left else { return };
        let this = Rc::downgrade(self);
        let aging = glib::timeout_add_local_once(left, move || {
            if let Some(this) = this.upgrade() {
                this.aging.take();
                this.refresh();
            }
        });
        self.aging.replace(Some(aging));
    }

    fn stop_aging(&self) {
        if let Some(aging) = self.aging.take() {
            aging.remove();
        }
    }

    // Into the message, and out of it

    fn set_reachable(&self, reachable: bool) {
        if let Some(bar) = &*self.bar.borrow() {
            bar.set_reachable(reachable);
        }
        if let Some(content) = self.row.child() {
            for control in controls(&content) {
                control.set_focusable(reachable);
                // One of several to choose from takes Tab without being focusable, and it goes no
                // further. The others may be given the focus before the message is entered.
                if control.is::<gtk::CheckButton>() {
                    control.set_can_focus(reachable);
                }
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
                    // The pointer may be on the bar, and GTK crashes if what it leaves goes
                    // before it is told where the pointer is now.
                    this.refresh_soon();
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
            let on_control = on.is_some_and(|on| {
                let row: &gtk::Widget = this.row.upcast_ref();
                std::iter::successors(Some(on), gtk::Widget::parent)
                    .take_while(|widget| widget != row)
                    .any(|widget| is_control(&widget) || is_text_field(&widget))
            });
            if !on_control && let Some(id) = this.id() {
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
            // What opened from it gives the focus back.
            if this.has_focus_inside() {
                this.entered.set(true);
            }
            if !focus.contains_focus() && !more_open && !this.picking.get() {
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
                Key::Up | Key::Down | Key::Left | Key::Right => {
                    let main = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::META_MASK;
                    self.entered.get() && !held.intersects(main)
                }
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

fn is_control(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::Button>()
        || widget.is::<gtk::CheckButton>()
        || widget.is::<gtk::Scale>()
        || widget.accessible_role() == gtk::AccessibleRole::Slider
}

/// The buttons and sliders in a widget, in order.
fn controls(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = root.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is_visible() {
            continue;
        }
        if is_control(&widget) {
            found.push(widget);
        } else {
            found.extend(controls(&widget));
        }
    }
    found
}
