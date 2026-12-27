//! The lists that open from the top of the chat: what is pinned, and who mentioned the user.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::{Found, Listing, Portraits, Results, What};

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::{color_class, line, name, row, set_expanded};
use crate::popover::{self, At};
use crate::prose::Prose;
use crate::style::Mark;

/// In px, and as parts of the window.
const WIDTH: f64 = 440.0;
const BESIDE: f64 = 24.0;
const TALLEST: f64 = 560.0;
const PART: f64 = 0.7;
const LINES: i32 = 3;

struct Words {
    title: &'static str,
    icon: Shape,
    nothing: [&'static str; 2],
}

const fn words(what: &What) -> Words {
    match what {
        What::Pinned(_) => Words {
            title: "Pinned messages",
            icon: Shape::Pin,
            nothing: [
                "Nothing pinned yet",
                "Pin a message from its menu to keep it here for everyone in the conversation.",
            ],
        },
        What::Mentions => Words {
            title: "Mentions",
            icon: Shape::AtSign,
            nothing: [
                "No mentions",
                "When someone @mentions you, it shows up here.",
            ],
        },
    }
}

struct List {
    results: Results,
    popover: gtk::Popover,
    pages: gtk::Stack,
    loading: gtk::Box,
    failed: gtk::Box,
    nothing: gtk::Box,
    scroller: gtk::ScrolledWindow,
    rows: RefCell<Keyed<MessageId, Row>>,
    portraits: Portraits,
    on_open: OnOpen,
    /// The first of them got the focus, which nothing else in here could have.
    begun: Cell<bool>,
}

pub type OnOpen = Rc<dyn Fn(&ConversationId, Option<&Place>, &MessageId)>;

pub fn open(context: &Context, what: What, from: &gtk::Button) {
    let Some(window) = from.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let words = words(&what);
    let results = Results::new(&context.app, &context.dates, what);
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["found"])
        .build();
    let scale = context.scale();
    #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
    let px = |at: f64| at.round() as i32;
    root.set_width_request(px(
        (WIDTH * scale).min(f64::from(window.width()) - BESIDE * scale)
    ));
    let popover = popover::sheet(words.title, &root);
    let with = context.clone();
    let on_open: OnOpen = {
        let popover = popover.downgrade();
        Rc::new(move |chat, place, id| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
            let ui = &with.app.stores.ui;
            if place.is_some() {
                ui.update(|ui| ui.select_conversation(chat, place.cloned()));
            }
            if let Some(rows) = with.chat.rows() {
                rows.reveal(id);
            }
        })
    };
    let tallest = (TALLEST * scale).min(f64::from(window.height()) * PART);
    let list = Rc::new(List::new(
        &context.portraits,
        &root,
        &words,
        results,
        popover.clone(),
        px(tallest),
        on_open,
    ));
    let of = Rc::downgrade(&list);
    let changed = list.results.changed().subscribe(move |()| {
        if let Some(list) = of.upgrade() {
            list.draw();
        }
    });
    list.draw();
    let button = from.clone();
    let keep = Rc::clone(&list);
    let is_open = popover::open(
        &popover,
        context,
        from.upcast_ref(),
        At::BelowEnd,
        move || {
            button.mark("active", false);
            set_expanded(&button, false);
            // Not while one of its rows is still being pressed.
            glib::idle_add_local_once(move || drop((keep, changed)));
        },
    );
    if is_open {
        from.mark("active", true);
        set_expanded(from, true);
        list.begin();
    }
}

pub fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

pub fn centred(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(text)
        .wrap(true)
        .max_width_chars(1)
        .hexpand(true)
        .justify(gtk::Justification::Center)
        .build()
}

/// Places for what is still being looked for.
pub fn coming(class: &str) -> gtk::Box {
    let coming = column(class);
    for _ in 0..3 {
        coming.append(&gtk::Box::builder().css_classes(["found-coming"]).build());
    }
    coming
}

impl List {
    fn new(
        portraits: &Portraits,
        root: &gtk::Box,
        words: &Words,
        results: Results,
        popover: gtk::Popover,
        tallest: i32,
        on_open: OnOpen,
    ) -> Self {
        let title = line("found-title");
        title.set_text(words.title);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        let head = row(&[Icon::new(words.icon, 18).upcast_ref(), title.upcast_ref()]);
        head.add_css_class("found-head");
        root.append(&head);

        let loading = coming("found-list");
        let failed = column("found-nothing");
        failed.append(&centred("Couldn’t load this list.", "found-text"));
        let again = button("", Variant::Secondary);
        again.add_css_class("small");
        again.set_halign(gtk::Align::Center);
        again.set_child(Some(&row(&[
            Icon::new(Shape::RotateCw, 14).upcast_ref(),
            gtk::Label::new(Some("Retry")).upcast_ref(),
        ])));
        name(&again, "Retry");
        failed.append(&again);
        let nothing = column("found-nothing");
        nothing.append(&centred(words.nothing[0], "found-nothing-title"));
        nothing.append(&centred(words.nothing[1], "found-text"));

        let rows = column("found-list");
        rows.set_accessible_role(gtk::AccessibleRole::List);
        name(&rows, words.title);
        let list = gtk::ScrolledWindow::builder()
            .child(&rows)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(tallest)
            .build();
        let pages = gtk::Stack::builder().vhomogeneous(false).build();
        let all: [&gtk::Widget; 4] = [
            loading.upcast_ref(),
            failed.upcast_ref(),
            nothing.upcast_ref(),
            list.upcast_ref(),
        ];
        for page in all {
            pages.add_child(page);
        }
        root.append(&pages);
        let this = Self {
            results,
            popover,
            pages,
            loading,
            failed,
            nothing,
            scroller: list,
            rows: RefCell::new(Keyed::new(rows)),
            portraits: portraits.clone(),
            on_open,
            begun: Cell::default(),
        };
        this.retries(&again);
        this
    }

    fn retries(&self, again: &gtk::Button) {
        let popover = self.popover.downgrade();
        let changed = self.results.retrier();
        again.connect_clicked(move |_| {
            // The button goes away, and the focus is to stay in here.
            if let Some(popover) = popover.upgrade() {
                popover.grab_focus();
            }
            changed();
        });
    }

    fn draw(&self) {
        let page: &gtk::Widget = match self.results.listing() {
            Listing::Loading => self.loading.upcast_ref(),
            Listing::Failed => self.failed.upcast_ref(),
            Listing::Here(found) if found.is_empty() => self.nothing.upcast_ref(),
            Listing::Here(found) => {
                let models = found.iter().map(|found| (found.id.clone(), found));
                let make = |found: &Found| Row::new(&self.portraits, found, &self.on_open);
                self.rows.borrow_mut().show(models, make);
                self.scroller.upcast_ref()
            }
        };
        self.pages.set_visible_child(page);
        self.begin();
    }

    /// Gives the first thing in here the focus, once there is one.
    fn begin(&self) {
        if !self.begun.get() {
            self.begun.set(popover::begin(&self.popover));
        }
    }
}

/// One message, as one thing to press.
pub struct Row {
    root: gtk::Button,
    context: gtk::Label,
    avatar: Avatar,
    name: gtk::Label,
    time: gtk::Label,
    text: Prose,
    shown: RefCell<Option<Found>>,
}

impl Row {
    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    pub fn is_focus(&self) -> bool {
        self.root.is_focus()
    }

    pub fn new(portraits: &Portraits, found: &Found, on_open: &OnOpen) -> Self {
        let context = line("found-context");
        let avatar = Avatar::new(portraits, 32);
        avatar.root.set_valign(gtk::Align::Start);
        let author = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .xalign(0.0)
            .build();
        let time = gtk::Label::builder().css_classes(["found-time"]).build();
        let head = row(&[author.upcast_ref(), time.upcast_ref()]);
        let text = Prose::new(true, |_, _| {});
        text.cut_after(LINES);
        text.add_css_class("found-body");
        // Nothing in it does anything by itself.
        text.set_can_target(false);
        let main = column("found-main");
        main.set_hexpand(true);
        main.append(&head);
        main.append(&text);
        let inside = column("found-inside");
        inside.append(&context);
        inside.append(&row(&[avatar.root.upcast_ref(), main.upcast_ref()]));
        let root = gtk::Button::builder()
            .css_classes(["found-message"])
            .child(&inside)
            .build();
        let (on_open, found) = (Rc::clone(on_open), found.clone());
        root.connect_clicked(move |_| on_open(&found.chat, found.place.as_ref(), &found.id));
        Self {
            root,
            context,
            avatar,
            name: author,
            time,
            text,
            shown: RefCell::default(),
        }
    }
}

impl Drawn<Found> for Row {
    fn root(&self) -> gtk::Widget {
        self.widget()
    }

    fn draw(&self, found: &Found) {
        if self.shown.borrow().as_ref() == Some(found) {
            return;
        }
        self.shown.replace(Some(found.clone()));
        self.context.set_visible(found.context.is_some());
        self.context
            .set_text(found.context.as_deref().unwrap_or_default());
        self.avatar.root.set_visible(found.face.is_some());
        if let Some(face) = &found.face {
            self.avatar.draw(face);
        }
        self.name.set_text(&found.name);
        self.name
            .set_css_classes(&["found-name", &color_class(&found.color)]);
        self.time.set_text(&found.time);
        self.text
            .show(&found.body.pieces, &BTreeSet::new(), Vec::new());
        name(&self.root, &found.label());
    }
}
