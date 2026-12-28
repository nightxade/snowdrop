//! The screens before there are chats to show: the app's mark, and below it one card at a time.

mod disclosure;
mod gate;
mod key;
mod locked;
mod set_up;
mod start_fresh;

pub use gate::{GateOptions, GateWindow};

use gtk::prelude::*;

use crate::arrange::{Place, Plan, Scale, arranged, px};
use crate::controls::Alert;
use crate::icon::{self, Icon, Shape};
use crate::style::Mark;

/// One child in the middle, as wide as there is room for up to a limit.
struct Middle {
    width: f64,
    scale: Scale,
}

impl Plan for Middle {
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let widths = children
            .iter()
            .map(|child| child.measure(gtk::Orientation::Horizontal, -1).0);
        let least = widths.max().unwrap_or_default();
        (least, least.max(px(self.width * (self.scale)())))
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let wide = width.min(px(self.width * (self.scale)()));
        let place = |child: &gtk::Widget| Place {
            x: (width - wide) / 2,
            y: 0,
            width: wide,
            height: child.measure(gtk::Orientation::Vertical, wide).1,
        };
        children.iter().map(place).collect()
    }
}

/// The place such a screen has: the mark and the name above what is put in `column`.
pub struct Ground {
    pub root: gtk::ScrolledWindow,
    pub column: gtk::Box,
}

impl Ground {
    pub fn new(scale: Scale) -> Self {
        let brand = gtk::Box::builder()
            .css_classes(["first-brand"])
            .halign(gtk::Align::Center)
            .build();
        brand.append(&icon::Mark::new(40));
        let name = gtk::Label::builder()
            .label("Snowdrop")
            .css_classes(["first-wordmark"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        brand.append(&name);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-column"])
            .build();
        column.append(&brand);
        let middle = arranged(
            "first-middle",
            Middle {
                width: 720.0,
                scale,
            },
        );
        middle.set_valign(gtk::Align::Center);
        middle.append(&column);
        let screen = gtk::Box::builder().css_classes(["first-screen"]).build();
        middle.set_hexpand(true);
        screen.append(&middle);
        let root = gtk::ScrolledWindow::builder()
            .child(&screen)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .css_classes(["first"])
            .hexpand(true)
            .vexpand(true)
            .build();
        root.hook("welcome");
        Self { root, column }
    }
}

/// A title, what it is about, and what can be done.
pub struct Card {
    pub root: gtk::Box,
    pub error: Alert,
}

pub fn said(class: &str, text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes([class])
        .xalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build()
}

impl Card {
    pub fn new(shape: Option<Shape>, title: &str, about: &str) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-card"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        crate::parts::name(&root, title);
        let top = gtk::Box::builder().css_classes(["first-title-row"]).build();
        if let Some(shape) = shape {
            top.append(&Icon::new(shape, 20));
        }
        let title = said("first-title", title);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        title.set_hexpand(true);
        top.append(&title);
        root.append(&top);
        root.append(&said("first-lede", about));
        let error = Alert::new();
        error.0.add_css_class("first-error");
        Self { root, error }
    }

    pub fn add(&self, part: &impl IsA<gtk::Widget>) {
        self.root.append(part);
    }

    pub fn end_with(&self, buttons: &[&gtk::Button]) {
        self.add(&actions(buttons));
    }
}

/// Buttons side by side.
pub fn actions(buttons: &[&gtk::Button]) -> gtk::Box {
    let line = gtk::Box::builder().css_classes(["first-actions"]).build();
    for button in buttons {
        line.append(*button);
    }
    line
}

/// What the ground shows at a time.
pub trait Shown {
    fn root(&self) -> &gtk::Box;
    /// Where the user starts, if there is anything to do.
    fn first(&self) -> Option<gtk::Widget>;
}
