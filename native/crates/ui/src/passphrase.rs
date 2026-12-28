//! Two fields for a new passphrase, which is typed twice.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::storage::Secret;
use snowdrop_view::encryption::{Judged, Purpose, Strength, judge};

use crate::controls::{Line, heading};
use crate::style::Mark;

/// GTK wipes what was typed when it is replaced, and with the field.
pub fn secret_line(label: &str) -> (gtk::Box, Line) {
    let line = Line::new(label, "");
    line.text.set_buffer(&gtk::PasswordEntryBuffer::new());
    line.text.set_visibility(false);
    line.text.set_input_purpose(gtk::InputPurpose::Password);
    (labelled(label, &line), line)
}

/// A field with its name above.
pub fn labelled(label: &str, line: &Line) -> gtk::Box {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["labelled"])
        .build();
    root.append(&heading(label));
    root.append(&line.root);
    root
}

/// How hard the passphrase is to guess, roughly.
struct Hint {
    root: gtk::Box,
    text: gtk::Label,
}

impl Hint {
    fn new() -> Self {
        let bar = gtk::Box::builder()
            .css_classes(["strength-bar"])
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        for _ in 0..3 {
            let part = gtk::Box::builder().css_classes(["strength-part"]).build();
            bar.append(&part);
        }
        let text = gtk::Label::new(None);
        let root = gtk::Box::builder()
            .css_classes(["strength"])
            .visible(false)
            .build();
        root.append(&bar);
        root.append(&text);
        Self { root, text }
    }

    fn draw(&self, passphrase: &str) {
        self.root.set_visible(!passphrase.is_empty());
        let strength = Strength::of(passphrase);
        self.text.set_text(strength.label());
        self.root.mark("fair", strength == Strength::Fair);
        self.root.mark("good", strength == Strength::Good);
    }
}

pub struct NewPassphrase {
    pub root: gtk::Box,
    purpose: Purpose,
    first: Line,
    again: Line,
    strength: Hint,
    is_tried: Cell<bool>,
}

impl NewPassphrase {
    /// `changed` hears whether there is a reason not to go on.
    pub fn new(label: &str, purpose: Purpose, changed: impl Fn(bool) + 'static) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["passphrase"])
            .build();
        let (above, first) = secret_line(label);
        let (below, again) = secret_line("Confirm passphrase");
        let strength = Hint::new();
        root.append(&above);
        root.append(&strength.root);
        root.append(&below);
        let this = Rc::new(Self {
            root,
            purpose,
            first,
            again,
            strength,
            is_tried: Cell::default(),
        });
        let changed = Rc::new(changed);
        for line in [&this.first, &this.again] {
            let draw = {
                let (this, changed) = (Rc::downgrade(&this), Rc::clone(&changed));
                move || {
                    if let Some(this) = this.upgrade() {
                        let problem = this.draw().problem;
                        changed(this.is_tried.get() && problem.is_some());
                    }
                }
            };
            let typed = draw.clone();
            line.on_change(move |_| typed());
            if purpose != Purpose::Export {
                let focus = gtk::EventControllerFocus::new();
                let tried = Rc::downgrade(&this);
                focus.connect_leave(move |_| {
                    if let Some(this) = tried.upgrade() {
                        this.is_tried.set(true);
                        draw();
                    }
                });
                line.text.add_controller(focus);
            }
        }
        this
    }

    pub fn first(&self) -> &gtk::Text {
        &self.first.text
    }

    fn draw(&self) -> Judged {
        let (first, again) = (self.first.text.text(), self.again.text.text());
        let judged = judge(self.purpose, [&first, &again], self.is_tried.get());
        self.strength.draw(&first);
        for (line, hint) in [&self.first, &self.again].into_iter().zip(judged.hints) {
            line.say(hint, hint.is_some());
        }
        judged
    }

    /// The passphrase, unless something is wrong with it: that is said.
    pub fn take(&self) -> Option<Secret> {
        self.is_tried.set(true);
        let is_good = self.draw().problem.is_none();
        is_good.then(|| Secret::new(self.first.text.text().as_str()))
    }

    /// Nothing of it is kept.
    pub fn clear(&self) {
        for line in [&self.first, &self.again] {
            line.text.set_text("");
        }
    }

    pub fn set_busy(&self, busy: bool) {
        for line in [&self.first, &self.again] {
            line.text.set_editable(!busy);
            line.field.mark("busy", busy);
        }
    }
}
