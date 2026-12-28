//! A field to search with above the list of what was found. The keyboard stays in the field: the
//! arrows move through the list and Enter chooses. Only the lines in sight have widgets, so it can
//! be as long as it likes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::accessible::{Relation, State};
use gtk::pango::{AttrColor, AttrInt, AttrList, Underline, Weight};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_view::{Face, Marks, Portraits};

use crate::avatar::Avatar;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{Badge, hue_class, key_caps, line, name};
use crate::style::Mark;

/// The most the list takes, in px and as a part of the window.
const TALLEST: f64 = 380.0;
const PART: f64 = 0.52;

#[derive(Clone, PartialEq)]
pub enum Line {
    Heading(String),
    Item(Item),
    Message(Message),
    /// More that is looked for.
    Coming,
}

/// Who said what where, in two lines.
#[derive(Clone, PartialEq)]
pub struct Message {
    pub key: String,
    pub face: Face,
    pub author: String,
    pub context: Option<String>,
    pub time: String,
    pub excerpt: String,
    /// Which characters of the excerpt were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
}

/// What is said where nothing is listed.
pub struct Nothing {
    pub icon: Option<Shape>,
    pub text: String,
    pub more: Option<&'static str>,
}

impl From<String> for Nothing {
    fn from(text: String) -> Self {
        Self {
            icon: None,
            text,
            more: None,
        }
    }
}

/// What keys do, below a list: "↑ ↓ move".
pub fn hint(keys: &[&str], does: &str) -> gtk::Box {
    let hint = gtk::Box::builder().css_classes(["palette-hint"]).build();
    for key in keys {
        hint.append(&key_caps(key));
    }
    hint.append(&gtk::Label::new(Some(does)));
    hint
}

#[derive(Clone, PartialEq)]
pub struct Item {
    /// Tells it from the others.
    pub key: String,
    pub title: String,
    /// Which characters of the title were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
    pub about: About,
    pub picture: Picture,
    /// Whether it is ticked, in a list to pick several from.
    pub ticked: Option<bool>,
}

#[derive(Clone, PartialEq)]
pub enum Picture {
    Face(Face),
    Space { face: String, hue: u8 },
    Icon(Shape),
}

/// What is said of an item behind its title.
#[derive(Clone, Default, PartialEq)]
pub struct About {
    pub muted: bool,
    pub words: Vec<String>,
    /// A shortcut.
    pub keys: Option<String>,
    pub marks: Marks,
    /// Something is done about it.
    pub busy: bool,
}

impl From<String> for About {
    fn from(words: String) -> Self {
        Self {
            words: vec![words],
            ..Self::default()
        }
    }
}

impl About {
    /// All of it, for a screen reader.
    fn read(&self, title: &str) -> String {
        let muted = self.muted.then_some("Muted");
        let words = self.words.iter().map(String::as_str);
        let parts = [title].into_iter().chain(muted).chain(words);
        let said: Vec<_> = parts.chain(self.keys.as_deref()).collect();
        self.marks.label(&said.join(" "))
    }

    /// Puts it into `root` in place of what is there.
    fn draw(&self, root: &gtk::Box) {
        while let Some(child) = root.first_child() {
            root.remove(&child);
        }
        if self.busy {
            let spinner = Icon::new(Shape::Loader, 16);
            spinner.mark("spinning", true);
            root.append(&spinner);
        }
        if self.muted {
            root.append(&Icon::new(Shape::BellOff, 14));
        }
        for words in &self.words {
            root.append(
                &gtk::Label::builder()
                    .label(words)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
        }
        if let Some(keys) = &self.keys {
            root.append(&key_caps(keys));
        }
        if self.marks.mentions > 0 {
            let badge = Badge::new();
            badge.set_count(self.marks.mentions);
            root.append(&badge.root);
        } else if self.marks.unread {
            let dot = gtk::Box::builder().css_classes(["palette-dot"]);
            root.append(&dot.valign(gtk::Align::Center).build());
        }
    }
}

impl Line {
    fn key(&self) -> Option<&str> {
        match self {
            Self::Item(item) => Some(&item.key),
            Self::Message(message) => Some(&message.key),
            Self::Heading(_) | Self::Coming => None,
        }
    }
}

pub struct Palette {
    pub root: gtk::Box,
    field: gtk::Box,
    pub text: gtk::Text,
    /// For what is to be said between the field and the list.
    pub notices: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    context: Context,
    text: gtk::Text,
    model: gio::ListStore,
    selection: gtk::SingleSelection,
    view: gtk::ListView,
    scroller: gtk::ScrolledWindow,
    nothing: Empty,
    /// Never seen: the stylesheet gives them the colours of what was found.
    colors: [gtk::Label; 2],
    lines: RefCell<Vec<Line>>,
    /// The line Enter chooses.
    at: RefCell<Option<String>>,
    /// Where the pointer was last.
    pointer: Cell<Option<(f64, f64)>>,
    /// An input method is putting something together: the keys are its.
    composing: Cell<bool>,
    on_pick: Box<dyn Fn(&str)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Next,
    Previous,
    First,
    Last,
    /// The first one under the next heading, or under the one before.
    NextPart,
    PreviousPart,
}

/// The line that a step from `at` leads to. The ends are next to each other.
fn step(lines: &[Line], at: Option<usize>, step: Step) -> Option<usize> {
    let is_item = |place: &usize| lines[*place].key().is_some();
    let first = (0..lines.len()).find(is_item);
    let last = (0..lines.len()).rfind(is_item);
    let Some(at) = at else {
        return match step {
            Step::Previous | Step::Last => last,
            _ => first,
        };
    };
    let part_of = |place: usize| (0..=place).rfind(|at| !is_item(at));
    match step {
        Step::First => first,
        Step::Last => last,
        Step::Next => (at + 1..lines.len()).find(is_item).or(first),
        Step::Previous => (0..at).rfind(is_item).or(last),
        Step::NextPart => {
            let heading = (at..lines.len()).find(|at| !is_item(at));
            heading.map_or(Some(at), |heading| {
                (heading..lines.len()).find(is_item).or(Some(at))
            })
        }
        Step::PreviousPart => {
            let own = part_of(at)?;
            let before = own.checked_sub(1).map(|end| part_of(end).unwrap_or(0));
            before.map_or(Some(at), |before| (before..own).find(is_item).or(Some(at)))
        }
    }
}

fn step_of(key: gdk::Key, held: gdk::ModifierType) -> Option<Step> {
    use gdk::ModifierType as Held;
    let held = held & (Held::CONTROL_MASK | Held::ALT_MASK | Held::SHIFT_MASK | Held::SUPER_MASK);
    match key {
        gdk::Key::Down if held.is_empty() => Some(Step::Next),
        gdk::Key::Up if held.is_empty() => Some(Step::Previous),
        gdk::Key::Home if held.is_empty() => Some(Step::First),
        gdk::Key::End if held.is_empty() => Some(Step::Last),
        gdk::Key::Down if held == Held::ALT_MASK => Some(Step::NextPart),
        gdk::Key::Up if held == Held::ALT_MASK => Some(Step::PreviousPart),
        gdk::Key::n | gdk::Key::j if held == Held::CONTROL_MASK => Some(Step::Next),
        gdk::Key::p | gdk::Key::k if held == Held::CONTROL_MASK => Some(Step::Previous),
        _ => None,
    }
}

/// How many lines at the beginning and at the end of both are the same.
fn alike(before: &[Line], now: &[Line]) -> (usize, usize) {
    let same = |(a, b): &(&Line, &Line)| a == b;
    let start = before.iter().zip(now).take_while(same).count();
    let (before, now) = (&before[start..], &now[start..]);
    let pairs = before.iter().rev().zip(now.iter().rev());
    (start, pairs.take_while(same).count())
}

/// The bytes that the UTF-16 units `marks` of `text` take, runs of them together.
fn runs(text: &str, marks: &[usize]) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut unit = 0;
    for (byte, c) in text.char_indices() {
        let is_marked = marks.contains(&unit);
        unit += c.len_utf16();
        if !is_marked {
            continue;
        }
        let [start, end] = [byte, byte + c.len_utf8()].map(|at| u32::try_from(at).unwrap_or(0));
        match runs.last_mut() {
            Some((_, last)) if *last == start => *last = end,
            _ => runs.push((start, end)),
        }
    }
    runs
}

impl Palette {
    /// `label` is what is searched for and `list` what is found. `search` is called with what is
    /// typed, `pick` with the key of a line.
    pub fn new(
        context: &Context,
        [label, example, list]: [&str; 3],
        search: impl Fn(&str) + 'static,
        pick: impl Fn(&str) + 'static,
    ) -> Self {
        let text = gtk::Text::builder()
            .css_classes(["palette-input"])
            .placeholder_text(example)
            .hexpand(true)
            .build();
        name(&text, label);
        let field = gtk::Box::builder().css_classes(["palette-field"]).build();
        field.append(&text);
        let notices = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let inner = Rc::new_cyclic(|this| Inner::new(this, context, &text, Box::new(pick)));
        name(&inner.view, list);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .vexpand(true)
            .build();
        let parts: [&gtk::Widget; 6] = [
            field.upcast_ref(),
            notices.upcast_ref(),
            inner.scroller.upcast_ref(),
            inner.nothing.root.upcast_ref(),
            inner.colors[0].upcast_ref(),
            inner.colors[1].upcast_ref(),
        ];
        for part in parts {
            root.append(part);
        }
        inner.listen(&root, search);
        Self {
            root,
            field,
            text,
            notices,
            inner,
        }
    }

    /// Puts these before what is typed.
    pub fn lead_with(&self, widgets: &[&gtk::Widget]) {
        for widget in widgets.iter().rev() {
            self.field.prepend(*widget);
        }
    }

    /// An input method is putting something together.
    pub fn is_composing(&self) -> bool {
        self.inner.composing.get()
    }

    pub fn query(&self) -> glib::GString {
        self.text.text()
    }

    /// Shows what was found; `nothing` is said if that is nothing. The line the user is on stays
    /// theirs for as long as it is there, and then the one beside it is, unless `afresh`: they
    /// searched for something else.
    pub fn show(&self, lines: Vec<Line>, nothing: &Nothing, afresh: bool) {
        self.inner.show(lines, nothing, afresh);
    }
}

impl Inner {
    fn new(
        this: &Weak<Self>,
        context: &Context,
        text: &gtk::Text,
        on_pick: Box<dyn Fn(&str)>,
    ) -> Self {
        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder()
            .model(&model)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let view = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory(&context.portraits, this))
            .css_classes(["palette-list"])
            // The keyboard stays in the field.
            .focusable(false)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .focusable(false)
            .build();
        let color = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .visible(false)
                .build()
        };
        Self {
            context: context.clone(),
            text: text.clone(),
            model,
            selection,
            view,
            scroller,
            nothing: Empty::new(),
            colors: [color("palette-mark"), color("palette-mark-line")],
            lines: RefCell::default(),
            at: RefCell::default(),
            pointer: Cell::default(),
            composing: Cell::default(),
            on_pick,
        }
    }

    fn listen(self: &Rc<Self>, root: &gtk::Box, search: impl Fn(&str) + 'static) {
        self.text
            .connect_text_notify(move |text| search(&text.text()));
        let this = Rc::downgrade(self);
        self.text.connect_preedit_changed(move |_, preedit| {
            if let Some(this) = this.upgrade() {
                this.composing.set(!preedit.is_empty());
            }
        });
        let this = Rc::downgrade(self);
        // The field says so itself, once an input method is done with the key.
        self.text.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                this.pick();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let this = this.upgrade().filter(|this| !this.composing.get());
            let step = this.zip(step_of(key, held));
            step.map(|(this, step)| this.walk(step)).is_some().into()
        });
        self.text.add_controller(keys);
        let this = Rc::downgrade(self);
        // Only now is it known how high the window is.
        root.connect_map(move |_| {
            if let Some(this) = this.upgrade() {
                this.fit();
            }
        });
    }

    fn fit(&self) {
        let window = self.view.root().map(|window| window.height());
        let part = window.map_or(f64::INFINITY, |height| f64::from(height) * PART);
        let tallest = (TALLEST * self.context.scale()).min(part);
        #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
        self.scroller.set_max_content_height(tallest.round() as i32);
    }

    fn place(&self) -> Option<usize> {
        let at = self.at.borrow();
        let at = at.as_deref()?;
        let lines = self.lines.borrow();
        lines.iter().position(|line| line.key() == Some(at))
    }

    fn show(&self, lines: Vec<Line>, nothing: &Nothing, afresh: bool) {
        self.fit();
        self.scroller.set_visible(!lines.is_empty());
        self.nothing.root.set_visible(lines.is_empty());
        self.nothing.say(nothing);
        if !afresh {
            self.leave_gone(&lines);
        }
        let (start, end) = alike(&self.lines.borrow(), &lines);
        let fresh: Vec<_> = lines[start..lines.len() - end]
            .iter()
            .map(|line| glib::BoxedAnyObject::new(line.clone()))
            .collect();
        let before = self.lines.replace(lines).len();
        let [at, gone] = [start, before - end - start].map(|n| u32::try_from(n).unwrap_or(0));
        if gone > 0 || !fresh.is_empty() {
            self.model.splice(at, gone, &fresh);
        }
        let stays = self.place().filter(|_| !afresh);
        match stays {
            Some(place) => self.select(place),
            None => match step(&self.lines.borrow(), None, Step::First) {
                Some(first) => {
                    self.go_to(first);
                    self.scroller.vadjustment().set_value(0.0);
                }
                None => drop(self.at.take()),
            },
        }
    }

    /// Goes on beside the line that is chosen, if that will be gone: to the next one that stays,
    /// or else the one before.
    fn leave_gone(&self, now: &[Line]) {
        let Some(place) = self.place() else { return };
        let before = self.lines.borrow();
        let stays = |line: &&Line| {
            let key = line.key();
            key.is_some() && now.iter().any(|now| now.key() == key)
        };
        let (above, below) = before.split_at(place);
        let beside = below.iter().find(stays);
        let beside = beside.or_else(|| above.iter().rfind(stays));
        self.at
            .replace(beside.and_then(Line::key).map(str::to_owned));
    }

    fn walk(&self, step_to: Step) {
        let next = step(&self.lines.borrow(), self.place(), step_to);
        if let Some(next) = next {
            self.go_to(next);
            self.reveal(next);
        }
    }

    fn go_to(&self, place: usize) {
        let key = self.lines.borrow()[place].key().map(str::to_owned);
        self.at.replace(key);
        self.select(place);
    }

    fn select(&self, place: usize) {
        self.selection
            .set_selected(u32::try_from(place).unwrap_or(gtk::INVALID_LIST_POSITION));
    }

    /// A line right below a heading brings that along.
    fn reveal(&self, place: usize) {
        let above = place.checked_sub(1);
        let heading = above.filter(|at| self.lines.borrow()[*at].key().is_none());
        for at in heading.into_iter().chain([place]) {
            let at = u32::try_from(at).unwrap_or(0);
            self.view.scroll_to(at, gtk::ListScrollFlags::NONE, None);
        }
    }

    fn pick(&self) {
        // One that is no longer listed is not what the user sees.
        let key = self.place().and_then(|_| self.at.borrow().clone());
        if let Some(key) = key {
            (self.on_pick)(&key);
        }
    }

    /// The pointer is at a place of the window, over a line. It also is when the list moved below
    /// it, which is not the user. The place in the line would not tell: it is out of date while
    /// the list moves.
    fn pointed_at(&self, at: (f64, f64), key: &str) {
        let before = self.pointer.replace(Some(at));
        if before.is_none_or(|before| before == at) || self.at.borrow().as_deref() == Some(key) {
            return;
        }
        let place = {
            let lines = self.lines.borrow();
            lines.iter().position(|line| line.key() == Some(key))
        };
        if let Some(place) = place {
            self.go_to(place);
        }
    }

    /// The bold and the underlined in a title.
    fn marks(&self, title: &str, marks: &[usize]) -> AttrList {
        let list = AttrList::new();
        let [strong, line] = self.colors.each_ref().map(WidgetExt::color);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a colour's part, from 0 to 1"
        )]
        let part = |part: f32| (part.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let rgb = |c: &gdk::RGBA| (part(c.red()), part(c.green()), part(c.blue()));
        for (start, end) in runs(title, marks) {
            let (r, g, b) = rgb(&strong);
            let foreground = AttrColor::new_foreground(r, g, b);
            let (r, g, b) = rgb(&line);
            let color = AttrColor::new_underline_color(r, g, b);
            let mut all = [
                foreground.upcast(),
                color.upcast(),
                AttrInt::new_weight(Weight::Bold).upcast(),
                AttrInt::new_underline(Underline::Single).upcast(),
            ];
            for attribute in &mut all {
                attribute.set_start_index(start);
                attribute.set_end_index(end);
            }
            for attribute in all {
                list.insert(attribute);
            }
        }
        list
    }
}

struct Empty {
    root: gtk::Box,
    icon: Icon,
    text: gtk::Label,
    more: gtk::Label,
}

impl Empty {
    fn new() -> Self {
        let label = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .max_width_chars(1)
                .hexpand(true)
                .justify(gtk::Justification::Center)
                .build()
        };
        let icon = Icon::new(Shape::SearchX, 32);
        icon.set_halign(gtk::Align::Center);
        let (text, more) = (label("palette-nothing"), label("palette-nothing-more"));
        text.set_accessible_role(gtk::AccessibleRole::Status);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["palette-empty"])
            .visible(false)
            .build();
        root.append(&icon);
        root.append(&text);
        root.append(&more);
        Self {
            root,
            icon,
            text,
            more,
        }
    }

    fn say(&self, nothing: &Nothing) {
        self.icon.set_visible(nothing.icon.is_some());
        if let Some(icon) = nothing.icon {
            self.icon.set_shape(icon);
        }
        self.text.set_text(&nothing.text);
        self.more.set_visible(nothing.more.is_some());
        self.more.set_text(nothing.more.unwrap_or_default());
    }
}

/// The widgets of a message.
struct Said {
    root: gtk::Box,
    avatar: Avatar,
    author: gtk::Label,
    context: gtk::Label,
    time: gtk::Label,
    excerpt: gtk::Label,
}

impl Said {
    fn new(portraits: &Portraits) -> Self {
        // Up to 40 % of the line on the web. Its natural width comes first here.
        let author = gtk::Label::builder()
            .css_classes(["author"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(28)
            .build();
        let context = line("context");
        let time = gtk::Label::builder().css_classes(["time"]).build();
        let excerpt = line("palette-excerpt");
        let head = gtk::Box::builder()
            .css_classes(["palette-message-head"])
            .build();
        for part in [&author, &context, &time] {
            part.set_valign(gtk::Align::Baseline);
            head.append(part);
        }
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&head);
        text.append(&excerpt);
        let avatar = Avatar::new(portraits, 24);
        let root = gtk::Box::builder()
            .css_classes(["palette-item", "palette-message"])
            .build();
        root.append(&avatar.root);
        root.append(&text);
        Self {
            root,
            avatar,
            author,
            context,
            time,
            excerpt,
        }
    }

    fn draw(&self, message: &Message, marks: &AttrList) {
        self.avatar.draw(&message.face);
        self.author.set_text(&message.author);
        self.context
            .set_text(message.context.as_deref().unwrap_or_default());
        self.time.set_text(&message.time);
        self.excerpt.set_text(&message.excerpt);
        self.excerpt.set_attributes(Some(marks));
    }
}

/// The widgets of one line. They are used again for others.
struct Drawn {
    root: gtk::Stack,
    heading: gtk::Label,
    said: Said,
    coming: gtk::Box,
    item: gtk::Box,
    tick: gtk::Box,
    avatar: Avatar,
    /// In its place for what has none.
    glyph: gtk::Label,
    icon: Icon,
    title: gtk::Label,
    about: gtk::Box,
    key: RefCell<Option<String>>,
    ticked: Cell<Option<bool>>,
    is_on: Cell<bool>,
}

impl Drawn {
    fn new(portraits: &Portraits) -> Self {
        let heading = gtk::Label::builder()
            .css_classes(["palette-heading"])
            .xalign(0.0)
            .build();
        let tick = gtk::Box::builder()
            .css_classes(["palette-tick"])
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        let check = Icon::new(Shape::Check, 12);
        check.set_hexpand(true);
        tick.append(&check);
        let avatar = Avatar::new(portraits, 24);
        let glyph = gtk::Label::builder()
            .valign(gtk::Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .build();
        let icon = Icon::new(Shape::SquareTerminal, 18);
        let title = line("title");
        let about = gtk::Box::builder().css_classes(["meta"]).build();
        let item = gtk::Box::builder().css_classes(["palette-item"]).build();
        let parts: [&gtk::Widget; 6] = [
            tick.upcast_ref(),
            avatar.root.upcast_ref(),
            glyph.upcast_ref(),
            icon.upcast_ref(),
            title.upcast_ref(),
            about.upcast_ref(),
        ];
        for part in parts {
            item.append(part);
        }
        let root = gtk::Stack::builder().vhomogeneous(false).build();
        let said = Said::new(portraits);
        let coming = gtk::Box::builder()
            .css_classes(["skeleton", "palette-coming"])
            .build();
        root.add_child(&heading);
        root.add_child(&said.root);
        root.add_child(&coming);
        root.add_child(&item);
        Self {
            root,
            heading,
            said,
            coming,
            item,
            tick,
            avatar,
            glyph,
            icon,
            title,
            about,
            key: RefCell::default(),
            ticked: Cell::default(),
            is_on: Cell::default(),
        }
    }

    fn draw(&self, palette: &Inner, slot: &gtk::ListItem, line: &Line) {
        self.key.replace(line.key().map(str::to_owned));
        let is_item = line.key().is_some();
        slot.set_selectable(is_item);
        slot.set_activatable(is_item);
        slot.set_focusable(false);
        match line {
            Line::Heading(text) => {
                self.ticked.set(None);
                self.heading.set_text(text);
                self.root.set_visible_child(&self.heading);
                slot.set_accessible_label(text);
            }
            Line::Coming => {
                self.ticked.set(None);
                self.root.set_visible_child(&self.coming);
                slot.set_accessible_label("");
            }
            Line::Message(message) => {
                self.ticked.set(None);
                self.said
                    .draw(message, &palette.marks(&message.excerpt, &message.marks));
                self.root.set_visible_child(&self.said.root);
                let context = message.context.as_deref().unwrap_or_default();
                slot.set_accessible_label(&format!(
                    "{} {context} {}: {}",
                    message.author, message.time, message.excerpt
                ));
            }
            Line::Item(item) => {
                self.title.set_text(&item.title);
                let marks = palette.marks(&item.title, &item.marks);
                self.title.set_attributes(Some(&marks));
                item.about.draw(&self.about);
                self.draw_picture(&item.picture);
                let is_ticked = item.ticked == Some(true);
                self.ticked.set(item.ticked);
                self.tick.set_visible(item.ticked.is_some());
                self.tick.mark("checked", is_ticked);
                self.item.mark("checked", is_ticked);
                self.root.set_visible_child(&self.item);
                slot.set_accessible_label(&item.about.read(&item.title));
            }
        }
    }

    fn draw_picture(&self, picture: &Picture) {
        let is_face = matches!(picture, Picture::Face(_));
        self.avatar.root.set_visible(is_face);
        self.glyph
            .set_visible(matches!(picture, Picture::Space { .. }));
        self.icon.set_visible(matches!(picture, Picture::Icon(_)));
        match picture {
            Picture::Face(face) => self.avatar.draw(face),
            Picture::Space { face, hue } => {
                self.glyph.set_text(face);
                self.glyph
                    .set_css_classes(&["palette-space", &hue_class(*hue)]);
            }
            Picture::Icon(icon) => self.icon.set_shape(*icon),
        }
    }

    fn select(&self, palette: &Inner, on: bool) {
        self.item.mark("selected", on);
        self.said.root.mark("selected", on);
        self.is_on.set(on);
        self.read_out(palette);
    }

    /// Tells a screen reader about the line. Only once it is on screen: before that nobody owns
    /// GTK's row, and asking for it would be taking it over, and freeing it.
    fn read_out(&self, palette: &Inner) {
        if !self.root.is_mapped() {
            return;
        }
        let Some(row) = self.root.parent() else {
            return;
        };
        if let Some(is_ticked) = self.ticked.get() {
            let ticked = if is_ticked {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            };
            row.update_state(&[State::Checked(ticked)]);
        } else {
            row.reset_state(gtk::AccessibleState::Checked);
        }
        if self.is_on.get() {
            let row: &gtk::Accessible = row.upcast_ref();
            palette
                .text
                .update_relation(&[Relation::ActiveDescendant(row)]);
        }
    }
}

fn factory(portraits: &Portraits, palette: &Weak<Inner>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let drawn: Rc<RefCell<HashMap<gtk::ListItem, Rc<Drawn>>>> = Rc::default();
    let palette = palette.clone();
    let with = palette.clone();
    let all = Rc::clone(&drawn);
    let portraits = portraits.clone();
    factory.connect_setup(move |_, slot| {
        let Some(slot) = slot.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let made = Rc::new(Drawn::new(&portraits));
        slot.set_child(Some(&made.root));
        listen_to(&made, &with);
        let (palette, of) = (with.clone(), Rc::downgrade(&made));
        slot.connect_selected_notify(move |slot| {
            if let Some((palette, made)) = palette.upgrade().zip(of.upgrade()) {
                made.select(&palette, slot.is_selected());
            }
        });
        all.borrow_mut().insert(slot.clone(), made);
    });
    let all = Rc::clone(&drawn);
    factory.connect_teardown(move |_, slot| {
        if let Some(slot) = slot.downcast_ref::<gtk::ListItem>() {
            all.borrow_mut().remove(slot);
        }
    });
    factory.connect_bind(move |_, slot| {
        let Some((slot, palette)) = slot.downcast_ref::<gtk::ListItem>().zip(palette.upgrade())
        else {
            return;
        };
        let made = drawn.borrow().get(slot).cloned();
        let line = slot.item().and_downcast::<glib::BoxedAnyObject>();
        if let Some((made, line)) = made.zip(line) {
            made.draw(&palette, slot, &line.borrow::<Line>());
            made.select(&palette, slot.is_selected());
        }
    });
    factory
}

/// The pointer selects and picks.
fn listen_to(made: &Rc<Drawn>, palette: &Weak<Inner>) {
    let (with, of) = (palette.clone(), Rc::downgrade(made));
    made.root.connect_map(move |_| {
        if let Some((palette, made)) = with.upgrade().zip(of.upgrade()) {
            made.read_out(&palette);
        }
    });
    let motion = gtk::EventControllerMotion::new();
    let (with, of) = (palette.clone(), Rc::downgrade(made));
    motion.connect_motion(move |motion, _, _| {
        let at = motion.current_event().and_then(|event| event.position());
        if let Some((palette, made)) = with.upgrade().zip(of.upgrade())
            && let Some(at) = at
            && let Some(key) = &*made.key.borrow()
        {
            palette.pointed_at(at, key);
        }
    });
    made.root.add_controller(motion);
    let click = gtk::GestureClick::new();
    let (with, of) = (palette.clone(), Rc::downgrade(made));
    click.connect_released(move |_, _, _, _| {
        if let Some((palette, made)) = with.upgrade().zip(of.upgrade())
            && let Some(key) = made.key.borrow().clone()
        {
            palette.at.replace(Some(key));
            palette.pick();
        }
    });
    made.root.add_controller(click);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(shape: &str) -> Vec<Line> {
        let line = |(at, c): (usize, char)| match c {
            '#' => Line::Heading(at.to_string()),
            _ => Line::Item(Item {
                key: at.to_string(),
                title: String::new(),
                marks: Vec::new(),
                about: About::default(),
                picture: Picture::Icon(Shape::SquareTerminal),
                ticked: None,
            }),
        };
        shape.chars().enumerate().map(line).collect()
    }

    #[test]
    fn the_steps_leave_headings_out_and_go_round() {
        let list = lines("#..#..");
        let go = |at, to| step(&list, at, to);
        assert_eq!(go(None, Step::First), Some(1));
        assert_eq!(go(Some(2), Step::Next), Some(4));
        assert_eq!(go(Some(5), Step::Next), Some(1));
        assert_eq!(go(Some(4), Step::Previous), Some(2));
        assert_eq!(go(Some(1), Step::Previous), Some(5));
        assert_eq!(go(Some(4), Step::First), Some(1));
        assert_eq!(go(Some(1), Step::Last), Some(5));
        assert_eq!(step(&lines("#"), None, Step::Next), None);
        assert_eq!(step(&[], None, Step::Last), None);
    }

    #[test]
    fn a_part_is_left_as_a_whole() {
        let list = lines("#..#..");
        let go = |at, to| step(&list, Some(at), to);
        assert_eq!(go(2, Step::NextPart), Some(4));
        assert_eq!(go(5, Step::NextPart), Some(5));
        assert_eq!(go(5, Step::PreviousPart), Some(1));
        assert_eq!(go(2, Step::PreviousPart), Some(2));
    }

    #[test]
    fn only_what_differs_is_drawn_again() {
        let list = lines("#....");
        assert_eq!(alike(&list, &list), (5, 0));
        let mut one = list.clone();
        one[2] = Line::Heading("x".to_owned());
        assert_eq!(alike(&list, &one), (2, 2));
        assert_eq!(alike(&list, &list[..3]), (3, 0));
        assert_eq!(alike(&[], &list), (0, 0));
    }

    #[test]
    fn marks_are_found_in_any_text() {
        assert_eq!(runs("Bo Lind", &[3, 4, 6]), [(3, 5), (6, 7)]);
        // An emoji is two units and four bytes.
        assert_eq!(runs("🐢 Éa", &[3, 4]), [(5, 8)]);
        assert!(runs("Bo", &[]).is_empty());
    }
}
