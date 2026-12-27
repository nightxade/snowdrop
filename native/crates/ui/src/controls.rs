//! What the user fills in: fields, choices and the buttons below them.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::spaces::Hue;
use snowdrop_view::dialog::LONGEST_NAME;

use crate::icon::{Icon, Shape};
use crate::parts::{hue_class, icon_button, name};
use crate::style::Mark;
use crate::wrap::wrapping;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn button(label: &str, variant: Variant) -> gtk::Button {
    let class = match variant {
        Variant::Primary => "primary",
        Variant::Secondary => "secondary",
        Variant::Ghost => "ghost",
        Variant::Danger => "danger",
    };
    gtk::Button::builder()
        .label(label)
        .css_classes(["button", class])
        .build()
}

/// Says what the group of controls below it is for.
pub fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["field-label"])
        .xalign(0.0)
        .build()
}

/// A line to type a name in, under its label. The second is what is typed into.
pub fn name_field(label: &str, value: &str, example: &str) -> (gtk::Box, gtk::Text) {
    let text = gtk::Text::builder()
        .css_classes(["input"])
        .text(value)
        .placeholder_text(example)
        .max_length(i32::try_from(LONGEST_NAME).unwrap_or(0))
        .hexpand(true)
        .build();
    name(&text, label);
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["labelled"])
        .hexpand(true)
        .build();
    root.append(&heading(label));
    root.append(&field(&[text.upcast_ref()], ""));
    (root, text)
}

/// A line to search in. Escape clears it before it does anything else.
pub fn search_field(label: &str, example: &str) -> (gtk::Box, gtk::Text) {
    let text = gtk::Text::builder()
        .css_classes(["input"])
        .placeholder_text(example)
        .hexpand(true)
        .build();
    name(&text, label);
    let clear = icon_button(Shape::X, "Clear search", "clear");
    clear.set_tooltip_text(None);
    clear.set_child(Some(&Icon::new(Shape::X, 16)));
    clear.set_visible(false);
    let into = text.clone();
    clear.connect_clicked(move |_| {
        into.set_text("");
        into.grab_focus();
    });
    let shown = clear.clone();
    text.connect_text_notify(move |text| shown.set_visible(!text.text().is_empty()));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |keys, key, _, _| {
        let text = keys.widget().and_downcast::<gtk::Text>();
        match text.filter(|text| key == gdk::Key::Escape && !text.text().is_empty()) {
            Some(text) => {
                text.set_text("");
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
    text.add_controller(keys);
    let glass = Icon::new(Shape::Search, 16);
    let parts = [glass.upcast_ref(), text.upcast_ref(), clear.upcast_ref()];
    (field(&parts, "small"), text)
}

fn field(parts: &[&gtk::Widget], class: &str) -> gtk::Box {
    let field = gtk::Box::builder().css_classes(["field"]).build();
    if !class.is_empty() {
        field.add_css_class(class);
    }
    for part in parts {
        field.append(*part);
    }
    field
}

/// Enter in `form` is the same as its last button, unless it is on a button.
pub fn on_enter(form: &gtk::Box, done: impl Fn() + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let done = Rc::new(done);
    let on_choice = Rc::clone(&done);
    keys.connect_key_pressed(move |keys, key, _, _| {
        let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
        let focus = keys.widget().and_then(|form| form.root()?.focus());
        // A field is not left out: it says so itself, once an input method is done with the key.
        if is_enter && focus.is_some_and(|focus| focus.is::<gtk::CheckButton>()) {
            on_choice();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    form.add_controller(keys);
    for text in texts_in(form.upcast_ref()) {
        let done = Rc::clone(&done);
        text.connect_activate(move |_| done());
    }
}

fn texts_in(widget: &gtk::Widget) -> Vec<gtk::Text> {
    if let Some(text) = widget.downcast_ref::<gtk::Text>() {
        return vec![text.clone()];
    }
    let children = std::iter::successors(widget.first_child(), WidgetExt::next_sibling);
    children.flat_map(|child| texts_in(&child)).collect()
}

/// A box to tick, with `children` beside it. All of the row is the box.
#[derive(Clone, Debug)]
pub struct Tick {
    pub root: gtk::CheckButton,
    /// The box itself.
    pub mark: gtk::Box,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
}

impl Tick {
    pub fn new(class: &str, children: &[&gtk::Widget], ticked: impl Fn(bool) + 'static) -> Self {
        let mark = gtk::Box::builder()
            .css_classes(["check-box"])
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        let check = Icon::new(Shape::Check, 14);
        check.set_hexpand(true);
        mark.append(&check);
        let line = crate::parts::row(&[mark.upcast_ref()]);
        for child in children {
            line.append(*child);
        }
        let root = gtk::CheckButton::builder()
            .child(&line)
            .css_classes([class])
            .build();
        let drawing: Rc<Cell<bool>> = Rc::default();
        let quiet = Rc::clone(&drawing);
        root.connect_toggled(move |root| {
            root.mark("checked", root.is_active());
            if !quiet.get() {
                ticked(root.is_active());
            }
        });
        Self {
            root,
            mark,
            drawing,
        }
    }

    pub fn set(&self, on: bool) {
        self.drawing.set(true);
        self.root.set_active(on);
        self.drawing.set(false);
    }
}

/// The colours of the palette. `none` offers to have no colour, too.
pub fn hue_picker(
    current: Option<Hue>,
    none: bool,
    picked: impl Fn(Option<Hue>) + 'static,
) -> gtk::Box {
    let line = wrapping("hues");
    line.set_accessible_role(gtk::AccessibleRole::RadioGroup);
    name(&line, "Colour");
    let picked = Rc::new(picked);
    let hues = (1..=12u8).map(|slot| Some(Hue::new(slot.into())));
    let choices = none.then_some(None).into_iter().chain(hues);
    let mut first: Option<gtk::CheckButton> = None;
    for hue in choices {
        let swatch = gtk::Box::builder()
            .css_classes(["swatch"])
            .halign(gtk::Align::Center)
            .build();
        swatch.add_css_class(&hue.map_or("none".to_owned(), |hue| hue_class(hue.get())));
        let label = hue.map_or("No colour".to_owned(), |hue| {
            format!("Colour {}", hue.get())
        });
        let choice = gtk::CheckButton::builder()
            .child(&swatch)
            .css_classes(["hue-choice"])
            .active(hue == current)
            .tooltip_text(&label)
            .build();
        choice.mark("checked", hue == current);
        name(&choice, &label);
        choice.set_group(first.as_ref());
        first.get_or_insert_with(|| choice.clone());
        let picked = Rc::clone(&picked);
        choice.connect_toggled(move |choice| {
            choice.mark("checked", choice.is_active());
            if choice.is_active() {
                picked(hue);
            }
        });
        line.append(&choice);
    }
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["labelled"])
        .build();
    root.append(&heading("Colour"));
    root.append(&line);
    root
}
