//! The strips over the window and over the chat that say what the app is connected to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_view::banner::{DEMO, Remedy, Trouble};
use snowdrop_view::sign_out::leave_demo;

use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::parts::{holds_focus, name};
use crate::style::Mark;

fn strip(shape: Shape, class: &str) -> (gtk::Box, Icon, gtk::Label) {
    let root = gtk::Box::builder()
        .css_classes(["banner", class])
        .accessible_role(gtk::AccessibleRole::Status)
        .build();
    let icon = Icon::new(shape, 16);
    let says = gtk::Label::builder()
        .css_classes(["banner-text"])
        .hexpand(true)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(1)
        .build();
    root.append(&icon);
    root.append(&says);
    (root, icon, says)
}

/// Says that this is the demo, with the way out of it. None if it is not.
pub fn of_demo(context: &Context) -> Option<gtk::Box> {
    if context.app.app().backend.kind() != "mock" {
        return None;
    }
    let (root, _, says) = strip(Shape::Sparkles, "demo");
    root.hook("demo-banner");
    says.set_text(DEMO);
    let leave = button("Use your Signal account", Variant::Secondary);
    leave.add_css_class("small");
    leave.set_valign(gtk::Align::Center);
    let (context, is_busy) = (context.clone(), Rc::<Cell<bool>>::default());
    leave.connect_clicked(move |_| {
        if is_busy.replace(true) {
            return;
        }
        let (with, is_busy) = (context.clone(), Rc::clone(&is_busy));
        context.spawn(async move {
            match leave_demo(&with.app).await {
                Ok(()) => (with.start_over)(),
                Err(why) => {
                    is_busy.set(false);
                    with.app.tell(ToastKind::Error, why);
                }
            }
        });
    });
    root.append(&leave);
    Some(root)
}

/// What is wrong with the connection, over the chat.
pub struct Connection {
    pub root: gtk::Box,
    _watching: Subscription,
}

struct Inner {
    context: Context,
    root: gtk::Box,
    icon: Icon,
    says: gtk::Label,
    act: gtk::Button,
    act_icon: Icon,
    act_says: gtk::Label,
    shown: RefCell<Option<Trouble>>,
    is_trying: Cell<bool>,
}

impl Connection {
    pub fn new(context: &Context) -> Self {
        let (root, icon, says) = strip(Shape::WifiOff, "trouble");
        root.hook("connection-banner");
        root.set_visible(false);
        let line = gtk::Box::builder().css_classes(["banner-act-row"]).build();
        let (act_icon, act_says) = (Icon::new(Shape::RotateCw, 14), gtk::Label::new(None));
        line.append(&act_icon);
        line.append(&act_says);
        let act = gtk::Button::builder()
            .child(&line)
            .css_classes(["banner-act"])
            .valign(gtk::Align::Center)
            .build();
        root.append(&act);
        let inner = Rc::new(Inner {
            context: context.clone(),
            root: root.clone(),
            icon,
            says,
            act,
            act_icon,
            act_says,
            shown: RefCell::default(),
            is_trying: Cell::default(),
        });
        let with = Rc::downgrade(&inner);
        inner.act.connect_clicked(move |_| {
            if let Some(inner) = with.upgrade() {
                inner.go();
            }
        });
        let looks = Rc::clone(&inner);
        let watching = context.app.stores.session.subscribe(move || looks.look());
        inner.look();
        Self {
            root,
            _watching: watching,
        }
    }
}

impl Inner {
    fn look(&self) {
        let now = Trouble::of(&self.context.app);
        if *self.shown.borrow() == now {
            return;
        }
        let remedy = now.as_ref().and_then(|trouble| trouble.remedy);
        // The user goes on in the chat when the button they pressed goes away.
        if remedy.is_none() && holds_focus(&self.root) {
            self.context.go_on_writing();
        }
        self.root.set_visible(now.is_some());
        if let Some(trouble) = &now {
            let link = self.context.app.stores.session.get().link();
            let is_at_it = trouble.remedy.is_none() && link == ConnectionStatus::Connecting;
            self.root.mark("connecting", is_at_it);
            self.icon.set_shape(if is_at_it {
                Shape::Loader
            } else {
                Shape::WifiOff
            });
            self.icon.mark("spinning", is_at_it);
            self.says.set_text(&trouble.says);
            name(&self.root, &trouble.says);
        }
        self.act.set_visible(remedy.is_some());
        if let Some(remedy) = remedy {
            let (shape, says) = match remedy {
                Remedy::Retry => (Shape::RotateCw, "Retry"),
                Remedy::LinkAgain => (Shape::Link2, "Link again"),
            };
            self.act_icon.set_shape(shape);
            self.act_says.set_text(says);
            name(&self.act, says);
        }
        self.shown.replace(now);
    }

    fn go(self: &Rc<Self>) {
        let remedy = self.shown.borrow().as_ref().and_then(|now| now.remedy);
        if remedy == Some(Remedy::LinkAgain) {
            let ui = &self.context.app.stores.ui;
            return ui.update(|ui| ui.set_relinking(true));
        }
        if self.is_trying.replace(true) {
            return;
        }
        self.act_icon.mark("spinning", true);
        let this = Rc::clone(self);
        self.context.spawn(async move {
            // The strip shows a failure already.
            let tried = this.context.app.sync.start().await;
            log::debug!("tried to connect again: {}", tried.is_ok());
            this.is_trying.set(false);
            this.act_icon.mark("spinning", false);
        });
    }
}
