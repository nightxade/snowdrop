//! The chats a space can have, to search and tick.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Timer;
use snowdrop_domain::ConversationId;
use snowdrop_view::dialog::{Checklist, Choice, SpaceDialog};

use snowdrop_view::Portraits;

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Tick, heading, search_field};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::{line, name, row};
use crate::wrap::wrapping;

/// The pointer lies still when it has not moved for this long.
const STILL: Duration = Duration::from_millis(300);
/// The most the list takes, in px and as a part of the window, and the most the picked ones do.
const TALLEST: f64 = 300.0;
const PART: f64 = 0.36;
const TALLEST_PICKED: f64 = 64.0;

type OnPick = Rc<dyn Fn(&ConversationId, bool)>;

pub struct Picker {
    pub root: gtk::Box,
    context: Context,
    on_pick: OnPick,
    count: gtk::Label,
    query: gtk::Text,
    picked: gtk::ScrolledWindow,
    chips: RefCell<Keyed<ConversationId, Chip>>,
    list: gtk::ScrolledWindow,
    suggestions: gtk::Box,
    because: gtk::Label,
    suggested: RefCell<Keyed<ConversationId, ChatTick>>,
    all: RefCell<Keyed<ConversationId, ChatTick>>,
    all_box: gtk::Box,
    all_heading: gtk::Label,
    nothing: gtk::Label,
    hold: Hold,
    dialog: RefCell<Option<SpaceDialog>>,
    due: Cell<bool>,
}

/// Picking changes what is suggested. While the user is on the list the suggestions stay as they
/// are, so that no row jumps away from under a click or a key press.
struct Hold {
    kept: RefCell<Vec<Choice>>,
    pointer: Cell<bool>,
    at: Cell<(f64, f64)>,
    still: RefCell<Option<Timer>>,
    focus: gtk::EventControllerFocus,
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn scroller(child: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .build()
}

impl Picker {
    pub fn new(context: &Context, on_pick: impl Fn(&ConversationId, bool) + 'static) -> Rc<Self> {
        let root = column("labelled");
        let title = heading("Conversations");
        title.set_hexpand(true);
        let count = gtk::Label::builder().css_classes(["count"]).build();
        root.append(&row(&[title.upcast_ref(), count.upcast_ref()]));
        let (field, query) =
            search_field("Search conversations to add", "Search groups and people");
        root.append(&field);
        let chips = wrapping("chips");
        name(&chips, "Picked conversations");
        let picked = scroller(&chips);
        root.append(&picked);

        let rows = column("checklist");
        let suggestions = column("section");
        let because = gtk::Label::new(None);
        let above = row(&[
            Icon::new(Shape::Sparkles, 12).upcast_ref(),
            because.upcast_ref(),
        ]);
        above.add_css_class("section-name");
        suggestions.append(&above);
        let suggested = column("rows");
        name(&suggested, "Suggested");
        suggestions.append(&suggested);
        rows.append(&suggestions);
        let all_heading = heading("All conversations");
        all_heading.set_css_classes(&["section-name"]);
        rows.append(&all_heading);
        let all = column("rows");
        rows.append(&all);
        let nothing = gtk::Label::builder()
            .css_classes(["nothing"])
            .xalign(0.0)
            .wrap(true)
            .build();
        rows.append(&nothing);
        let list = scroller(&rows);
        root.append(&list);

        let this = Rc::new(Self {
            root,
            context: context.clone(),
            on_pick: Rc::new(on_pick),
            count,
            query,
            picked,
            chips: RefCell::new(Keyed::new(chips)),
            list,
            suggestions,
            because,
            suggested: RefCell::new(Keyed::new(suggested)),
            all: RefCell::new(Keyed::new(all.clone())),
            all_box: all,
            all_heading,
            nothing,
            hold: Hold {
                kept: RefCell::default(),
                pointer: Cell::default(),
                at: Cell::default(),
                still: RefCell::default(),
                focus: gtk::EventControllerFocus::new(),
            },
            dialog: RefCell::default(),
            due: Cell::default(),
        });
        this.listen();
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.query.connect_text_notify(move |_| {
            if let Some(this) = with.upgrade() {
                this.show();
            }
        });
        let with = Rc::downgrade(self);
        // Only now is it known how high the window is.
        self.root.connect_map(move |_| {
            if let Some(this) = with.upgrade() {
                this.show_soon();
            }
        });
        let motion = gtk::EventControllerMotion::new();
        let with = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(this) = with.upgrade() {
                this.pointer_moved((x, y));
            }
        });
        let with = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(this) = with.upgrade() {
                this.pointer_rests();
            }
        });
        self.list.add_controller(motion);
        let with = Rc::downgrade(self);
        self.hold.focus.connect_leave(move |_| {
            if let Some(this) = with.upgrade() {
                this.show_soon();
            }
        });
        self.list.add_controller(self.hold.focus.clone());
    }

    /// GTK also says so when something moved under a pointer that did not.
    fn pointer_moved(self: &Rc<Self>, to: (f64, f64)) {
        if self.hold.at.replace(to) == to {
            return;
        }
        self.hold.pointer.set(true);
        let with = Rc::downgrade(self);
        let still = self.context.app.app().runtime.after(STILL, move || {
            if let Some(this) = with.upgrade() {
                this.pointer_rests();
            }
        });
        self.hold.still.replace(Some(still));
    }

    fn pointer_rests(self: &Rc<Self>) {
        self.hold.pointer.set(false);
        self.show_soon();
    }

    fn is_held(&self) -> bool {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let by_keyboard = window.is_some_and(|window| window.gets_focus_visible());
        self.hold.pointer.get() || (by_keyboard && self.hold.focus.contains_focus())
    }

    pub fn draw(self: &Rc<Self>, dialog: &SpaceDialog) {
        self.dialog.replace(Some(dialog.clone()));
        self.show();
    }

    /// Not from inside of what GTK is doing now.
    fn show_soon(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let with = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = with.upgrade() {
                this.due.set(false);
                this.show();
            }
        });
    }

    fn show(self: &Rc<Self>) {
        let dialog = self.dialog.borrow();
        let Some(dialog) = &*dialog else { return };
        let query = self.query.text();
        let list = dialog.checklist(&self.context.overview, &query);
        let searches = !query.trim().is_empty();
        self.fit();
        self.count
            .set_text(&format!("{} selected", dialog.draft.chats.len()));
        self.picked.set_visible(!list.picked.is_empty());
        let chips = list.picked.iter().map(|chip| (chip.0.clone(), chip));
        self.chips
            .borrow_mut()
            .show(chips, |(chat, _)| Chip::new(self, chat));

        if !searches {
            self.suggest(&list);
        }
        let suggests = !searches && !self.hold.kept.borrow().is_empty();
        self.suggestions.set_visible(suggests);
        self.because.set_text(list.because);
        self.all_heading.set_visible(suggests);
        let results = if searches {
            "Results"
        } else {
            "All conversations"
        };
        name(&self.all_box, results);
        let rows = list.all.iter().map(|row| (row.chat.clone(), row));
        self.all.borrow_mut().show(rows, |row| {
            ChatTick::new(&self.context.portraits, &self.on_pick, &row.chat)
        });
        self.nothing.set_visible(list.all.is_empty());
        self.nothing.set_text(&Checklist::nothing(&query));
    }

    fn suggest(&self, list: &Checklist) {
        let mut kept = self.hold.kept.borrow_mut();
        if self.is_held() {
            // The same ones, as they are now.
            kept.retain_mut(|row| {
                let now = list.all.iter().find(|now| now.chat == row.chat);
                row.picked = now.is_some_and(|now| now.picked);
                now.is_some()
            });
        } else {
            kept.clone_from(&list.suggested);
        }
        let rows = kept.iter().map(|row| (row.chat.clone(), row));
        self.suggested.borrow_mut().show(rows, |row| {
            ChatTick::new(&self.context.portraits, &self.on_pick, &row.chat)
        });
    }

    fn fit(&self) {
        let scale = self.context.scale();
        let window = self.root.root().map(|window| window.height());
        let part = window.map_or(f64::INFINITY, |height| f64::from(height) * PART);
        #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
        let px = |height: f64| height.round() as i32;
        self.list
            .set_max_content_height(px((TALLEST * scale).min(part)));
        self.picked
            .set_max_content_height(px(TALLEST_PICKED * scale));
    }
}

/// A chat to tick.
struct ChatTick {
    tick: Tick,
    avatar: Avatar,
    title: gtk::Label,
    about: gtk::Label,
}

impl ChatTick {
    fn new(portraits: &Portraits, on_pick: &OnPick, chat: &ConversationId) -> Self {
        let avatar = Avatar::new(portraits, 24);
        let (title, about) = (line("title"), line("meta"));
        let text = column("text");
        text.append(&title);
        text.append(&about);
        let (on_pick, chat) = (Rc::clone(on_pick), chat.clone());
        let tick = Tick::new(
            "check-row",
            &[avatar.root.upcast_ref(), text.upcast_ref()],
            move |on| {
                on_pick(&chat, on);
            },
        );
        Self {
            tick,
            avatar,
            title,
            about,
        }
    }
}

impl Drawn<Choice> for ChatTick {
    fn root(&self) -> gtk::Widget {
        self.tick.root.clone().upcast()
    }

    fn draw(&self, choice: &Choice) {
        self.tick.set(choice.picked);
        self.avatar.draw(&choice.face);
        self.title.set_text(&choice.title);
        self.about.set_text(&choice.about);
        name(
            &self.tick.root,
            &format!("{} {}", choice.title, choice.about),
        );
    }
}

/// A chat that was picked, to take back.
struct Chip {
    root: gtk::Box,
    title: gtk::Label,
    remove: gtk::Button,
}

impl Chip {
    fn new(picker: &Rc<Picker>, chat: &ConversationId) -> Self {
        let title = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .build();
        let remove = gtk::Button::builder()
            .child(&Icon::new(Shape::X, 12))
            .css_classes(["chip-remove"])
            .valign(gtk::Align::Center)
            .build();
        let (with, chat) = (Rc::downgrade(picker), chat.clone());
        remove.connect_clicked(move |_| {
            if let Some(picker) = with.upgrade() {
                // The button goes, and must not take the focus out of the dialog with it.
                picker.query.grab_focus();
                (picker.on_pick)(&chat, false);
            }
        });
        let root = gtk::Box::builder().css_classes(["chip"]).build();
        root.append(&title);
        root.append(&remove);
        Self {
            root,
            title,
            remove,
        }
    }
}

impl Drawn<(ConversationId, String)> for Chip {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, (_, title): &(ConversationId, String)) {
        self.title.set_text(title);
        name(&self.remove, &format!("Remove {title}"));
    }
}
