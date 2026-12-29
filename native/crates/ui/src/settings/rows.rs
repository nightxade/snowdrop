//! What a page of the settings is made of: sections of rows, each row one setting.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_core::stores::settings::Settings;
use snowdrop_view::settings::pages::label_of;

use crate::arrange::{Beside, CONTROL, arranged};
use crate::context::Context;
use crate::controls::{Segments, Switch};
use crate::icon::{Icon, Shape};
use crate::line_length::in_lines_of;
use crate::select::Select;
use crate::style::Mark;

/// How long a line of a description is at most, in zeros.
pub const LINE: i32 = 62;

/// One setting. Cheap to clone.
#[derive(Clone)]
pub struct Row(Rc<Inner>);

struct Inner {
    id: String,
    root: gtk::Box,
    label: gtk::Label,
    about: gtk::Label,
    /// The same in pieces that look different.
    pieces: gtk::Box,
    note: gtk::Box,
    note_icon: RefCell<Option<Icon>>,
    note_text: gtk::Label,
    text: gtk::Box,
    /// What a search says, and what the page says.
    shows: Cell<[bool; 2]>,
}

/// A part of what is said about a setting.
#[derive(Clone, Copy, Debug)]
pub enum Piece<'a> {
    Plain(&'a str),
    Strong(&'a str),
    /// How something is, by a name the look knows and in words.
    Is(&'static str, &'a str),
}

/// How a note under a setting is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The control beside what it is called, where there is room.
    Beside,
    /// The same, but at the top: what is said changes with it, and it must not move.
    Top,
    Below,
}

fn words(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .halign(gtk::Align::Start)
        .build()
}

impl Row {
    /// Hears each press of a button. What is given is this row: a button in it that kept it by
    /// itself would never be freed.
    pub fn on_press(&self, button: &gtk::Button, act: impl Fn(&Self) + 'static) {
        let this = Rc::downgrade(&self.0);
        button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                act(&Self(this));
            }
        });
    }

    /// `id` is that of an entry the search knows, which also has its name.
    pub fn new(context: &Context, id: &str, way: Way) -> Self {
        let label = label_of(id);
        debug_assert!(label.is_some(), "no search would find {id}");
        Self::called(context, id, label.unwrap_or_default(), way)
    }

    pub fn called(context: &Context, id: &str, label_text: &str, way: Way) -> Self {
        let with = context.clone();
        let root = arranged(
            "setting-row",
            Beside {
                stacked: way == Way::Below,
                top: way == Way::Top,
                scale: Rc::new(move || with.scale()),
            },
        );
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["setting-text"])
            .build();
        let label = words("setting-label");
        label.set_text(label_text);
        let about = words("setting-about");
        about.set_visible(false);
        text.append(&label);
        text.append(&in_lines_of(LINE, &about));
        let pieces = gtk::Box::builder()
            .css_classes(["setting-pieces"])
            .visible(false)
            .build();
        text.append(&pieces);
        root.append(&text);
        let note = gtk::Box::builder()
            .css_classes(["setting-note"])
            .visible(false)
            .build();
        let note_text = words("setting-note-text");
        note_text.set_max_width_chars(1);
        note_text.set_hexpand(true);
        note_text.set_halign(gtk::Align::Fill);
        note.append(&note_text);
        let with = context.clone();
        about.connect_activate_link(move |_, link| {
            (with.open_link)(link);
            gtk::glib::Propagation::Stop
        });
        Self(Rc::new(Inner {
            id: id.to_owned(),
            root,
            label,
            about,
            pieces,
            note,
            note_icon: RefCell::default(),
            note_text,
            text,
            shows: Cell::new([true; 2]),
        }))
    }

    pub fn about(self, text: &str) -> Self {
        self.say(text);
        self
    }

    /// Says something else about it.
    pub fn say(&self, text: &str) {
        self.0.pieces.set_visible(false);
        self.0.about.set_text(text);
        self.0.about.set_visible(!text.is_empty());
    }

    /// The same with links and code in it.
    pub fn say_markup(&self, markup: &str) {
        self.0.about.set_markup(markup);
        self.0.about.set_visible(!markup.is_empty());
    }

    /// Says it in pieces, on one line.
    pub fn say_pieces(&self, pieces: &[Piece<'_>]) {
        let line = &self.0.pieces;
        while let Some(old) = line.first_child() {
            line.remove(&old);
        }
        for piece in pieces {
            let (text, class) = match piece {
                Piece::Plain(text) => (text, "plain"),
                Piece::Strong(text) => (text, "strong"),
                Piece::Is(_, text) => (text, "bright"),
            };
            if let Piece::Is(status, _) = piece {
                let dot = gtk::Box::builder()
                    .css_classes(["status-dot"])
                    .valign(gtk::Align::Center)
                    .build();
                dot.mark_as("status", status);
                line.append(&dot);
            }
            let label = gtk::Label::builder()
                .label(*text)
                .css_classes([class])
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            line.append(&label);
        }
        self.0.about.set_visible(false);
        line.set_visible(true);
    }

    /// What it is changed with.
    pub fn with(self, control: &impl IsA<gtk::Widget>) -> Self {
        let place = gtk::Box::builder().css_classes([CONTROL]).build();
        place.append(control);
        self.0.root.append(&place);
        control.upcast_ref::<gtk::Widget>().update_property(&[
            Property::Label(&self.0.label.text()),
            Property::Description(&self.0.about.text()),
        ]);
        // A click on the name is one on the control.
        let click = gtk::GestureClick::new();
        let control = control.clone().upcast::<gtk::Widget>().downgrade();
        click.connect_released(move |_, _, _, _| {
            let Some(control) = control.upgrade() else {
                return;
            };
            if !control.grab_focus() {
                control.child_focus(gtk::DirectionType::TabForward);
            }
            if control.is::<gtk::CheckButton>() {
                control.activate();
            }
        });
        self.0.label.add_controller(click);
        self
    }

    /// There is no use for it as things are.
    pub fn dim(&self, dim: bool) {
        self.0.root.mark("dim", dim);
    }

    /// More, below.
    pub fn add(&self, more: &impl IsA<gtk::Widget>) {
        self.0.root.append(more);
    }

    pub fn note(&self, tone: Tone, text: Option<&str>) {
        if let Some(gone) = self.0.note_icon.take() {
            self.0.note.remove(&gone);
        }
        self.write_note(tone, text);
    }

    fn write_note(&self, tone: Tone, text: Option<&str>) {
        let note = &self.0.note;
        if note.parent().is_none() {
            self.0.root.append(note);
        }
        let is_news = self.0.note_text.text() != text.unwrap_or_default();
        self.0.note_text.set_text(text.unwrap_or_default());
        note.mark("danger", tone == Tone::Danger);
        note.mark("warning", tone == Tone::Warning);
        note.mark("success", tone == Tone::Success);
        note.set_visible(text.is_some());
        if let Some(text) = text.filter(|_| is_news && tone != Tone::Info) {
            note.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    /// The same, with a picture before it.
    pub fn note_with(&self, shape: Shape, tone: Tone, text: Option<&str>) {
        let icon = Icon::new(shape, 14);
        icon.set_valign(gtk::Align::Center);
        self.0.note.prepend(&icon);
        if let Some(gone) = self.0.note_icon.replace(Some(icon)) {
            self.0.note.remove(&gone);
        }
        self.write_note(tone, text);
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    fn find(&self, found: Option<&HashSet<String>>) {
        let is_found = found.is_none_or(|found| found.contains(&self.0.id));
        self.show([is_found, self.0.shows.get()[1]]);
    }

    /// Whether there is a use for it as things are. It is not there without.
    pub fn set_wanted(&self, wanted: bool) {
        self.show([self.0.shows.get()[0], wanted]);
    }

    fn show(&self, shows: [bool; 2]) {
        self.0.shows.set(shows);
        self.0.root.set_visible(shows == [true; 2]);
    }

    /// Its section says what it is.
    pub fn wordless(self) -> Self {
        self.0.text.set_visible(false);
        self
    }
}

/// Rows that belong together. It shows as long as one of them does.
pub struct Section {
    root: gtk::Box,
    about: gtk::Label,
    /// What the text about it is in.
    lead: gtk::Box,
    lines: gtk::Box,
    rows: RefCell<Vec<Row>>,
}

impl Section {
    fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["setting-section"])
            .accessible_role(gtk::AccessibleRole::Region)
            .build();
        if let Some(title) = title {
            let heading = words("setting-heading");
            heading.set_text(title);
            heading.set_accessible_role(gtk::AccessibleRole::Heading);
            root.append(&heading);
            root.update_property(&[Property::Label(title)]);
        }
        let about = words("setting-about");
        about.set_visible(false);
        let lead = in_lines_of(LINE, &about);
        root.append(&lead);
        let lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.append(&lines);
        Self {
            root,
            about,
            lead,
            lines,
            rows: RefCell::default(),
        }
    }

    /// Something before its rows.
    pub fn lead(&self, widget: &impl IsA<gtk::Widget>) {
        self.root.insert_child_after(widget, Some(&self.lead));
    }

    /// Something after its rows.
    pub fn end(&self, widget: &impl IsA<gtk::Widget>) {
        self.root.append(widget);
    }

    /// Something about all of it.
    pub fn say(&self, text: &str) {
        self.about.set_text(text);
        self.about.set_visible(!text.is_empty());
    }

    pub fn add(&self, row: &Row) {
        self.lines.append(row.root());
        self.rows.borrow_mut().push(row.clone());
        let (section, lines) = (self.root.downgrade(), self.lines.downgrade());
        row.root().connect_visible_notify(move |_| {
            if let (Some(section), Some(lines)) = (section.upgrade(), lines.upgrade()) {
                let rows = std::iter::successors(lines.first_child(), WidgetExt::next_sibling);
                section.set_visible(rows.into_iter().any(|row| row.get_visible()));
            }
        });
    }
}

type Find = Box<dyn Fn(Option<&HashSet<String>>)>;

/// What is on one page, and what keeps it up to date.
pub struct Content {
    pub root: gtk::Box,
    sections: Vec<Rc<Section>>,
    /// What only shows without a search.
    around: Vec<gtk::Widget>,
    on_find: Vec<Find>,
    held: Vec<Box<dyn Any>>,
    foot: Option<gtk::Box>,
}

impl Content {
    pub fn new() -> Self {
        Self {
            root: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["setting-sections"])
                .build(),
            sections: Vec::new(),
            around: Vec::new(),
            on_find: Vec::new(),
            held: Vec::new(),
            foot: None,
        }
    }

    pub fn section(&mut self, title: Option<&str>) -> Rc<Section> {
        let section = Rc::new(Section::new(title));
        self.root.append(&section.root);
        self.sections.push(Rc::clone(&section));
        section
    }

    /// Something about the whole page, before what comes next.
    pub fn around(&mut self, widget: &impl IsA<gtk::Widget>) {
        self.root.append(widget);
        self.around.push(widget.clone().upcast());
    }

    /// The same, as a line of text.
    pub fn remark(&mut self, text: &str) {
        let remark = words("setting-remark");
        remark.set_text(text);
        self.around(&remark);
    }

    /// `find` hears what a search finds: for what is not in rows.
    pub fn on_find(&mut self, find: impl Fn(Option<&HashSet<String>>) + 'static) {
        self.on_find.push(Box::new(find));
    }

    /// Has this at the bottom of the window, over the page, while it is visible.
    pub fn set_foot(&mut self, foot: &gtk::Box) {
        self.foot = Some(foot.clone());
    }

    pub fn foot(&self) -> Option<&gtk::Box> {
        self.foot.as_ref()
    }

    /// Keeps it as long as the page is there.
    pub fn hold(&mut self, held: impl Any) {
        self.held.push(Box::new(held));
    }

    /// Shows only what was found; everything without a search.
    pub fn find(&self, found: Option<&HashSet<String>>) {
        for widget in &self.around {
            widget.set_visible(found.is_none());
        }
        for find in &self.on_find {
            find(found);
        }
        for section in &self.sections {
            for row in &*section.rows.borrow() {
                row.find(found);
            }
        }
    }

    /// `draw` hears what `select` gives, now and after each change.
    pub fn watch<T: PartialEq + 'static>(
        &mut self,
        context: &Context,
        select: impl Fn(&Settings) -> T + 'static,
        draw: impl Fn(&T) + 'static,
    ) {
        self.hold(context.app.stores.settings.watch(select, draw));
    }

    /// A row with a switch for one of the settings.
    pub fn switch(
        &mut self,
        context: &Context,
        id: &str,
        about: &str,
        get: fn(&Settings) -> bool,
        set: fn(&mut Settings, bool),
    ) -> Row {
        let switch = Switch::alone("", false);
        let row = Row::new(context, id, Way::Beside)
            .about(about)
            .with(&switch.root);
        let store = context.app.stores.settings.clone();
        switch.on_change(move |on| store.update(|settings| set(settings, on)));
        self.watch(context, get, move |&on| switch.set(on));
        row
    }

    /// A row with a few choices side by side.
    pub fn segments<T: Copy + PartialEq + 'static>(
        &mut self,
        context: &Context,
        row: Row,
        choices: &[(T, &str)],
        get: fn(&Settings) -> T,
        set: fn(&mut Settings, T),
    ) -> Row {
        let current = get(&context.app.stores.settings.get());
        let segments = Segments::new("", choices, current);
        let row = row.with(&segments.root);
        let store = context.app.stores.settings.clone();
        segments.on_change(move |value| store.update(|settings| set(settings, value)));
        self.watch(context, get, move |value| segments.set(*value));
        row
    }

    /// A row with a list that opens.
    pub fn select<T: Copy + PartialEq + 'static>(
        &mut self,
        context: &Context,
        row: Row,
        choices: &[(T, &str)],
        get: fn(&Settings) -> T,
        set: fn(&mut Settings, T),
    ) -> Row {
        let select = Select::new("", "", choices);
        let row = row.with(&select.root);
        let store = context.app.stores.settings.clone();
        select.on_change(move |value| store.update(|settings| set(settings, value)));
        self.watch(context, get, move |value| select.set(*value));
        row
    }
}
