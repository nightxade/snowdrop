//! Gives a folder or a category its name, and a folder its colour.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::dialog::{CategoryDialog, FolderDialog};

use crate::context::Context;
use crate::controls::{Variant, button, hue_picker, name_field, on_enter};
use crate::modal::{Dialog, Frame, Size, dismiss};

enum Named {
    Folder(FolderDialog),
    Category(CategoryDialog),
}

impl Named {
    fn is_ready(&self) -> bool {
        match self {
            Self::Folder(folder) => folder.is_ready(),
            Self::Category(category) => category.is_ready(),
        }
    }
}

pub struct Naming {
    context: Context,
    frame: Frame,
    text: gtk::Text,
    save: gtk::Button,
    named: RefCell<Named>,
}

impl Naming {
    pub fn folder(context: &Context, folder: FolderDialog) -> Rc<Self> {
        let (field, text) = name_field("Folder name", &folder.name, "");
        let hue = folder.hue;
        let this = Self::new(context, Named::Folder(folder), &field, text, "Save");
        this.frame.say("Edit folder", None);
        let with = Rc::downgrade(&this);
        let hues = hue_picker(hue, true, move |hue| {
            if let Some(this) = with.upgrade()
                && let Named::Folder(folder) = &mut *this.named.borrow_mut()
            {
                folder.hue = hue;
            }
        });
        this.frame.body.append(&hues);
        this
    }

    pub fn category(context: &Context, category: CategoryDialog) -> Rc<Self> {
        let (field, text) = name_field("Category name", &category.name, "e.g. Projects");
        let (title, description) = (category.title(), category.description());
        let confirm = category.confirm();
        let this = Self::new(context, Named::Category(category), &field, text, confirm);
        this.frame.say(title, description);
        this
    }

    fn new(
        context: &Context,
        named: Named,
        field: &gtk::Box,
        text: gtk::Text,
        confirm: &str,
    ) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.body.append(field);
        let cancel = button("Cancel", Variant::Ghost);
        let with = context.clone();
        cancel.connect_clicked(move |_| dismiss(&with));
        let save = button(confirm, Variant::Primary);
        save.set_sensitive(named.is_ready());
        frame.end_with(&[&cancel, &save]);
        let this = Rc::new(Self {
            context: context.clone(),
            frame,
            text,
            save,
            named: RefCell::new(named),
        });
        let with = Rc::downgrade(&this);
        this.text.connect_text_notify(move |text| {
            if let Some(this) = with.upgrade() {
                this.call(text.text().into());
            }
        });
        let done = {
            let with = Rc::downgrade(&this);
            move || {
                if let Some(this) = with.upgrade() {
                    this.done();
                }
            }
        };
        on_enter(&this.frame.body, done.clone());
        this.save.connect_clicked(move |_| done());
        this
    }

    fn call(&self, name: String) {
        let mut named = self.named.borrow_mut();
        match &mut *named {
            Named::Folder(folder) => folder.name = name,
            Named::Category(category) => category.name = name,
        }
        self.save.set_sensitive(named.is_ready());
    }

    fn done(&self) {
        let named = self.named.borrow();
        if !named.is_ready() {
            return;
        }
        match &*named {
            Named::Folder(folder) => folder.save(&self.context.app),
            Named::Category(category) => category.save(&self.context.app),
        }
        dismiss(&self.context);
    }
}

impl Dialog for Naming {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }
}
