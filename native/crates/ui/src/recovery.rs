//! A recovery key, shown once, and the proof that the user has it.

use std::cell::Cell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_core::Runtime;
use snowdrop_core::backend::Media;
use snowdrop_core::storage::Secret;
use snowdrop_view::encryption::{is_last_group, recovery_groups};

use crate::controls::{Alert, Line, Variant, button, on_enter, set_busy, with_icon};
use crate::icon::Shape;
use crate::parts::muted_note;
use crate::passphrase::labelled;

type Done = LocalBoxFuture<'static, Result<(), String>>;
type Confirm = Box<dyn Fn() -> Done>;
/// Saves a file the user asked for, by its name.
type Keep = Rc<dyn Fn(String, Media) -> Done>;

pub struct RecoveryKey {
    runtime: Runtime,
    keep: Keep,
    pub root: gtk::Box,
    key: Secret,
    typed: Line,
    go_on: gtk::Button,
    copied: gtk::Label,
    error: Alert,
    /// A way out once the key could not be written, so that it is never a dead end.
    way_out: gtk::Box,
    pub discard: gtk::Button,
    busy: Cell<bool>,
    confirm: Confirm,
}

/// The key as it is written down. One piece, so that all of it can be selected.
fn shown(key: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(key)
        .css_classes(["recovery-key"])
        .selectable(true)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Word)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build();
    label.update_property(&[Property::Description("Recovery key")]);
    let click = gtk::GestureClick::new();
    let all = label.downgrade();
    click.connect_released(move |_, _, _, _| {
        if let Some(label) = all.upgrade() {
            label.select_region(0, -1);
        }
    });
    label.add_controller(click);
    label
}

impl RecoveryKey {
    /// `confirm` writes the key, and says why if it can't. It closes what this is in.
    pub fn new(
        runtime: Runtime,
        key: &Secret,
        keep: impl Fn(String, Media) -> Done + 'static,
        confirm: impl Fn() -> Done + 'static,
    ) -> Rc<Self> {
        let key = Secret::new(recovery_groups(key.reveal()).join("-"));
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["recovery"])
            .build();
        root.append(&shown(key.reveal()));

        let copy = with_icon(Shape::Copy, "Copy");
        let save = with_icon(Shape::Save, "Save as file…");
        let buttons = gtk::Box::builder()
            .css_classes(["recovery-buttons"])
            .build();
        buttons.append(&copy);
        buttons.append(&save);
        root.append(&buttons);
        let copied = muted_note("Copied. Paste it somewhere safe, then clear your clipboard.");
        copied.set_accessible_role(gtk::AccessibleRole::Status);
        copied.set_visible(false);
        root.append(&copied);

        let typed = Line::new("Type the last group to confirm", "Last 4 characters");
        let form = gtk::Box::builder()
            .css_classes(["recovery-confirm"])
            .build();
        let field = labelled("Type the last group to confirm", &typed);
        field.set_hexpand(true);
        form.append(&field);
        let go_on = button("Confirm", Variant::Primary);
        go_on.set_valign(gtk::Align::End);
        form.append(&go_on);
        root.append(&form);

        let error = Alert::new();
        root.append(&error.0);
        let discard = button("Discard this key", Variant::Ghost);
        discard.set_halign(gtk::Align::Start);
        let way_out = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["recovery"])
            .visible(false)
            .build();
        way_out.append(&muted_note("This key was never saved, so nothing changed."));
        way_out.append(&discard);
        root.append(&way_out);

        let this = Rc::new(Self {
            runtime,
            keep: Rc::new(keep),
            root,
            key,
            typed,
            go_on,
            copied,
            error,
            way_out,
            discard,
            busy: Cell::default(),
            confirm: Box::new(confirm),
        });
        this.listen(&form, &copy, &save);
        this
    }

    fn listen(self: &Rc<Self>, form: &gtk::Box, copy: &gtk::Button, save: &gtk::Button) {
        let with = Rc::downgrade(self);
        copy.connect_clicked(move |copy| {
            if let Some(this) = with.upgrade() {
                copy.clipboard().set_text(this.key.reveal());
                this.copied.set_visible(true);
            }
        });
        let with = Rc::downgrade(self);
        save.connect_clicked(move |_| {
            let Some(this) = with.upgrade() else { return };
            let media = Media {
                content_type: "text/plain".to_owned(),
                bytes: format!("{}\n", this.key.reveal()).into_bytes().into(),
            };
            let name = "snowdrop-recovery-key.txt".to_owned();
            let kept = (this.keep)(name, media);
            let with = Rc::downgrade(&this);
            let keeping = async move {
                let kept = kept.await;
                if let Some(this) = with.upgrade() {
                    this.error.say(kept.err().as_deref());
                }
            };
            this.runtime.spawn(keeping).detach();
        });
        let with = Rc::downgrade(self);
        self.typed.on_change(move |_| {
            if let Some(this) = with.upgrade() {
                this.typed.say(None, false);
            }
        });
        let with = Rc::downgrade(self);
        let go = move || {
            if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
                this.go();
            }
        };
        on_enter(form, go.clone());
        self.go_on.connect_clicked(move |_| go());
    }

    pub fn first(&self) -> &gtk::Text {
        &self.typed.text
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        for button in [&self.go_on, &self.discard] {
            set_busy(button, busy);
        }
    }

    fn go(self: &Rc<Self>) {
        if !is_last_group(self.key.reveal(), &self.typed.text.text()) {
            let why = "That doesn't match the last group.";
            self.typed.say(Some(why), true);
            return;
        }
        self.set_busy(true);
        self.error.say(None);
        self.way_out.set_visible(false);
        let (this, work) = (Rc::clone(self), (self.confirm)());
        let work = async move {
            let done = work.await;
            this.set_busy(false);
            if let Err(why) = done {
                this.error.say(Some(&why));
                this.way_out.set_visible(true);
            }
        };
        self.runtime.spawn(work).detach();
    }
}
