//! The field for the name of a group.

use std::cell::RefCell;

use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_view::dialog::group::{Doing, GroupForm, Left};

use crate::controls::{Line, heading, set_busy};
use crate::photo::Counter;

/// The line the name of a group is typed in.
pub struct NameLine {
    pub line: Line,
    left: Counter,
}

impl NameLine {
    pub fn new(label: &str) -> Self {
        let line = Line::new(label, "");
        line.root.prepend(&heading(label));
        line.text
            .update_property(&[gtk::accessible::Property::Required(true)]);
        let left = Counter::new();
        line.field.append(&left.0);
        Self { line, left }
    }

    pub fn draw(&self, name: &str, left: Option<Left>, busy: bool) {
        self.line.set_text(name);
        self.left.draw(left);
        // It keeps the focus.
        self.line.text.set_editable(!busy);
        set_busy(&self.line.field, busy);
    }
}

/// Puts the photo that was picked in the form, or says why it can't be.
pub fn take_photo(form: &RefCell<GroupForm>, doing: &Doing, told: Option<Result<Media, String>>) {
    let failure = match told {
        Some(Ok(photo)) => {
            form.borrow_mut().photo = Some(photo);
            None
        }
        Some(Err(why)) => Some(why),
        None => None,
    };
    doing.say(failure);
}
