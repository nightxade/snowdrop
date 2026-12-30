//! Menus: from a right click, from the keyboard, and from a button.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Timer;
use snowdrop_view::menu::{Choice, Entry, Glyph, Item};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{name, row, scrolling, set_checked};
use crate::popover::{self, At, GAP};
use crate::style::Mark;

/// How long the pointer rests on an entry before its submenu opens, or another one closes. Long
/// enough to cross other entries on the way into a submenu.
const REST: Duration = Duration::from_millis(100);
/// After this the next letter starts a new word.
const WORD: Duration = Duration::from_secs(1);
/// How much of the window's height a menu takes at most.
const TALLEST: f64 = 0.7;

pub struct Menu {
    /// What a screen reader calls it.
    label: String,
    pub entries: Vec<Entry>,
    closed: Option<Box<dyn Fn()>>,
    own: Own,
}

/// Does what the entries stand for that are known only to what the menu was opened on.
type Own = Option<Rc<dyn Fn(usize)>>;

impl Menu {
    pub fn new(label: impl Into<String>, entries: Vec<Entry>) -> Self {
        Self {
            label: label.into(),
            entries,
            closed: None,
            own: None,
        }
    }

    /// Has `f` do the entries that are [`Choice::Own`].
    pub fn doing(self, f: impl Fn(usize) + 'static) -> Self {
        Self {
            own: Some(Rc::new(f)),
            ..self
        }
    }

    /// Calls `f` once it was open and no longer is.
    pub fn once_closed(self, f: impl Fn() + 'static) -> Self {
        Self {
            closed: Some(Box::new(f)),
            ..self
        }
    }
}

/// Which side of its button a menu opens on.
#[derive(Clone, Copy, Debug)]
pub enum Side {
    Bottom,
    BottomEnd,
    Right,
    TopEnd,
}

/// Gives `widget` a menu for a right click and the keys that mean the same. It is built each time
/// it opens; one without entries does not open.
pub fn on_right_click(
    widget: &impl IsA<gtk::Widget>,
    context: &Context,
    menu: impl Fn(&Context) -> Menu + 'static,
) {
    let menu = Rc::new(menu);
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        // Before a text in it, which would open one of GTK's.
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let (with, build) = (context.clone(), Rc::clone(&menu));
    click.connect_pressed(move |click, _, x, y| {
        if let Some(widget) = click.widget() {
            click.set_state(gtk::EventSequenceState::Claimed);
            open(&with, &widget, At::Point(x, y), false, build(&with));
        }
    });
    widget.add_controller(click);
    let with = context.clone();
    on_menu_keys(widget, move |widget| {
        let half = |size: i32| f64::from(size) / 2.0;
        let at = At::Point(half(widget.width()).min(24.0), half(widget.height()));
        open(&with, widget, at, true, menu(&with));
    });
}

/// Makes `button` open a menu.
pub fn on_click(
    button: &gtk::Button,
    context: &Context,
    side: Side,
    menu: impl Fn(&Context) -> Menu + 'static,
) {
    let at = match side {
        Side::Bottom => At::Below,
        Side::BottomEnd => At::BelowEnd,
        Side::Right => At::Beside,
        Side::TopEnd => At::AboveEnd(GAP),
    };
    let menu = Rc::new(menu);
    let (with, build) = (context.clone(), Rc::clone(&menu));
    button.connect_clicked(move |button| {
        // The keyboard presses only what has the focus.
        let by_key = button.has_visible_focus();
        open(&with, button.upcast_ref(), at, by_key, build(&with));
    });
    let with = context.clone();
    on_menu_keys(button, move |button| {
        open(&with, button, at, true, menu(&with));
    });
}

/// Runs `open` for the Menu key, Shift+F10 and Ctrl+Enter.
fn on_menu_keys(widget: &impl IsA<gtk::Widget>, open: impl Fn(&gtk::Widget) + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |keys, key, _, held| {
        use gdk::ModifierType as Held;
        let held = held & gtk::accelerator_get_default_mod_mask();
        let is_for_menu = match key {
            gdk::Key::Menu => true,
            gdk::Key::F10 => held == Held::SHIFT_MASK,
            gdk::Key::Return | gdk::Key::KP_Enter => {
                [Held::CONTROL_MASK, Held::SUPER_MASK, Held::META_MASK].contains(&held)
            }
            _ => false,
        };
        match keys.widget() {
            Some(widget) if is_for_menu => {
                open(&widget);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    widget.add_controller(keys);
}

fn open(context: &Context, from: &gtk::Widget, at: At, by_key: bool, menu: Menu) {
    let Some(window) = from.root().and_downcast::<gtk::Window>() else {
        return;
    };
    if menu.entries.is_empty() {
        return;
    }
    let level = Level::new(context, &window, &menu.label, menu.entries, &menu.own, None);
    let (closed, keep) = (menu.closed, Rc::clone(&level));
    let is_open = popover::open(&level.popover, context, from, at, move || {
        if let Some(closed) = closed {
            closed();
        }
        // What the menu is made of lives until here.
        drop(keep);
    });
    if !is_open {
        return;
    }
    close_with(&level.popover, from);
    if by_key {
        level.step(Step::First);
    } else {
        level.list.grab_focus();
    }
}

/// What the menu is about may go while it is open.
fn close_with(popover: &gtk::Popover, from: &gtk::Widget) {
    let of = popover.downgrade();
    let gone = from.connect_unmap(move |_| {
        if let Some(popover) = of.upgrade() {
            popover::close_soon(&popover);
        }
    });
    let (from, gone) = (from.downgrade(), Cell::new(Some(gone)));
    popover.connect_closed(move |_| {
        if let Some((from, gone)) = from.upgrade().zip(gone.take()) {
            from.disconnect(gone);
        }
    });
}

enum Step {
    First,
    Last,
    Next,
    Previous,
}

/// A menu, or a submenu.
struct Level {
    context: Context,
    popover: gtk::Popover,
    list: gtk::Box,
    lines: Vec<Line>,
    own: Own,
    parent: Option<Weak<Level>>,
    /// The entry whose submenu is open.
    opened: Cell<Option<usize>>,
    /// What happens if the pointer stays where it is.
    resting: RefCell<Option<Timer>>,
    typed: RefCell<String>,
    word_ends: RefCell<Option<Timer>>,
}

struct Line {
    button: gtk::Button,
    label: String,
    submenu: Option<Rc<Level>>,
}

impl Level {
    fn new(
        context: &Context,
        window: &gtk::Window,
        label: &str,
        entries: Vec<Entry>,
        does: &Own,
        parent: Option<Weak<Self>>,
    ) -> Rc<Self> {
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["menu-list"])
            .focusable(true)
            .build();
        let scroller = scrolling()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .build();
        #[allow(clippy::cast_possible_truncation, reason = "part of a window's height")]
        scroller.set_max_content_height((f64::from(window.height()) * TALLEST) as i32);
        let popover = gtk::Popover::builder()
            .accessible_role(gtk::AccessibleRole::Menu)
            .css_classes(["menu"])
            .has_arrow(false)
            // A submenu closes with its menu.
            .autohide(parent.is_none())
            .child(&scroller)
            .build();
        crate::cursor::follow(&popover);
        name(&popover, label);
        Rc::new_cyclic(|this| {
            let mut lines = Vec::new();
            for entry in entries {
                let line = match entry {
                    Entry::Separator => {
                        let line = gtk::Box::builder()
                            .css_classes(["menu-separator"])
                            .accessible_role(gtk::AccessibleRole::Separator)
                            .build();
                        list.append(&line);
                        continue;
                    }
                    Entry::Item(item) => {
                        let button = button(&item);
                        button.set_sensitive(!item.disabled);
                        button.mark("danger", item.danger);
                        let (this, choice) = (Weak::clone(this), item.choice);
                        button.connect_clicked(move |_| choose(&this, &choice));
                        Line {
                            button,
                            label: item.label,
                            submenu: None,
                        }
                    }
                    Entry::Submenu(menu) => {
                        let button = submenu_button(menu.label, menu.icon);
                        button.set_sensitive(!menu.disabled);
                        let own = Weak::clone(this);
                        let submenu =
                            Self::new(context, window, menu.label, menu.entries, does, Some(own));
                        submenu.hang_on(&button);
                        let (this, at) = (Weak::clone(this), lines.len());
                        button.connect_clicked(move |_| {
                            if let Some(this) = this.upgrade() {
                                this.enter_submenu(at);
                            }
                        });
                        Line {
                            button,
                            label: menu.label.to_owned(),
                            submenu: Some(submenu),
                        }
                    }
                };
                follow_pointer(&line.button, this, lines.len());
                list.append(&line.button);
                lines.push(line);
            }
            listen(&list, this);
            Self {
                context: context.clone(),
                popover,
                list,
                lines,
                own: does.clone(),
                parent,
                opened: Cell::new(None),
                resting: RefCell::default(),
                typed: RefCell::default(),
                word_ends: RefCell::default(),
            }
        })
    }

    fn hang_on(&self, button: &gtk::Button) {
        self.popover.set_parent(button);
        self.popover.set_position(gtk::PositionType::Right);
        self.popover.set_valign(gtk::Align::Start);
        self.popover.set_offset(GAP, -GAP);
        // A popover does not go by itself with the widget it hangs on.
        let popover = self.popover.downgrade();
        button.connect_destroy(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.unparent();
            }
        });
    }

    /// The entry that the pointer went to.
    fn under_pointer(&self) -> Option<gtk::Button> {
        let mut buttons = self.lines.iter().map(|line| &line.button);
        let is_there = |button: &&gtk::Button| {
            button.is_sensitive() && button.state_flags().contains(gtk::StateFlags::PRELIGHT)
        };
        buttons.find(is_there).cloned()
    }

    fn step(&self, step: Step) {
        let there = |line: &&Line| line.button.is_sensitive();
        let lines: Vec<&Line> = self.lines.iter().filter(there).collect();
        let Some(last) = lines.len().checked_sub(1) else {
            return;
        };
        let now = lines.iter().position(|line| line.button.is_focus());
        let to = match (step, now) {
            (Step::First, _) | (Step::Next, None) => 0,
            (Step::Last, _) | (Step::Previous, None) => last,
            (Step::Next, Some(at)) => last.min(at + 1),
            (Step::Previous, Some(at)) => at.saturating_sub(1),
        };
        lines[to].button.grab_focus();
    }

    /// Opens the submenu of an entry in place of another.
    fn open_submenu(&self, at: Option<usize>) {
        if self.opened.get() == at {
            return;
        }
        if let Some(line) = self.opened.replace(at).map(|at| &self.lines[at]) {
            line.button.mark("open", false);
            if let Some(submenu) = &line.submenu {
                submenu.open_submenu(None);
                submenu.popover.popdown();
            }
        }
        if let Some(line) = at.map(|at| &self.lines[at])
            && let Some(submenu) = &line.submenu
        {
            line.button.mark("open", true);
            submenu.popover.popup();
        }
    }

    fn enter_submenu(&self, at: usize) {
        self.resting.take();
        self.open_submenu(Some(at));
        if let Some(submenu) = &self.lines[at].submenu {
            submenu.step(Step::First);
        }
    }

    /// Back to the entry a submenu came from.
    fn leave(&self) -> bool {
        let Some(parent) = self.parent.as_ref().and_then(Weak::upgrade) else {
            return false;
        };
        if let Some(at) = parent.opened.get() {
            parent.open_submenu(None);
            parent.lines[at].button.grab_focus();
        }
        true
    }

    fn close_all(&self) {
        match self.parent.as_ref().and_then(Weak::upgrade) {
            Some(parent) => parent.close_all(),
            None => self.popover.popdown(),
        }
    }

    fn pointer_on(self: &Rc<Self>, at: usize) {
        let line = &self.lines[at];
        let opened = self.opened.get();
        // On the way into an open submenu the pointer crosses other entries.
        if opened.is_none() || opened == Some(at) {
            line.button.grab_focus();
        }
        let this = Rc::downgrade(self);
        let rested = move || {
            if let Some(this) = this.upgrade() {
                let line = &this.lines[at];
                line.button.grab_focus();
                this.open_submenu(line.submenu.is_some().then_some(at));
            }
        };
        let runtime = &self.context.app.app().runtime;
        self.resting.replace(Some(runtime.after(REST, rested)));
    }

    fn pointer_off(&self) {
        self.resting.take();
        if self.opened.get().is_none() {
            self.list.grab_focus();
        }
    }

    /// Goes to the next entry that starts with what is being typed.
    fn typed(self: &Rc<Self>, letter: char) {
        let this = Rc::downgrade(self);
        let end = self.context.app.app().runtime.after(WORD, move || {
            if let Some(this) = this.upgrade() {
                this.typed.take();
            }
        });
        self.word_ends.replace(Some(end));
        let mut typed = self.typed.borrow_mut();
        typed.extend(letter.to_lowercase());
        let first = typed.chars().next();
        // The same letter again goes on to the next one.
        let same = typed.chars().all(|c| Some(c) == first);
        let wanted = if same {
            first.map(String::from).unwrap_or_default()
        } else {
            typed.clone()
        };
        drop(typed);
        let count = self.lines.len();
        let now = self.lines.iter().position(|line| line.button.is_focus());
        let start = now.map_or(0, |at| at + usize::from(same));
        let next = (0..count).map(|step| &self.lines[(start + step) % count]);
        let mut fitting = next.filter(|line| {
            line.button.is_sensitive() && line.label.to_lowercase().starts_with(&wanted)
        });
        if let Some(line) = fitting.next() {
            line.button.grab_focus();
        }
    }

    fn key(self: &Rc<Self>, key: gdk::Key, held: gdk::ModifierType) -> bool {
        use gdk::Key;
        let held = held & gtk::accelerator_get_default_mod_mask();
        if !held.difference(gdk::ModifierType::SHIFT_MASK).is_empty() {
            return false;
        }
        match key {
            Key::Down | Key::KP_Down => self.step(Step::Next),
            Key::Up | Key::KP_Up => self.step(Step::Previous),
            Key::Home | Key::KP_Home | Key::Page_Up | Key::KP_Page_Up => self.step(Step::First),
            Key::End | Key::KP_End | Key::Page_Down | Key::KP_Page_Down => self.step(Step::Last),
            Key::Right | Key::KP_Right => {
                let on = |line: &Line| line.submenu.is_some() && line.button.is_focus();
                if let Some(at) = self.lines.iter().position(on) {
                    self.enter_submenu(at);
                }
            }
            Key::Left | Key::KP_Left => {
                self.leave();
            }
            Key::Escape => self.close_all(),
            // It stays in the menu.
            Key::Tab | Key::KP_Tab | Key::ISO_Left_Tab => {}
            _ => match key.to_unicode() {
                Some(letter) if !letter.is_control() => self.typed(letter),
                _ => return false,
            },
        }
        true
    }
}

fn choose(level: &Weak<Level>, choice: &Choice) {
    let Some(level) = level.upgrade() else { return };
    let context = level.context.clone();
    // First: the focus goes back to where it was, and what is done may take it on from there.
    let own = level.own.clone();
    level.close_all();
    match (choice, own) {
        (Choice::Own(at), Some(own)) => own(*at),
        _ => context.choose(choice),
    }
}

fn follow_pointer(button: &gtk::Button, level: &Weak<Level>, at: usize) {
    let motion = gtk::EventControllerMotion::new();
    let this = Weak::clone(level);
    motion.connect_enter(move |_, _, _| {
        if let Some(this) = this.upgrade() {
            this.pointer_on(at);
        }
    });
    let this = Weak::clone(level);
    motion.connect_leave(move |_| {
        if let Some(this) = this.upgrade() {
            this.pointer_off();
        }
    });
    button.add_controller(motion);
}

fn listen(list: &gtk::Box, level: &Weak<Level>) {
    let keys = gtk::EventControllerKey::new();
    let this = Weak::clone(level);
    keys.connect_key_pressed(move |_, key, _, held| {
        let taken = this.upgrade().is_some_and(|this| this.key(key, held));
        taken.into()
    });
    list.add_controller(keys);

    // A right button that was held down since the menu opened picks where it is let go.
    let held = gtk::EventControllerLegacy::new();
    let this = Weak::clone(level);
    held.connect_event(move |_, event| {
        let is_let_go = event.event_type() == gdk::EventType::ButtonRelease
            && event
                .downcast_ref::<gdk::ButtonEvent>()
                .is_some_and(|event| event.button() == gdk::BUTTON_SECONDARY);
        let picked = this.upgrade().filter(|_| is_let_go);
        let picked = picked.and_then(|this| this.under_pointer());
        picked.inspect(ButtonExt::emit_clicked).is_some().into()
    });
    list.add_controller(held);
}

fn text(label: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(label)
        .css_classes(["text"])
        .xalign(0.0)
        .hexpand(true)
        .max_width_chars(34)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

fn picture(shape: Shape, class: &str) -> gtk::Widget {
    let icon = Icon::new(shape, 16);
    icon.add_css_class(class);
    icon.upcast()
}

fn button(of: &Item) -> gtk::Button {
    let mut parts: Vec<gtk::Widget> = vec![text(&of.label).upcast()];
    parts.extend(of.hint.as_deref().map(|hint| {
        let hint = gtk::Label::builder().label(hint).css_classes(["hint"]);
        hint.build().upcast()
    }));
    parts.extend(of.icon.map(|glyph| picture(shape_of(glyph), "icon")));
    if let Some(checked) = of.checked {
        let check = picture(Shape::Check, "check");
        // It keeps its room.
        check.set_opacity(if checked { 1.0 } else { 0.0 });
        parts.push(check);
    }
    let role = match of.checked {
        Some(_) => gtk::AccessibleRole::MenuItemCheckbox,
        None => gtk::AccessibleRole::MenuItem,
    };
    let button = item(role, &parts);
    if let Some(checked) = of.checked {
        set_checked(&button, checked);
    }
    button
}

fn submenu_button(label: &str, icon: Glyph) -> gtk::Button {
    let parts = [
        text(label).upcast(),
        picture(shape_of(icon), "icon"),
        picture(Shape::ChevronRight, "chevron"),
    ];
    let button = item(gtk::AccessibleRole::MenuItem, &parts);
    button.update_property(&[gtk::accessible::Property::HasPopup(true)]);
    button
}

fn item(role: gtk::AccessibleRole, parts: &[gtk::Widget]) -> gtk::Button {
    gtk::Button::builder()
        .accessible_role(role)
        .css_classes(["menu-item"])
        .child(&row(&parts.iter().collect::<Vec<_>>()))
        .build()
}

pub const fn shape_of(glyph: Glyph) -> Shape {
    match glyph {
        Glyph::Archive => Shape::Archive,
        Glyph::ArchiveRestore => Shape::ArchiveRestore,
        Glyph::ArrowDown => Shape::ArrowDown,
        Glyph::ArrowUp => Shape::ArrowUp,
        Glyph::Ban => Shape::Ban,
        Glyph::Bell => Shape::Bell,
        Glyph::BellOff => Shape::BellOff,
        Glyph::ChartBar => Shape::ChartBar,
        Glyph::Mic => Shape::Mic,
        Glyph::Check => Shape::Check,
        Glyph::Images => Shape::Images,
        Glyph::ChevronsDownUp => Shape::ChevronsDownUp,
        Glyph::ChevronsUpDown => Shape::ChevronsUpDown,
        Glyph::CircleSlash => Shape::CircleSlash,
        Glyph::CircleStop => Shape::CircleStop,
        Glyph::Copy => Shape::Copy,
        Glyph::FileCode => Shape::FileCode,
        Glyph::FileUp => Shape::FileUp,
        Glyph::FolderInput => Shape::FolderInput,
        Glyph::FolderMinus => Shape::FolderMinus,
        Glyph::FolderPlus => Shape::FolderPlus,
        Glyph::Forward => Shape::Forward,
        Glyph::Hash => Shape::Hash,
        Glyph::Info => Shape::Info,
        Glyph::Key => Shape::Key,
        Glyph::Link => Shape::Links,
        Glyph::ListPlus => Shape::ListPlus,
        Glyph::LogOut => Shape::LogOut,
        Glyph::IdCard => Shape::IdCard,
        Glyph::MessageSquare => Shape::MessageSquare,
        Glyph::ShieldOff => Shape::ShieldOff,
        Glyph::Sigma => Shape::Sigma,
        Glyph::UserMinus => Shape::UserMinus,
        Glyph::X => Shape::X,
        Glyph::MessageSquareDot => Shape::MessageSquareDot,
        Glyph::Pencil => Shape::Pencil,
        Glyph::Pin => Shape::Pin,
        Glyph::PinOff => Shape::PinOff,
        Glyph::Reply => Shape::Reply,
        Glyph::RotateCw => Shape::RotateCw,
        Glyph::Rows => Shape::Rows,
        Glyph::ShieldCheck => Shape::ShieldCheck,
        Glyph::Smile => Shape::Smile,
        Glyph::SmilePlus => Shape::SmilePlus,
        Glyph::Sticker => Shape::Sticker,
        Glyph::Timer => Shape::Timer,
        Glyph::Trash => Shape::Trash,
        Glyph::UserPlus => Shape::UserPlus,
    }
}
