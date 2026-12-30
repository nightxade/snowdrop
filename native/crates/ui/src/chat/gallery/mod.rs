//! What was shared in the open chat, beside its messages.

mod row;
mod square;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::{
    Gallery, GalleryKind, More, OnceGone, Shared, SharedThen, TABS, Tab, nothing_for,
};

use super::found::column;
use super::search::{Side, says};
use crate::boxed;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::frames::each_frame;
use crate::icon::Shape;
use crate::keyed::{Drawn, Keyed};
use crate::parts::{empty_state, holds_focus, icon_button, line, name, scrolling};
use crate::plan::{Plan, Planned};
use crate::roving::Roving;
use crate::style::Mark;
use crate::viewer::Run;
use row::Row;
use square::Square;

/// How far out of view things are fetched already, in px of the design.
const NEAR: f64 = 240.0;
/// This close to the last picture the viewer has more of them read.
const AHEAD: usize = 2;

/// Where the gallery is, while it is open.
pub struct Slot {
    pub root: gtk::Box,
    _watching: [Subscription; 2],
}

impl Slot {
    /// `toggle` is the button that opens and closes it.
    pub fn new(context: &Context, toggle: &gtk::Button) -> Self {
        let root = gtk::Box::builder().hexpand(false).visible(false).build();
        let open: Rc<RefCell<Option<Rc<Panel>>>> = Rc::default();
        let show = {
            let (context, root, toggle) = (context.clone(), root.clone(), toggle.clone());
            move || {
                let is_open = *context.side.get() == Side::Gallery;
                let ui = context.app.stores.ui.get();
                let chat = ui.selected().filter(|_| is_open).cloned();
                drop(ui);
                if open.borrow().as_ref().map(|panel| &panel.chat) == chat.as_ref() {
                    return;
                }
                if let Some(before) = open.take() {
                    context.behind_side.let_in();
                    if holds_focus(&before.root) {
                        toggle.grab_focus();
                    }
                    root.remove(&before.root);
                }
                root.set_visible(chat.is_some());
                // Another chat has another one.
                let panel = chat.map(|chat| Panel::new(&context, chat));
                if let Some(panel) = &panel {
                    root.append(&panel.root);
                }
                open.replace(panel);
            }
        };
        let show = Rc::new(show);
        let again = Rc::clone(&show);
        let side = context.side.watch(|side| *side, move |_| again());
        let ui = &context.app.stores.ui;
        let selected = ui.watch(|ui: &Ui| ui.selected().cloned(), move |_| show());
        Self {
            root,
            _watching: [side, selected],
        }
    }
}

/// What the things in the gallery have in common.
#[derive(Clone)]
struct Here {
    context: Context,
    /// Shows a picture over the whole window.
    opens: Rc<dyn Fn(&str)>,
}

impl Here {
    fn go_to(&self, message: &MessageId) {
        // Over the chat it would hide it.
        if self.context.layout.get().narrow {
            self.context.side.update(|side| *side = Side::Nothing);
        }
        if let Some(rows) = self.context.chat.rows() {
            rows.reveal(message);
        }
    }
}

struct Panel {
    root: gtk::Box,
    chat: ConversationId,
    here: Here,
    gallery: Gallery,
    tabs: [gtk::Button; TABS.len()],
    pages: gtk::Stack,
    squares: gtk::Box,
    squares_plan: Planned,
    lines: gtk::Box,
    failed: gtk::Box,
    nothing: gtk::Box,
    here_page: gtk::Box,
    scroller: gtk::ScrolledWindow,
    roving: Roving,
    sections: RefCell<Keyed<String, Section>>,
    more: gtk::Box,
    more_says: gtk::Label,
    more_button: gtk::Button,
    /// The tab on show.
    shown: Cell<Option<GalleryKind>>,
    /// It is about to look at what is near.
    looks: Cell<bool>,
    watching: RefCell<Vec<Subscription>>,
}

impl Panel {
    fn new(context: &Context, chat: ConversationId) -> Rc<Self> {
        Rc::new_cyclic(|this: &std::rc::Weak<Self>| {
            let of = this.clone();
            let opens = Rc::new(move |key: &str| {
                if let Some(this) = of.upgrade() {
                    this.open(key);
                }
            });
            Self::build(context, chat, opens)
        })
        .begun()
    }

    fn build(context: &Context, chat: ConversationId, opens: Rc<dyn Fn(&str)>) -> Self {
        let tabs = TABS.map(|(_, label)| {
            gtk::Button::builder()
                .css_classes(["gallery-tab"])
                .label(label)
                .hexpand(true)
                .accessible_role(gtk::AccessibleRole::Tab)
                .build()
        });
        let (squares, squares_plan) = Planned::parent("gallery-coming");
        squares.set_halign(gtk::Align::Fill);
        squares.set_valign(gtk::Align::Start);
        for _ in 0..12 {
            squares.append(&gtk::Box::builder().css_classes(["gallery-blank"]).build());
        }
        let lines = column("gallery-coming");
        for _ in 0..4 {
            lines.append(&gtk::Box::builder().css_classes(["gallery-blank"]).build());
        }
        let failed = empty_state(
            Shape::CircleAlert,
            "Couldn't load this tab",
            "Your stored history couldn't be read.",
        );
        let nothing = column("gallery-nothing");

        let list = column("gallery-sections");
        let roving = Roving::grid(&list);
        let more_says = gtk::Label::new(None);
        let more_button = button("", Variant::Secondary);
        more_button.add_css_class("small");
        let more = gtk::Box::builder()
            .css_classes(["gallery-more"])
            .halign(gtk::Align::Center)
            .build();
        more.append(&more_says);
        more.append(&more_button);
        let inside = column("gallery-body");
        inside.append(&roving);
        inside.append(&more);
        // As high as the page on show, whatever the others are.
        let pages = gtk::Stack::builder().vhomogeneous(false).build();
        pages.set_accessible_role(gtk::AccessibleRole::TabPanel);
        let all: [&gtk::Widget; 5] = [
            squares.upcast_ref(),
            lines.upcast_ref(),
            failed.upcast_ref(),
            nothing.upcast_ref(),
            inside.upcast_ref(),
        ];
        for page in all {
            pages.add_child(page);
        }
        let scroller = scrolling()
            .child(&pages)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let root = column("gallery");
        root.set_accessible_role(gtk::AccessibleRole::Region);
        root.hook("gallery-panel");
        name(&root, "Media, files and links");
        Self {
            root,
            gallery: Gallery::new(&context.app, &context.dates, &chat),
            chat,
            here: Here {
                context: context.clone(),
                opens,
            },
            tabs,
            pages,
            squares,
            squares_plan,
            lines,
            failed,
            nothing,
            here_page: inside,
            scroller,
            sections: RefCell::new(Keyed::new(list)),
            roving,
            more,
            more_says,
            more_button,
            shown: Cell::default(),
            looks: Cell::default(),
            watching: RefCell::default(),
        }
    }

    fn begun(self: Rc<Self>) -> Rc<Self> {
        let title = line("gallery-title");
        title.set_text("Media, files & links");
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        let close = icon_button(Shape::X, "Close media (Esc)", "");
        let side = self.here.context.side.clone();
        close.connect_clicked(move |_| side.update(|side| *side = Side::Nothing));
        let head = gtk::Box::builder().css_classes(["gallery-head"]).build();
        head.append(&title);
        head.append(&close);
        let tabs = gtk::Box::builder()
            .css_classes(["gallery-tabs"])
            .homogeneous(true)
            .accessible_role(gtk::AccessibleRole::TabList)
            .build();
        name(&tabs, "Kind of item");
        for tab in &self.tabs {
            tabs.append(tab);
        }
        let importing = says(
            "Still importing your phone's message history. Older items may be missing until it \
             finishes.",
            "chat-search-importing",
        );
        let again = button("Try again", Variant::Secondary);
        again.add_css_class("small");
        again.set_halign(gtk::Align::Center);
        self.failed.append(&again);
        self.root.append(&boxed::title("media"));
        self.root.append(&head);
        self.root.append(&tabs);
        self.root.append(&importing);
        self.root.append(&self.scroller);
        self.listen(&tabs, &again, importing);
        self.draw();
        self
    }

    fn listen(self: &Rc<Self>, tabs: &gtk::Box, again: &gtk::Button, importing: gtk::Label) {
        let of = Rc::downgrade(self);
        let redraw = move || {
            if let Some(this) = of.upgrade() {
                this.draw();
            }
        };
        let context = &self.here.context;
        let (now, scale) = (redraw.clone(), context.clone());
        let importing = context.app.stores.session.watch(
            |session: &Session| matches!(session.history_import, HistoryImport::Importing { .. }),
            move |now| importing.set_visible(*now),
        );
        self.watching.replace(vec![
            self.gallery.changed().subscribe(move |()| now()),
            context
                .app
                .stores
                .settings
                .watch(move |_| scale.scale().to_bits(), move |_| redraw()),
            importing,
        ]);

        for button in [again, &self.more_button] {
            let of = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = of.upgrade() {
                    this.gallery.load_more();
                }
            });
        }
        for (button, (kind, _)) in self.tabs.iter().zip(TABS) {
            let of = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = of.upgrade() {
                    this.go_to(kind);
                }
            });
        }
        let arrows = gtk::EventControllerKey::new();
        let of = Rc::downgrade(self);
        arrows.connect_key_pressed(move |_, key, _, held| {
            let held = held & gtk::accelerator_get_default_mod_mask();
            let Some(this) = of.upgrade().filter(|_| held.is_empty()) else {
                return glib::Propagation::Proceed;
            };
            let kind = this.gallery.kind();
            let at = TABS.iter().position(|(own, _)| *own == kind);
            let (at, count) = (at.unwrap_or_default(), TABS.len());
            let to = match key {
                gdk::Key::Right | gdk::Key::KP_Right => (at + 1) % count,
                gdk::Key::Left | gdk::Key::KP_Left => (at + count - 1) % count,
                gdk::Key::Home | gdk::Key::KP_Home => 0,
                gdk::Key::End | gdk::Key::KP_End => count - 1,
                _ => return glib::Propagation::Proceed,
            };
            this.go_to(TABS[to].0);
            glib::Propagation::Stop
        });
        tabs.add_controller(arrows);

        let escape = gtk::EventControllerKey::new();
        let side = context.side.clone();
        escape.connect_key_pressed(move |_, key, _, _| {
            let ends = key == gdk::Key::Escape;
            if ends {
                side.update(|side| *side = Side::Nothing);
            }
            ends.into()
        });
        self.root.add_controller(escape);

        let look = || {
            let of = Rc::downgrade(self);
            move |_: &gtk::Adjustment| {
                if let Some(this) = of.upgrade() {
                    this.look_soon();
                }
            }
        };
        let at = self.scroller.vadjustment();
        at.connect_value_changed(look());
        at.connect_changed(look());
    }

    /// Shows a tab the user chose.
    fn go_to(&self, kind: GalleryKind) {
        self.gallery.show(kind);
        let tabs = self.tabs.iter().zip(TABS);
        for (tab, _) in tabs.filter(|(_, (own, _))| *own == kind) {
            tab.grab_focus();
        }
    }

    fn draw(self: &Rc<Self>) {
        let kind = self.gallery.kind();
        let is_other = self.shown.replace(Some(kind)) != Some(kind);
        for (tab, (own, _)) in self.tabs.iter().zip(TABS) {
            tab.mark("active", own == kind);
            tab.update_state(&[State::Selected(Some(own == kind))]);
            // Tab goes to the one on show.
            tab.set_focusable(own == kind);
        }
        let had_focus = holds_focus(&self.pages);
        let now = self.gallery.tab();
        let then = match &now {
            Tab::Here(then, _) => &then[..],
            _ => &[],
        };
        self.here
            .context
            .viewer
            .follow(&self.root, || SharedThen::frames(then));
        let sections: Vec<_> = then.iter().map(|then| (kind, then.clone())).collect();
        // The same days are on every tab, with other things.
        let models = sections
            .iter()
            .map(|of| (format!("{kind:?} {}", of.1.key), of));
        let make = |of: &(GalleryKind, SharedThen)| Section::new(&self.here, &self.roving, of.0);
        self.sections.borrow_mut().show(models, make);
        let page: &gtk::Widget = match now {
            Tab::Loading if kind == GalleryKind::Media => {
                let scale = self.here.context.scale();
                self.squares_plan.set_plan(Plan::Squares(12), scale);
                self.squares.upcast_ref()
            }
            Tab::Loading => self.lines.upcast_ref(),
            Tab::Failed => self.failed.upcast_ref(),
            Tab::Empty => {
                self.say_nothing(kind);
                self.nothing.upcast_ref()
            }
            Tab::Here(_, more) => {
                self.say_more(more);
                self.here_page.upcast_ref()
            }
        };
        self.pages.set_visible_child(page);
        if is_other {
            self.scroller.vadjustment().set_value(0.0);
        }
        // What had it is gone.
        if had_focus && !holds_focus(&self.pages) && !self.roving.focus_tab_stop() {
            self.go_to(kind);
        }
        self.look_soon();
    }

    fn say_nothing(&self, kind: GalleryKind) {
        while let Some(before) = self.nothing.first_child() {
            self.nothing.remove(&before);
        }
        let shape = match kind {
            GalleryKind::Media => Shape::Image,
            GalleryKind::Audio => Shape::AudioLines,
            GalleryKind::Links => Shape::Link,
            GalleryKind::Files => Shape::FileText,
        };
        let (title, body) = nothing_for(kind);
        self.nothing.append(&empty_state(shape, title, body));
    }

    fn say_more(&self, more: More) {
        self.more.set_visible(more != More::None);
        let (says, button) = match more {
            More::Loading => (Some("Loading…"), None),
            More::Failed => (Some("Couldn't load more."), Some("Try again")),
            More::Some | More::None => (None, Some("Load more")),
        };
        self.more_says.set_visible(says.is_some());
        self.more_says.set_text(says.unwrap_or_default());
        self.more_button.set_visible(button.is_some());
        self.more_button.set_label(button.unwrap_or_default());
    }

    /// Shows a picture over the whole window, with all the others to go to.
    fn open(self: &Rc<Self>, key: &str) {
        let Tab::Here(then, _) = self.gallery.tab() else {
            return;
        };
        let of = Rc::downgrade(self);
        let run = Run {
            frames: SharedThen::frames(&then),
            key: key.to_owned(),
            once_gone: OnceGone::Nothing,
            went: Box::new(move |left| {
                if let Some(this) = of.upgrade().filter(|_| left <= AHEAD) {
                    this.gallery.load_more();
                }
            }),
        };
        self.here.context.viewer.open(&self.root, run);
    }

    // What is in view

    /// Looks at what is in view once everything has its place.
    fn look_soon(self: &Rc<Self>) {
        if self.looks.replace(true) {
            return;
        }
        let of = Rc::downgrade(self);
        let is_placed = Cell::new(false);
        each_frame(&self.root, move |_, _| {
            // This comes before the layout of a frame, so it takes the next one.
            if !is_placed.replace(true) {
                return glib::ControlFlow::Continue;
            }
            if let Some(this) = of.upgrade() {
                this.looks.set(false);
                this.look();
            }
            glib::ControlFlow::Break
        });
    }

    fn look(self: &Rc<Self>) {
        if self.pages.visible_child().as_ref() != Some(self.here_page.upcast_ref()) {
            return;
        }
        let near = NEAR * self.here.context.scale();
        let high = f64::from(self.scroller.height());
        let mut all_placed = true;
        for (_, section) in self.sections.borrow().shown() {
            for (_, thing) in section.things.borrow().shown() {
                let place = thing.root().compute_bounds(&self.scroller);
                let place = place.filter(|place| place.height() > 0.0);
                all_placed &= place.is_some();
                let is_near = place.is_some_and(|place| {
                    let (top, tall) = (f64::from(place.y()), f64::from(place.height()));
                    top < high + near && top + tall > -near
                });
                thing.set_near(is_near);
            }
        }
        if !all_placed {
            // More came in since. How long the list is, is not known yet either.
            self.look_soon();
            return;
        }
        let at = self.scroller.vadjustment();
        let is_at_end = at.upper() - at.value() - at.page_size() < near;
        if is_at_end && matches!(self.gallery.tab(), Tab::Here(_, More::Some)) {
            self.gallery.load_more();
        }
    }
}

/// What was shared around the same time.
struct Section {
    root: gtk::Box,
    here: Here,
    heading: gtk::Label,
    plan: Option<Planned>,
    things: RefCell<Keyed<String, Thing>>,
    roving: Roving,
}

enum Thing {
    Square(Square),
    Row(Row),
}

impl Section {
    fn new(here: &Here, roving: &Roving, kind: GalleryKind) -> Self {
        let root = column("gallery-section");
        root.set_accessible_role(gtk::AccessibleRole::Group);
        let heading = line("gallery-heading");
        heading.set_accessible_role(gtk::AccessibleRole::Heading);
        let (list, plan) = if kind == GalleryKind::Media {
            let (list, plan) = Planned::parent("gallery-grid");
            list.set_halign(gtk::Align::Fill);
            (list, Some(plan))
        } else {
            (column("gallery-list"), None)
        };
        list.set_accessible_role(gtk::AccessibleRole::List);
        root.append(&heading);
        root.append(&list);
        Self {
            root,
            here: here.clone(),
            heading,
            plan,
            things: RefCell::new(Keyed::new(list)),
            roving: roving.clone(),
        }
    }
}

impl Drawn<(GalleryKind, SharedThen)> for Section {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, (kind, then): &(GalleryKind, SharedThen)) {
        self.heading.set_text(&then.label);
        name(&self.root, &then.label);
        if let Some(plan) = &self.plan {
            let count = then.items.len();
            plan.set_plan(Plan::Squares(count), self.here.context.scale());
        }
        let models = then.items.iter().map(|item| (item.key.clone(), item));
        self.things.borrow_mut().show(models, |item| {
            if *kind == GalleryKind::Media {
                Thing::Square(Square::new(&self.here, &self.roving, item))
            } else {
                Thing::Row(Row::new(&self.here, *kind, item))
            }
        });
    }
}

impl Thing {
    fn root(&self) -> gtk::Widget {
        match self {
            Self::Square(square) => square.root().clone().upcast(),
            Self::Row(row) => row.root().clone().upcast(),
        }
    }

    /// Whether it is in view, or soon will be.
    fn set_near(&self, is_near: bool) {
        match self {
            Self::Square(square) => square.set_near(is_near),
            Self::Row(row) => row.set_near(is_near),
        }
    }
}

impl Drawn<Shared> for Thing {
    fn root(&self) -> gtk::Widget {
        self.root()
    }

    fn draw(&self, now: &Shared) {
        match self {
            Self::Square(square) => square.draw(now),
            Self::Row(row) => row.draw(now),
        }
    }
}
