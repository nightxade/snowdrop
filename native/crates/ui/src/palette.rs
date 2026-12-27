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
use snowdrop_view::{Face, Portraits};

use crate::avatar::Avatar;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{line, name};
use crate::style::Mark;

/// The most the list takes, in px and as a part of the window.
const TALLEST: f64 = 380.0;
const PART: f64 = 0.52;

#[derive(Clone, PartialEq)]
pub enum Line {
    Heading(String),
    Item(Item),
}

#[derive(Clone, PartialEq)]
pub struct Item {
    /// Tells it from the others.
    pub key: String,
    pub title: String,
    /// Which characters of the title were searched for, in UTF-16 units.
    pub marks: Vec<usize>,
    pub about: String,
    pub face: Face,
    /// Whether it is ticked, in a list to pick several from.
    pub ticked: bool,
}

impl Line {
    fn key(&self) -> Option<&str> {
        match self {
            Self::Item(item) => Some(&item.key),
            Self::Heading(_) => None,
        }
    }
}

pub struct Palette {
    pub root: gtk::Box,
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
    nothing: gtk::Label,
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
    let is_item = |place: &usize| matches!(lines[*place], Line::Item(_));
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
            inner.nothing.upcast_ref(),
            inner.colors[0].upcast_ref(),
            inner.colors[1].upcast_ref(),
        ];
        for part in parts {
            root.append(part);
        }
        inner.listen(&root, search);
        Self {
            root,
            text,
            notices,
            inner,
        }
    }

    pub fn query(&self) -> glib::GString {
        self.text.text()
    }

    /// Shows what was found; `nothing` is said if that is nothing. The line the user is on stays
    /// theirs for as long as it is there, unless `afresh`: they searched for something else.
    pub fn show(&self, lines: Vec<Line>, nothing: &str, afresh: bool) {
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
        let nothing = gtk::Label::builder()
            .css_classes(["palette-nothing"])
            .accessible_role(gtk::AccessibleRole::Status)
            .wrap(true)
            .max_width_chars(1)
            .hexpand(true)
            .justify(gtk::Justification::Center)
            .visible(false)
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
            nothing,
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

    fn show(&self, lines: Vec<Line>, nothing: &str, afresh: bool) {
        self.fit();
        self.scroller.set_visible(!lines.is_empty());
        self.nothing.set_visible(lines.is_empty());
        self.nothing.set_text(nothing);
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

/// The widgets of one line. They are used again for others.
struct Drawn {
    root: gtk::Stack,
    heading: gtk::Label,
    item: gtk::Box,
    tick: gtk::Box,
    avatar: Avatar,
    title: gtk::Label,
    about: gtk::Label,
    key: RefCell<Option<String>>,
    is_ticked: Cell<bool>,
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
        let title = line("title");
        let about = gtk::Label::builder()
            .css_classes(["meta"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let item = gtk::Box::builder().css_classes(["palette-item"]).build();
        let parts: [&gtk::Widget; 4] = [
            tick.upcast_ref(),
            avatar.root.upcast_ref(),
            title.upcast_ref(),
            about.upcast_ref(),
        ];
        for part in parts {
            item.append(part);
        }
        let root = gtk::Stack::builder().vhomogeneous(false).build();
        root.add_child(&heading);
        root.add_child(&item);
        Self {
            root,
            heading,
            item,
            tick,
            avatar,
            title,
            about,
            key: RefCell::default(),
            is_ticked: Cell::default(),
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
                self.heading.set_text(text);
                self.root.set_visible_child(&self.heading);
                slot.set_accessible_label(text);
            }
            Line::Item(item) => {
                self.title.set_text(&item.title);
                let marks = palette.marks(&item.title, &item.marks);
                self.title.set_attributes(Some(&marks));
                self.about.set_text(&item.about);
                self.avatar.draw(&item.face);
                self.is_ticked.set(item.ticked);
                self.tick.mark("checked", item.ticked);
                self.item.mark("checked", item.ticked);
                self.root.set_visible_child(&self.item);
                slot.set_accessible_label(&format!("{} {}", item.title, item.about));
            }
        }
    }

    fn select(&self, palette: &Inner, on: bool) {
        self.item.mark("selected", on);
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
        if self.key.borrow().is_some() {
            let ticked = if self.is_ticked.get() {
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
                about: String::new(),
                face: Face {
                    initials: String::new(),
                    color: String::new(),
                    shape: snowdrop_view::Shape::Circle,
                    portrait: None,
                },
                ticked: false,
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
