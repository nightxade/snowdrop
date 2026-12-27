//! The layer over the window that holds the one dialog that is open.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::{Modal, Ui};
use snowdrop_list::List;

use crate::context::Context;
use crate::dialogs;
use crate::icon::Shape;
use crate::parts::icon_button;
use crate::stage::Stage;

/// As long as desktops allow between the two clicks of a double-click: a click that soon after
/// was not meant for what is behind the dialog.
const STRAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Large,
}

impl Size {
    const fn width(self) -> i32 {
        match self {
            Self::Small => 360,
            Self::Large => 600,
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
}

/// The box of a dialog: its title, what is in it, and the buttons below.
pub struct Frame {
    pub root: gtk::Box,
    pub body: gtk::Box,
    size: Size,
    title: gtk::Label,
    description: gtk::Label,
    footer: gtk::Box,
    close: gtk::Button,
}

impl Frame {
    pub fn new(size: Size, role: gtk::AccessibleRole) -> Self {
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
        root.append(&scroller);
        root.append(&footer);
        root.update_property(&[Property::Modal(true)]);
        Self {
            root,
            body,
            size,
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
    /// Everything a dialog is in front of.
    behind: gtk::Widget,
    open: RefCell<Option<Rc<dyn Dialog>>>,
    since: Cell<Option<Instant>>,
    /// What had the focus before the first of the dialogs that replaced each other.
    opener: glib::WeakRef<gtk::Widget>,
    /// It was in the messages of a chat, where it may go while the dialog is open.
    from_chat: Cell<bool>,
    due: Cell<bool>,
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
            behind: behind.clone().upcast(),
            open: RefCell::default(),
            since: Cell::default(),
            opener: glib::WeakRef::new(),
            from_chat: Cell::default(),
            due: Cell::default(),
        });
        layer.listen();
        let stores = &context.app.stores;
        let this = Rc::downgrade(&layer);
        let modal = stores.ui.watch(
            |ui| ui.modal().cloned(),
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
        if !was_open {
            let opener = self.focus();
            let messages = opener
                .as_ref()
                .and_then(|o| o.ancestor(List::static_type()));
            self.from_chat.set(messages.is_some());
            self.opener.set(opener.as_ref());
        }
        self.since.set(Some(Instant::now()));
        let zoom = self.context.app.stores.settings.get().appearance.zoom;
        self.stage.set_zoom(zoom);
        let frame = dialog.frame();
        let this = Rc::downgrade(self);
        frame.close.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.turn_away();
            }
        });
        self.stage.show(Some(&frame.root), frame.size.width());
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
        self.behind.set_can_focus(false);
        self.open.replace(Some(dialog));
    }

    fn leave(&self) {
        self.behind.set_can_focus(true);
        let opener = self.opener.upgrade();
        let back = opener.is_some_and(|opener| opener.is_mapped() && opener.grab_focus());
        let rows = self.context.chat.rows().filter(|_| self.from_chat.get());
        if let (false, Some(rows)) = (back, rows) {
            rows.focus_list();
        } else if !back {
            self.behind.child_focus(gtk::DirectionType::TabForward);
        }
        self.root.set_visible(false);
        self.stage.show(None, 0);
    }

    fn focus(&self) -> Option<gtk::Widget> {
        let window = self.root.root().and_downcast::<gtk::Window>()?;
        gtk::prelude::GtkWindowExt::focus(&window)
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
            if open.is_some_and(|dialog| !dialog.refresh()) {
                dismiss(&this.context);
            }
        });
    }

    /// The user turns away from the dialog, which goes unless it is busy.
    fn turn_away(&self) {
        let is_busy = self.open.borrow().as_ref().is_some_and(|d| d.is_busy());
        if !is_busy {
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
            let is_stray = this
                .since
                .get()
                .is_some_and(|since| since.elapsed() < STRAY);
            if beside && !is_stray {
                this.turn_away();
            }
        });
        self.root.add_controller(click);
    }
}
