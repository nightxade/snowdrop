//! What is above the first message: who the chat is with, or placeholders for what still loads.

use std::cell::RefCell;

use gtk::prelude::*;
use snowdrop_view::{Intro, Portraits, Start};

use crate::avatar::Avatar;
use crate::icon::{Icon, Shape};
use crate::style::Mark;

/// How wide the lines of the placeholders are, in fiftieths of the row.
const WIDTHS: [i32; 8] = [31, 19, 40, 27, 35, 22, 33, 15];
const WHOLE: i32 = 50;

pub struct Top {
    pub root: gtk::Box,
    portraits: Portraits,
    shown: RefCell<Option<Start>>,
}

impl Top {
    pub fn new(portraits: &Portraits) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        Self {
            root,
            portraits: portraits.clone(),
            shown: RefCell::default(),
        }
    }

    pub fn draw(&self, start: &Start) {
        if self.shown.borrow().as_ref() == Some(start) {
            return;
        }
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.root.append(&match start {
            Start::Loading(rows) => skeleton(*rows),
            Start::Intro(intro) => introduction(&self.portraits, intro),
        });
        self.shown.replace(Some(start.clone()));
    }
}

fn introduction(portraits: &Portraits, intro: &Intro) -> gtk::Box {
    let title = said("intro-title", &intro.title);
    title.set_accessible_role(gtk::AccessibleRole::Heading);
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["intro"])
        .build();
    root.hook("conversation-intro");
    if let Some(face) = &intro.face {
        let avatar = Avatar::revealing(portraits, 80);
        avatar.draw(face);
        avatar.root.set_halign(gtk::Align::Start);
        root.append(&avatar.root);
    }
    root.append(&title);
    root.append(&said("intro-text", &intro.text));
    if let Some(safety) = intro.safety {
        let hint = gtk::Box::builder().css_classes(["intro-hint"]).build();
        hint.append(&Icon::new(Shape::ShieldCheck, 14));
        hint.append(&said("intro-hint-text", safety));
        root.append(&hint);
    }
    if let Some(older) = intro.older {
        root.append(&said("intro-note", older));
    }
    root
}

fn said(class: &str, text: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(text)
        .xalign(0.0)
        .halign(gtk::Align::Start)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

fn skeleton(rows: usize) -> gtk::Box {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["history-skeleton"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    root.hook("history-skeleton");
    for at in 0..rows {
        let name = gtk::Box::builder()
            .css_classes(["skeleton", if at % 3 == 0 { "long" } else { "short" }])
            .halign(gtk::Align::Start)
            .build();
        let lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["skeleton-lines"])
            .hexpand(true)
            .build();
        lines.append(&name);
        lines.append(&bar(WIDTHS[at % WIDTHS.len()]));
        if at % 2 == 0 {
            lines.append(&bar(WIDTHS[(at + 3) % WIDTHS.len()]));
        }
        let face = gtk::Box::builder()
            .css_classes(["skeleton", "face"])
            .valign(gtk::Align::Start)
            .build();
        let row = gtk::Box::builder().css_classes(["skeleton-row"]).build();
        row.append(&face);
        row.append(&lines);
        root.append(&row);
    }
    root
}

/// As wide as so many fiftieths of the room there is.
fn bar(width: i32) -> gtk::Grid {
    let grid = gtk::Grid::builder().column_homogeneous(true).build();
    let empty = || gtk::Box::builder().hexpand(true).build();
    let bar = empty();
    bar.add_css_class("skeleton");
    grid.attach(&bar, 0, 0, width, 1);
    grid.attach(&empty(), width, 0, WHOLE - width, 1);
    grid
}
