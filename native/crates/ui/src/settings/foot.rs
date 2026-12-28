//! What a page says at the bottom of the window while something on it is not saved.

use gtk::accessible::Property;
use gtk::prelude::*;

use crate::controls::{Variant, button};
use crate::parts::holds_focus;
use crate::wrap::wrapping;

pub struct Unsaved {
    pub root: gtk::Box,
    pub discard: gtk::Button,
    pub save: gtk::Button,
}

impl Unsaved {
    pub fn new(text: &str, save: &gtk::Button) -> Self {
        let root = wrapping("unsaved-bar");
        root.set_visible(false);
        root.set_accessible_role(gtk::AccessibleRole::Region);
        root.update_property(&[Property::Label("Unsaved changes")]);
        let says = gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["unsaved-text"])
            .build();
        let discard = button("Discard changes", Variant::Secondary);
        let buttons = gtk::Box::builder().css_classes(["unsaved-buttons"]).build();
        buttons.append(&discard);
        buttons.append(save);
        root.append(&says);
        root.append(&buttons);
        Self {
            root,
            discard,
            save: save.clone(),
        }
    }

    /// `go_back` gives the focus that would go with it to something else.
    pub fn show(&self, shows: bool, go_back: impl FnOnce()) {
        if !shows && holds_focus(&self.root) {
            go_back();
        }
        self.root.set_visible(shows);
    }
}
