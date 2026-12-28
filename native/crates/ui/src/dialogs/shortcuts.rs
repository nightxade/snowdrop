//! Every key that does something.

use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::{Shortcut, shortcuts};

use super::details::{column, says};
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::{key_caps, line, name};
use crate::tab_stop::tab_stop;

pub struct Shortcuts {
    frame: Frame,
    /// Takes the keyboard, so that the sheet can be scrolled with it.
    groups: gtk::Box,
}

impl Shortcuts {
    pub fn new(context: &Context) -> Rc<Self> {
        let frame = Frame::new(Size::Large, gtk::AccessibleRole::Dialog);
        frame.say(
            "Keyboard shortcuts",
            Some("Includes your own changes. Rebind any of these in Settings → Keybinds."),
        );
        let groups = tab_stop(
            "shortcut-groups",
            gtk::Orientation::Vertical,
            gtk::AccessibleRole::Region,
        );
        name(&groups, "Shortcuts");
        // It shows that it has the keyboard only to those who came back to it.
        groups.add_css_class("unvisited");
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(|focus| {
            if let Some(groups) = focus.widget() {
                groups.remove_css_class("unvisited");
            }
        });
        groups.add_controller(focus);
        frame.body.append(&groups);

        let close = button("Close", Variant::Ghost);
        let with = context.clone();
        close.connect_clicked(move |_| dismiss(&with));
        let edit = button("Edit shortcuts", Variant::Primary);
        let with = context.clone();
        edit.connect_clicked(move |_| {
            let page = Some("keybinds".to_owned());
            let ui = &with.app.stores.ui;
            ui.update(|ui| ui.open_modal(Modal::Settings { page }));
        });
        frame.end_with(&[&close, &edit]);

        for (title, shortcuts) in shortcuts(&context.app) {
            groups.append(&group(&title, &shortcuts));
        }
        Rc::new(Self { frame, groups })
    }
}

pub fn group(title: &str, shortcuts: &[Shortcut]) -> gtk::Box {
    let group = column("shortcut-group");
    let heading = says("shortcut-heading", title);
    heading.set_accessible_role(gtk::AccessibleRole::Heading);
    group.append(&heading);
    for shortcut in shortcuts {
        group.append(&row(shortcut));
    }
    group
}

fn row(shortcut: &Shortcut) -> gtk::Box {
    let row = gtk::Box::builder().css_classes(["shortcut-row"]).build();
    let title = line("shortcut-title");
    title.set_text(&shortcut.title);
    row.append(&title);
    let ways = gtk::Box::builder()
        .css_classes(["shortcut-ways"])
        .valign(gtk::Align::Center)
        .build();
    for (at, keys) in shortcut.ways.iter().enumerate() {
        // "g g / G" would read as three keys in a row without it.
        if at > 0 && shortcut.is_sequence {
            ways.append(&says("shortcut-or", "/"));
        }
        let way = gtk::Box::builder().css_classes(["shortcut-way"]).build();
        for key in keys {
            way.append(&key_caps(key));
        }
        ways.append(&way);
    }
    row.append(&ways);
    row
}

impl Dialog for Shortcuts {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.groups.clone().upcast()
    }

    /// Nothing can change them while the sheet is over everything.
    fn refresh(&self) -> bool {
        true
    }
}
