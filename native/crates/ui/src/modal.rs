//! The layer over the window that holds the one dialog that is open.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::{Modal, ToastKind, Ui};
use snowdrop_view::dialog::group::{Usable, why_not};

use crate::behind::Behind;
use crate::context::Context;
use crate::dialogs;
use crate::icon::Shape;
use crate::parts::icon_button;
use crate::stage::{Place, Stage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
    Huge,
}

impl Size {
    const fn width(self) -> i32 {
        match self {
            Self::Small => 360,
            Self::Medium => 440,
            Self::Large => 600,
            Self::Huge => 680,
        }
    }
}

/// What the layer has to know of a dialog.
pub trait Dialog {
    fn frame(&self) -> &Frame;
    /// Where the user starts.
    fn first(&self) -> gtk::Widget;
    /// Draws it again: something in the stores changed. False if what it was about is gone.
    fn refresh(&self) -> bool;
    /// It is doing what it was asked, and stays until that is done.
    fn is_busy(&self) -> bool {
        false
    }
    /// The user turned away. True if that only took them a step back.
    fn turn_back(&self) -> bool {
        false
    }
}

/// The box of a dialog: its title, what is in it, and the buttons below.
pub struct Frame {
    pub root: gtk::Box,
    pub body: gtk::Box,
    size: Size,
    place: Place,
    top: gtk::Overlay,
    title: gtk::Label,
    description: gtk::Label,
    pub footer: gtk::Box,
    close: gtk::Button,
}

impl Frame {
    pub fn new(size: Size, role: gtk::AccessibleRole) -> Self {
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["modal-body"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&body)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .vexpand(true)
            .build();
        Self::around(body, &scroller, size, Place::Middle, role)
    }

    /// One that a list fills from side to side, which scrolls by itself.
    pub fn of_list(size: Size) -> Self {
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .vexpand(true)
            .build();
        let shown = body.clone();
        Self::around(body, &shown, size, Place::Top, gtk::AccessibleRole::Dialog)
    }

    fn around(
        body: gtk::Box,
        shown: &impl IsA<gtk::Widget>,
        size: Size,
        place: Place,
        role: gtk::AccessibleRole,
    ) -> Self {
        let text = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .natural_wrap_mode(gtk::NaturalWrapMode::None)
                .xalign(0.0)
                .build()
        };
        let (title, description) = (text("title"), text("description"));
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["modal-header"])
            .build();
        header.append(&title);
        header.append(&description);
        let close = icon_button(Shape::X, "Close", "modal-close");
        close.set_tooltip_text(None);
        close.set_halign(gtk::Align::End);
        close.set_valign(gtk::Align::Start);
        let top = gtk::Overlay::builder().child(&header).build();
        top.add_overlay(&close);

        let footer = gtk::Box::builder()
            .css_classes(["modal-footer"])
            .halign(gtk::Align::Fill)
            .visible(false)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["modal"])
            .accessible_role(role)
            .overflow(gtk::Overflow::Hidden)
            .build();
        root.append(&top);
        root.append(shown);
        root.append(&footer);
        root.update_property(&[Property::Modal(true)]);
        Self {
            root,
            body,
            size,
            place,
            top,
            title,
            description,
            footer,
            close,
        }
    }

    pub fn say(&self, title: &str, description: Option<&str>) {
        self.title.set_text(title);
        self.description.set_text(description.unwrap_or_default());
        self.description.set_visible(description.is_some());
        self.root.update_property(&[
            Property::Label(title),
            Property::Description(description.unwrap_or_default()),
        ]);
    }

    /// For one whose field says what it is. Its title is only read out.
    pub fn hide_header(&self) {
        self.top.set_visible(false);
    }

    pub fn show_footer(&self, shows: bool) {
        self.footer.set_visible(shows);
    }

    /// The buttons, from the left.
    pub fn end_with(&self, buttons: &[&gtk::Button]) {
        self.footer.set_visible(true);
        for (at, button) in buttons.iter().enumerate() {
            if at == 0 {
                button.set_hexpand(true);
                button.set_halign(gtk::Align::End);
            }
            self.footer.append(*button);
        }
    }
}

/// Closes the dialog that is open.
pub fn dismiss(context: &Context) {
    context.app.stores.ui.update(Ui::close_modal);
}

pub struct Modals {
    pub root: gtk::Box,
    _layer: Rc<Layer>,
    _watching: Vec<Subscription>,
}

struct Layer {
    context: Context,
    root: gtk::Box,
    stage: Stage,
    behind: Behind,
    open: RefCell<Option<Rc<dyn Dialog>>>,
    due: Cell<bool>,
    usable: Usable,
}

impl Modals {
    pub fn new(context: &Context, behind: &impl IsA<gtk::Widget>) -> Self {
        let stage = Stage::default();
        let root = gtk::Box::builder()
            .css_classes(["modal-layer"])
            .visible(false)
            .build();
        root.append(&stage);
        let layer = Rc::new(Layer {
            context: context.clone(),
            root: root.clone(),
            stage,
            behind: Behind::new(context, behind),
            open: RefCell::default(),
            due: Cell::default(),
            usable: Usable::default(),
        });
        layer.listen();
        let stores = &context.app.stores;
        let this = Rc::downgrade(&layer);
        let modal = stores.ui.watch(
            // The settings are no dialog, but a place of their own.
            |ui| ui.modal().filter(|modal| !modal.is_full_screen()).cloned(),
            move |modal| {
                if let Some(this) = this.upgrade() {
                    this.show(modal.as_ref());
                }
            },
        );
        let this = Rc::downgrade(&layer);
        let changed = move || {
            if let Some(this) = this.upgrade() {
                this.refresh_soon();
            }
        };
        let changed = || {
            let changed = changed.clone();
            move || changed()
        };
        let watching = vec![
            modal,
            stores.conversations.subscribe(changed()),
            stores.contacts.subscribe(changed()),
            stores.messages.subscribe(changed()),
            stores.local.subscribe(changed()),
            context.app.spaces.subscribe(changed()),
        ];
        Self {
            root,
            _layer: layer,
            _watching: watching,
        }
    }
}

impl Layer {
    fn show(self: &Rc<Self>, modal: Option<&Modal>) {
        let was_open = self.open.take().is_some();
        let dialog = modal.and_then(|modal| dialogs::open(&self.context, modal));
        let Some(dialog) = dialog else {
            if let Some(gone) = modal.cloned() {
                // What it is about is gone. With one set and none to see, shortcuts stay off.
                let context = self.context.clone();
                glib::idle_add_local_once(move || {
                    if context.app.stores.ui.get().modal() == Some(&gone) {
                        dismiss(&context);
                    }
                });
            }
            if was_open {
                self.leave();
            }
            return;
        };
        let possible = modal.is_none_or(|modal| why_not(&self.context.app, modal).is_none());
        self.usable.has_ended(possible);
        // The first of the dialogs that replace each other.
        if !was_open {
            self.behind.note_opener();
        }
        self.stage.set_scale(self.context.scale());
        let frame = dialog.frame();
        let this = Rc::downgrade(self);
        frame.close.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.turn_away();
            }
        });
        self.stage
            .show(Some(&frame.root), frame.size.width(), frame.place);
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
        self.open.replace(Some(dialog));
    }

    fn leave(&self) {
        self.behind.give_back();
        self.root.set_visible(false);
        self.stage.show(None, 0, Place::Middle);
    }

    /// Once for a burst of changes.
    fn refresh_soon(self: &Rc<Self>) {
        if self.open.borrow().is_none() || self.due.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(this) = this.upgrade() else { return };
            this.due.set(false);
            let open = this.open.borrow().clone();
            if open.is_some_and(|dialog| this.has_ended(&*dialog) || !dialog.refresh()) {
                dismiss(&this.context);
            }
        });
    }

    /// Whether what the dialog is for can no longer be done, and says so. Not while it is doing it:
    /// that can be the very reason.
    fn has_ended(&self, dialog: &dyn Dialog) -> bool {
        let app = &self.context.app;
        let modal = app.stores.ui.get().modal().cloned();
        let why = modal.and_then(|modal| why_not(app, &modal));
        if dialog.is_busy() || !self.usable.has_ended(why.is_none()) {
            return false;
        }
        if let Some(why) = why {
            app.tell(ToastKind::Info, why.to_owned());
        }
        true
    }

    /// The user turns away from the dialog, which goes unless it is busy.
    fn turn_away(&self) {
        let open = self.open.borrow().clone();
        if !open.is_some_and(|dialog| dialog.is_busy() || dialog.turn_back()) {
            dismiss(&self.context);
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
