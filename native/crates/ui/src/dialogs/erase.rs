//! Erases everything the app keeps on this computer, once the user has typed so. After that the
//! only thing left to do is to start again.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_view::settings::encryption::{ERASE, Encryption};

use crate::context::Context;
use crate::controls::{Alert, Doer, Line, Variant, button, set_busy};
use crate::icon::Shape;
use crate::modal::{Dialog, Frame, Size};
use crate::parts::{bullets, muted_note};
use crate::passphrase::labelled;
use crate::style::Mark;

const WHAT: [&str; 3] = [
    "<b>Deleted:</b> this computer’s encrypted signal-cli vault (keys, sessions, contacts and \
     message history), your recovery key, passphrase and keyring entry, and Snowdrop’s own \
     settings, spaces and drafts on this computer.",
    "<b>Also deleted:</b> Snowdrop’s config folder, the plain files holding your look and \
     behaviour settings, themes and custom CSS (<tt>$XDG_CONFIG_HOME/snowdrop-native</tt>, \
     usually <tt>~/.config/snowdrop-native</tt>). If that folder, or a file in it, is a symlink \
     (into your dotfiles, say), only the link is removed: what it points to is left alone.",
    "<b>Not deleted:</b> your Signal account. This computer stays listed as a linked device until \
     you remove it yourself — on your phone, Signal → Settings → Linked devices.",
];

pub struct Erase {
    context: Context,
    encryption: Encryption,
    frame: Frame,
    before: gtk::Box,
    typed: Line,
    error: Alert,
    after: gtk::Box,
    last_word: gtk::Label,
    cancel: gtk::Button,
    go_on: gtk::Button,
    restart: Doer,
    busy: Cell<bool>,
    is_erased: Cell<bool>,
}

fn column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["recovery"])
        .build()
}

/// What the user has to delete themselves. Nothing says so after the restart.
pub fn not_deleted(what: &[String]) -> gtk::Box {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["not-deleted"])
        .accessible_role(gtk::AccessibleRole::Alert)
        .build();
    let says = gtk::Label::builder()
        .label("Some things could not be deleted. After the restart, delete them yourself:")
        .xalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build();
    root.append(&says);
    let what: Vec<_> = what
        .iter()
        .map(|one| glib::markup_escape_text(one))
        .collect();
    let what: Vec<_> = what.iter().map(glib::GString::as_str).collect();
    root.append(&bullets(&what));
    root
}

impl Erase {
    pub fn new(context: &Context, encryption: &Encryption) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say("Erase all local data?", Some("This can't be undone."));
        let before = column();
        before.append(&bullets(&WHAT));
        let label = format!("Type {ERASE} to confirm");
        let typed = Line::new(&label, "");
        before.append(&labelled(&label, &typed));
        let error = Alert::new();
        let after = column();
        after.set_visible(false);
        let last_word = muted_note("Snowdrop will restart once this finishes.");
        for part in [&before, &after] {
            frame.body.append(part);
        }
        frame.body.append(&error.0);
        frame.body.append(&last_word);

        let cancel = button("Cancel", Variant::Ghost);
        let erase = button("Erase and restart", Variant::Danger);
        erase.set_sensitive(false);
        let restart = Doer::new(Shape::RotateCw, "Restart Snowdrop", Variant::Primary);
        restart.button.set_visible(false);
        frame.end_with(&[&cancel, &erase, &restart.button]);
        let this = Rc::new(Self {
            context: context.clone(),
            encryption: encryption.clone(),
            frame,
            before,
            typed,
            error,
            after,
            last_word,
            cancel,
            go_on: erase,
            restart,
            busy: Cell::default(),
            is_erased: Cell::default(),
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
            .connect_clicked(on(|this| this.context.over.close()));
        self.go_on.connect_clicked(on(Self::go));
        self.restart.button.connect_clicked(on(Self::start_again));
        let erase = self.go_on.clone();
        self.typed
            .on_change(move |typed| erase.set_sensitive(typed == ERASE));
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.typed.text.set_editable(!busy);
        self.typed.field.mark("busy", busy);
        self.go_on.set_label(if busy {
            "Erasing…"
        } else {
            "Erase and restart"
        });
        for button in [&self.cancel, &self.go_on] {
            set_busy(button, busy);
        }
        self.restart.set_busy(busy);
    }

    fn go(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, erased) = (Rc::clone(self), self.encryption.erase_all());
        let work = async move {
            let erased = erased.await;
            this.set_busy(false);
            match erased {
                Ok(left) => this.end(&left),
                Err(why) => this.error.say(Some(&why)),
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }

    /// Everything is gone. What could not be deleted has to be read first.
    fn end(self: &Rc<Self>, left: &[String]) {
        self.is_erased.set(true);
        let about = "Your local data was erased. Snowdrop needs to restart once before it can be \
                     set up again.";
        self.frame.say("Restart Snowdrop to finish", Some(about));
        self.frame.close.set_visible(false);
        self.last_word
            .set_text("If this keeps happening, close Snowdrop and reopen it yourself.");
        self.last_word.set_visible(left.is_empty());
        self.restart.button.set_visible(true);
        self.restart.button.set_hexpand(true);
        self.restart.button.set_halign(gtk::Align::End);
        self.restart.button.grab_focus();
        self.cancel.set_visible(false);
        self.go_on.set_visible(false);
        self.before.set_visible(false);
        if left.is_empty() {
            self.start_again();
        } else {
            self.after.append(&not_deleted(left));
            self.after.set_visible(true);
        }
    }

    fn start_again(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, restarted) = (Rc::clone(self), self.encryption.restart());
        let work = async move {
            // It stays busy until the app is gone.
            if let Err(why) = restarted.await {
                this.set_busy(false);
                this.error.say(Some(&why));
                this.last_word.set_visible(true);
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for Erase {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.typed.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }

    /// There is nothing to go back to once everything is gone.
    fn turn_back(&self) -> bool {
        self.is_erased.get()
    }
}
