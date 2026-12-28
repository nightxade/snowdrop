//! Something that is out of the way until the user asks for it.

use gtk::prelude::*;

use crate::icon::{Icon, Shape};
use crate::parts::{name, set_expanded};

/// The button that shows and hides `what`, which is hidden at first.
pub fn disclosure(label: &str, what: &impl IsA<gtk::Widget>) -> gtk::Button {
    let line = gtk::Box::builder().css_classes(["disclosure-line"]).build();
    let icon = Icon::new(Shape::ChevronRight, 14);
    line.append(&icon);
    line.append(&gtk::Label::new(Some(label)));
    let button = gtk::Button::builder()
        .child(&line)
        .css_classes(["disclosure"])
        .halign(gtk::Align::Start)
        .build();
    name(&button, label);
    set_expanded(&button, false);
    what.set_visible(false);
    let (what, icon) = (what.downgrade(), icon.downgrade());
    button.connect_clicked(move |button| {
        if let Some((what, icon)) = what.upgrade().zip(icon.upgrade()) {
            let opens = !what.get_visible();
            what.set_visible(opens);
            set_expanded(button, opens);
            icon.set_shape(if opens {
                Shape::ChevronDown
            } else {
                Shape::ChevronRight
            });
        }
    });
    button
}
