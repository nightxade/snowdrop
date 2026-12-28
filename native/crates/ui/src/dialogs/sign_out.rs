//! Leaves the demo, or signs out. The app starts again after either.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_view::sign_out::{Flow, leave_demo, restart, sign_out};

use super::erase::not_deleted;
use crate::context::Context;
use crate::controls::{Alert, Doer, Variant, button, set_busy};
use crate::icon::Shape;
use crate::modal::{Dialog, Frame, Size};
use crate::parts::muted_note;

pub struct SignOut {
    context: Context,
    flow: Flow,
    /// The settings and the chats each open it their own way.
    close: fn(&Context),
    frame: Frame,
    before: gtk::Box,
    left: gtk::Box,
    error: Alert,
    last_word: gtk::Label,
    cancel: gtk::Button,
    go_on: gtk::Button,
    restart: Doer,
    busy: Cell<bool>,
    is_out: Cell<bool>,
}

fn column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["recovery"])
        .build()
}

impl SignOut {
    pub fn new(context: &Context, close: fn(&Context)) -> Rc<Self> {
        let flow = Flow::of(&context.app);
        let (role, variant) = match flow {
            Flow::Demo => (gtk::AccessibleRole::Dialog, Variant::Primary),
            Flow::Account => (gtk::AccessibleRole::AlertDialog, Variant::Danger),
        };
        let frame = Frame::new(Size::Small, role);
        frame.say(flow.title(), Some(flow.about()));
        let before = column();
        if flow == Flow::Account {
            before.append(&muted_note(
                "Also remove this computer from your phone: Signal → Settings → Linked devices.",
            ));
            if let Some(me) = &context.app.stores.session.get().me {
                let who = muted_note("");
                let user = glib::markup_escape_text(&me.name);
                who.set_markup(&format!("Currently signed in as <b>{user}</b>."));
                before.append(&who);
            }
        } else {
            before.set_visible(false);
        }
        let (error, left) = (Alert::new(), column());
        left.set_visible(false);
        let last_word =
            muted_note("If this keeps happening, close Snowdrop and reopen it yourself.");
        last_word.set_visible(false);
        frame.body.append(&before);
        frame.body.append(&error.0);
        frame.body.append(&left);
        frame.body.append(&last_word);

        let cancel = button("Cancel", Variant::Ghost);
        let go_on = button(flow.labels()[0], variant);
        let restart = Doer::new(Shape::RotateCw, "Restart Snowdrop", Variant::Primary);
        restart.button.set_visible(false);
        frame.end_with(&[&cancel, &go_on, &restart.button]);
        let this = Rc::new(Self {
            context: context.clone(),
            flow,
            close,
            frame,
            before,
            left,
            error,
            last_word,
            cancel,
            go_on,
            restart,
            busy: Cell::default(),
            is_out: Cell::default(),
        });
        this.listen();
        this
    }

    fn listen(self: &Rc<Self>) {
        let on = |act: fn(&Rc<Self>)| {
            let this = Rc::downgrade(self);
            move |_: &gtk::Button| {
                if let Some(this) = this.upgrade().filter(|this| !this.busy.get()) {
                    act(&this);
                }
            }
        };
        self.cancel
            .connect_clicked(on(|this| (this.close)(&this.context)));
        self.go_on.connect_clicked(on(Self::go));
        self.restart.button.connect_clicked(on(Self::start_again));
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.go_on.set_label(self.flow.labels()[usize::from(busy)]);
        for button in [&self.cancel, &self.go_on] {
            set_busy(button, busy);
        }
        self.restart.set_busy(busy);
    }

    fn go(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let this = Rc::clone(self);
        let work = async move {
            let app = &this.context.app;
            // Where all went well it stays busy until the app is gone.
            let done = match this.flow {
                Flow::Demo => leave_demo(app).await.map(|()| (this.context.start_over)()),
                Flow::Account => sign_out(app).await.map(|left| this.end(&left)),
            };
            if let Err(why) = done {
                this.set_busy(false);
                this.error.say(Some(&why));
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }

    /// The account is gone from here. What could not be deleted has to be read first.
    fn end(self: &Rc<Self>, left: &[String]) {
        self.is_out.set(true);
        self.set_busy(false);
        let about = "You're signed out on this computer. Snowdrop needs to restart once before it \
                     can be used again.";
        self.frame.say("Restart Snowdrop to finish", Some(about));
        self.frame.close.set_visible(false);
        self.restart.button.set_visible(true);
        self.restart.button.set_hexpand(true);
        self.restart.button.set_halign(gtk::Align::End);
        self.restart.button.grab_focus();
        for gone in [&self.cancel, &self.go_on] {
            gone.set_visible(false);
        }
        self.before.set_visible(false);
        if left.is_empty() {
            self.start_again();
        } else {
            self.left.append(&not_deleted(left));
            self.left.set_visible(true);
        }
    }

    fn start_again(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, restarted) = (Rc::clone(self), restart(&self.context.app));
        let work = async move {
            if let Err(why) = restarted.await {
                this.set_busy(false);
                this.error.say(Some(&why));
                this.last_word.set_visible(true);
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for SignOut {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.cancel.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }

    /// There is nothing to go back to once the account is gone.
    fn turn_back(&self) -> bool {
        self.is_out.get()
    }
}
