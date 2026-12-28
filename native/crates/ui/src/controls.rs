//! What the user fills in: fields, choices and the buttons below them.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::{Property, State};
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::spaces::Hue;
use snowdrop_view::dialog::LONGEST_NAME;

use crate::choices;
use crate::icon::{Icon, Shape};
use crate::parts::{hue_class, icon_button, let_text_flow, name};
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

/// It is doing what it was asked. It is not disabled: what has the focus keeps it.
pub fn set_busy(widget: &impl IsA<gtk::Widget>, busy: bool) {
    let widget = widget.upcast_ref::<gtk::Widget>();
    widget.mark("busy", busy);
    widget.update_state(&[State::Busy(busy)]);
}

/// A button with a picture before its word.
pub fn with_icon(shape: Shape, label: &str) -> gtk::Button {
    Doer::new(shape, label, Variant::Secondary).button
}

/// A button whose picture turns while what it does takes time.
#[derive(Clone)]
pub struct Doer {
    pub button: gtk::Button,
    shape: Shape,
    icon: Icon,
    label: gtk::Label,
}

impl Doer {
    pub fn new(shape: Shape, label: &str, variant: Variant) -> Self {
        let button = button("", variant);
        let line = gtk::Box::builder().css_classes(["with-icon"]).build();
        let (icon, text) = (Icon::new(shape, 16), gtk::Label::new(Some(label)));
        line.append(&icon);
        line.append(&text);
        button.set_child(Some(&line));
        name(&button, label);
        Self {
            button,
            shape,
            icon,
            label: text,
        }
    }

    /// Hears each press while it does nothing yet. What is given is this button: one that `act`
    /// kept by itself would never be freed.
    pub fn on_press(&self, act: impl Fn(&Self) + 'static) {
        let (shape, icon, label) = (self.shape, self.icon.downgrade(), self.label.downgrade());
        self.button.connect_clicked(move |button| {
            let (Some(icon), Some(label)) = (icon.upgrade(), label.upgrade()) else {
                return;
            };
            let button = button.clone();
            let this = Self {
                button,
                shape,
                icon,
                label,
            };
            if !this.is_busy() {
                act(&this);
            }
        });
    }

    pub fn say(&self, label: &str) {
        self.label.set_text(label);
        name(&self.button, label);
    }

    pub fn set_busy(&self, busy: bool) {
        let shape = if busy { Shape::Loader } else { self.shape };
        self.icon.set_shape(shape);
        self.icon.mark("spinning", busy);
        set_busy(&self.button, busy);
    }

    pub fn show_icon(&self, shown: bool) {
        self.icon.set_visible(shown);
    }

    pub fn is_busy(&self) -> bool {
        self.button.has_css_class("data-busy")
    }
}

/// Why something did not work. It is read out, and takes no room while there is nothing to say.
#[derive(Clone, Debug)]
pub struct Alert(pub gtk::Label);

impl Alert {
    pub fn new() -> Self {
        let label = gtk::Label::builder()
            .css_classes(["error"])
            .wrap(true)
            .xalign(0.0)
            .accessible_role(gtk::AccessibleRole::Alert)
            .visible(false)
            .build();
        Self(label)
    }

    pub fn say(&self, why: Option<&str>) {
        let why = why.unwrap_or_default();
        self.0.set_visible(!why.is_empty());
        if self.0.text() != why {
            self.0.set_text(why);
            if !why.is_empty() {
                let priority = gtk::AccessibleAnnouncementPriority::High;
                self.0.announce(why, priority);
            }
        }
    }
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

/// A line to type in, whose name is beside it.
pub fn text_field(label: &str, example: &str, longest: usize) -> (gtk::Box, gtk::Text) {
    let text = gtk::Text::builder()
        .css_classes(["input"])
        .placeholder_text(example)
        .max_length(i32::try_from(longest).unwrap_or(0))
        .hexpand(true)
        .build();
    name(&text, label);
    (field(&[text.upcast_ref()], ""), text)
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

/// A line to type in, with room for a word about it below.
pub struct Line {
    pub root: gtk::Box,
    pub field: gtk::Box,
    pub text: gtk::Text,
    hint: gtk::Label,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
    /// GTK is still at what was typed.
    typing: Rc<Cell<bool>>,
}

impl Line {
    pub fn new(label: &str, example: &str) -> Self {
        let text = gtk::Text::builder()
            .css_classes(["input"])
            .placeholder_text(example)
            .hexpand(true)
            .build();
        name(&text, label);
        let field = field(&[text.upcast_ref()], "");
        let hint = gtk::Label::builder()
            .css_classes(["hint"])
            .xalign(0.0)
            .visible(false)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["labelled"])
            .build();
        root.append(&field);
        root.append(&hint);
        Self {
            root,
            field,
            text,
            hint,
            drawing: Rc::default(),
            typing: Rc::default(),
        }
    }

    pub fn on_change(&self, changed: impl Fn(&str) + 'static) {
        let (drawing, typing) = (Rc::clone(&self.drawing), Rc::clone(&self.typing));
        self.text.connect_text_notify(move |text| {
            if !drawing.get() {
                typing.set(true);
                changed(&text.text());
                typing.set(false);
            }
        });
    }

    /// Shows `now`, which is what was typed or what is left of it.
    pub fn set_text(&self, now: &str) {
        let before = self.text.text();
        if before == now {
            return;
        }
        let (text, now) = (self.text.clone(), now.to_owned());
        let drawing = Rc::clone(&self.drawing);
        let set = move || {
            // More was typed meanwhile, and what is left of that is on its way.
            if text.text() != before {
                return;
            }
            let at = text.position();
            drawing.set(true);
            text.set_text(&now);
            drawing.set(false);
            text.set_position(at);
        };
        if self.typing.get() {
            glib::idle_add_local_once(set);
        } else {
            set();
        }
    }

    pub fn say(&self, hint: Option<&str>, is_error: bool) {
        self.hint.set_text(hint.unwrap_or_default());
        self.hint.set_visible(hint.is_some());
        self.hint.mark("error", is_error);
        self.field.mark("invalid", is_error);
    }
}

/// Room for more than one line of text. It grows with what is in it.
pub struct Area {
    pub root: gtk::ScrolledWindow,
    pub text: gtk::TextView,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
}

impl Area {
    pub fn new(label: &str) -> Self {
        let text = gtk::TextView::builder()
            .css_classes(["area-text"])
            .accepts_tab(false)
            .build();
        let_text_flow(&text);
        name(&text, label);
        let root = gtk::ScrolledWindow::builder()
            .css_classes(["area"])
            .child(&text)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        // It takes the height its text had when it did not know its width yet: ask it again.
        let of = text.downgrade();
        root.vadjustment().connect_upper_notify(move |_| {
            let of = of.clone();
            glib::idle_add_local_once(move || {
                if let Some(text) = of.upgrade() {
                    text.queue_resize();
                }
            });
        });
        Self {
            root,
            text,
            drawing: Rc::default(),
        }
    }

    pub fn on_change(&self, changed: impl Fn(&str) + 'static) {
        let drawing = Rc::clone(&self.drawing);
        self.text.buffer().connect_changed(move |buffer| {
            if !drawing.get() {
                let (start, end) = buffer.bounds();
                changed(&buffer.text(&start, &end, false));
            }
        });
    }

    pub fn set_text(&self, now: &str) {
        let buffer = self.text.buffer();
        let (start, end) = buffer.bounds();
        if buffer.text(&start, &end, false) == now {
            return;
        }
        let at = buffer.cursor_position();
        self.drawing.set(true);
        // There is no undoing into what it was before.
        buffer.begin_irreversible_action();
        buffer.set_text(now);
        buffer.end_irreversible_action();
        self.drawing.set(false);
        buffer.place_cursor(&buffer.iter_at_offset(at));
    }

    pub fn set_busy(&self, busy: bool) {
        self.text.set_editable(!busy);
        set_busy(&self.root, busy);
    }
}

/// Something that is on or off, with its name before it. All of the row is the switch.
pub struct Switch {
    pub root: gtk::CheckButton,
    about: gtk::Label,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
}

impl Switch {
    pub fn new(label: &str, on: bool) -> Self {
        let thumb = gtk::Box::builder()
            .css_classes(["switch-thumb"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();
        let track = gtk::Box::builder()
            .css_classes(["switch"])
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        track.append(&thumb);
        let text = gtk::Label::builder()
            .css_classes(["switch-label"])
            .label(label)
            .xalign(0.0)
            .hexpand(true)
            .build();
        let about = gtk::Label::builder()
            .css_classes(["switch-about"])
            .xalign(0.0)
            .visible(false)
            .build();
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .build();
        words.append(&text);
        words.append(&about);
        let root = gtk::CheckButton::builder()
            .child(&crate::parts::row(&[
                words.upcast_ref(),
                track.upcast_ref(),
            ]))
            .css_classes(["switch-row"])
            .accessible_role(gtk::AccessibleRole::Switch)
            .active(on)
            .build();
        name(&root, label);
        root.mark("checked", on);
        Self {
            root,
            about,
            drawing: Rc::default(),
        }
    }

    /// One whose name is said beside it.
    pub fn alone(label: &str, on: bool) -> Self {
        let switch = Self::new(label, on);
        if let Some(words) = switch.about.parent() {
            words.set_visible(false);
        }
        switch
    }

    /// A word on how it is now, below its name.
    pub fn describe(&self, about: &str) {
        self.about.set_text(about);
        self.about.set_visible(true);
        self.root.update_property(&[Property::Description(about)]);
    }

    pub fn set(&self, on: bool) {
        self.drawing.set(true);
        self.root.set_active(on);
        self.drawing.set(false);
    }

    pub fn on_change(&self, changed: impl Fn(bool) + 'static) {
        let drawing = Rc::clone(&self.drawing);
        self.root.connect_toggled(move |root| {
            root.mark("checked", root.is_active());
            if !drawing.get() {
                changed(root.is_active());
            }
        });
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
    choices::steer(&line);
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

/// One of a few, side by side. The arrows go from one to the next, and take it.
pub struct Segments<T> {
    pub root: gtk::Box,
    choices: Rc<[(T, gtk::CheckButton)]>,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
}

impl<T: Copy + PartialEq + 'static> Segments<T> {
    pub fn new(label: &str, choices: &[(T, &str)], current: T) -> Self {
        let root = gtk::Box::builder()
            .css_classes(["segmented"])
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        choices::steer(&root);
        name(&root, label);
        let mut first: Option<gtk::CheckButton> = None;
        let choices = choices.iter().map(|&(value, label)| {
            let says = gtk::Label::builder().label(label).hexpand(true).build();
            let choice = gtk::CheckButton::builder()
                .child(&says)
                .css_classes(["segment"])
                .active(value == current)
                .build();
            choice.mark("checked", value == current);
            name(&choice, label);
            choice.set_group(first.as_ref());
            first.get_or_insert_with(|| choice.clone());
            choice.connect_toggled(|choice| choice.mark("checked", choice.is_active()));
            root.append(&choice);
            (value, choice)
        });
        let choices = choices.collect();
        Self {
            root,
            choices,
            drawing: Rc::default(),
        }
    }

    pub fn on_change(&self, changed: impl Fn(T) + 'static) {
        let changed = Rc::new(changed);
        for (value, choice) in &*self.choices {
            let (value, drawing) = (*value, Rc::clone(&self.drawing));
            let changed = Rc::clone(&changed);
            choice.connect_toggled(move |choice| {
                if choice.is_active() && !drawing.get() {
                    changed(value);
                }
            });
        }
    }

    pub fn set(&self, value: T) {
        self.drawing.set(true);
        for (one, choice) in &*self.choices {
            if *one == value {
                choice.set_active(true);
            }
        }
        self.drawing.set(false);
    }
}
