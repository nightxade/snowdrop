//! Makes a space, or changes one: its name, picture, colour and chats.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::ConversationId;
use snowdrop_view::dialog::{EMOJI, SpaceDialog};

use super::checklist::Picker;
use crate::context::Context;
use crate::controls::{Variant, button, heading, hue_picker, name_field, on_enter};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::{hue_class, name, set_checked};
use crate::style::Mark;

/// How many pictures there are in a row.
const ACROSS: i32 = 6;

pub struct Space {
    context: Context,
    frame: Frame,
    text: gtk::Text,
    preview: gtk::Label,
    pictures: Vec<gtk::Button>,
    picker: Rc<Picker>,
    save: gtk::Button,
    dialog: RefCell<SpaceDialog>,
}

impl Space {
    pub fn new(context: &Context, dialog: SpaceDialog) -> Rc<Self> {
        let frame = Frame::new(Size::Large, gtk::AccessibleRole::Dialog);
        frame.say(dialog.title(), dialog.description());
        let preview = gtk::Label::builder()
            .valign(gtk::Align::End)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let (field, text) = name_field("Space name", &dialog.draft.name, "e.g. Book club");
        let top = gtk::Box::builder().css_classes(["space-top"]).build();
        top.append(&preview);
        top.append(&field);
        let hue = dialog.draft.hue;
        let cancel = button("Cancel", Variant::Ghost);
        let with = context.clone();
        cancel.connect_clicked(move |_| dismiss(&with));
        let save = button("", Variant::Primary);
        frame.end_with(&[&cancel, &save]);

        let this = Rc::new_cyclic(|this: &std::rc::Weak<Self>| {
            let with = this.clone();
            let picker = Picker::new(context, move |chat: &ConversationId, on| {
                if let Some(this) = with.upgrade() {
                    this.change(|dialog| dialog.pick(chat, on));
                }
            });
            Self {
                context: context.clone(),
                frame,
                text,
                preview,
                pictures: EMOJI.iter().map(|emoji| picture(emoji)).collect(),
                picker,
                save,
                dialog: RefCell::new(dialog),
            }
        });
        let body = &this.frame.body;
        body.append(&top);
        body.append(&this.icons());
        let with = Rc::downgrade(&this);
        body.append(&hue_picker(Some(hue), false, move |hue| {
            if let (Some(this), Some(hue)) = (with.upgrade(), hue) {
                this.change(|dialog| dialog.draft.hue = hue);
            }
        }));
        body.append(&this.picker.root);
        this.listen();
        this.draw();
        this
    }

    fn icons(self: &Rc<Self>) -> gtk::Box {
        let grid = gtk::Grid::builder()
            .css_classes(["pictures"])
            .column_homogeneous(true)
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        name(&grid, "Icon");
        for (at, (button, emoji)) in (0..).zip(self.pictures.iter().zip(EMOJI)) {
            let with = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = with.upgrade() {
                    this.change(|dialog| emoji.clone_into(&mut dialog.draft.emoji));
                }
            });
            grid.attach(button, at % ACROSS, at / ACROSS, 1, 1);
        }
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["labelled"])
            .build();
        root.append(&heading("Icon"));
        root.append(&grid);
        root
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.text.connect_text_notify(move |text| {
            if let Some(this) = with.upgrade() {
                this.change(|dialog| dialog.draft.name = text.text().into());
            }
        });
        let done = {
            let with = Rc::downgrade(self);
            move || {
                if let Some(this) = with.upgrade() {
                    this.done();
                }
            }
        };
        on_enter(&self.frame.body, done.clone());
        self.save.connect_clicked(move |_| done());
    }

    fn change(&self, change: impl FnOnce(&mut SpaceDialog)) {
        change(&mut self.dialog.borrow_mut());
        self.draw();
    }

    fn draw(&self) {
        let dialog = self.dialog.borrow();
        self.preview.set_text(&dialog.face());
        let hue = hue_class(dialog.draft.hue.get());
        self.preview.set_css_classes(&["space-preview", &hue]);
        for (button, emoji) in self.pictures.iter().zip(EMOJI) {
            let is_on = dialog.draft.emoji == emoji;
            button.mark("checked", is_on);
            set_checked(button, is_on);
        }
        self.save.set_label(&dialog.confirm());
        self.save.set_sensitive(dialog.is_ready());
        self.picker.draw(&dialog);
    }

    fn done(&self) {
        let dialog = self.dialog.borrow();
        if dialog.is_ready() {
            dialog.save(&self.context.app);
            dismiss(&self.context);
        }
    }
}

fn picture(emoji: &str) -> gtk::Button {
    let (text, label) = match emoji {
        "" => ("Aa", "Initials"),
        emoji => (emoji, emoji),
    };
    let button = gtk::Button::builder()
        .label(text)
        .css_classes(["picture-choice"])
        .accessible_role(gtk::AccessibleRole::Radio)
        .build();
    button.mark("initials", emoji.is_empty());
    name(&button, label);
    button
}

impl Dialog for Space {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        self.draw();
        true
    }
}
