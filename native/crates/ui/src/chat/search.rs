//! The search in the open chat, beside its messages.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::stores::conversations::Conversations;
use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::{Found, Portraits, Search, Searched};

use super::found::{OnOpen, Row, centred, column, coming};
use crate::boxed;
use crate::context::Context;
use crate::controls::search_field;
use crate::icon::{Icon, Shape};
use crate::keyed::Keyed;
use crate::parts::{holds_focus, icon_button, name};
use crate::style::Mark;

/// What has the place beside the messages. With nothing in it a group shows its members there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Nothing,
    Search,
    Gallery,
}

impl Side {
    /// `other`, or nothing if that is there already.
    pub fn or_nothing(self, other: Self) -> Self {
        if self == other { Self::Nothing } else { other }
    }
}

/// Where the search is, while it is open.
pub struct Slot {
    pub root: gtk::Box,
    _inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    context: Context,
    root: gtk::Box,
    open: RefCell<Option<Open>>,
    /// What was searched for in a chat when a message was picked there, for when it goes on.
    kept: RefCell<Option<(ConversationId, glib::GString)>>,
    /// The keyboard goes to the messages when it closes.
    picked: Cell<bool>,
}

struct Open {
    panel: Rc<Panel>,
    window: gtk::Window,
    keys: gtk::EventControllerKey,
    follows: Option<glib::SignalHandlerId>,
}

impl Slot {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder().hexpand(false).visible(false).build();
        let inner = Rc::new(Inner {
            context: context.clone(),
            root: root.clone(),
            open: RefCell::default(),
            kept: RefCell::default(),
            picked: Cell::default(),
        });
        let side = context.side.clone();
        // It belongs to the chat it was opened in.
        let selected = context.app.stores.ui.watch(
            |ui: &Ui| ui.selected().cloned(),
            move |_| {
                if *side.get() == Side::Search {
                    side.update(|side| *side = Side::Nothing);
                }
            },
        );
        let of = Rc::downgrade(&inner);
        let shown = context.side.watch(
            |side| *side == Side::Search,
            move |open| {
                if let Some(inner) = of.upgrade() {
                    if *open { inner.open() } else { inner.close() }
                }
            },
        );
        Self {
            root,
            _inner: inner,
            _watching: vec![selected, shown],
        }
    }
}

impl Inner {
    fn open(self: &Rc<Self>) {
        let chat = self.context.app.stores.ui.get().selected().cloned();
        let window = self.root.root().and_downcast::<gtk::Window>();
        let Some((chat, window)) = chat.zip(window) else {
            return;
        };
        // One was opened. The search goes on beside it, and Escape still ends it from there.
        let revealed = Rc::new(Cell::new(false));
        let on_open: OnOpen = {
            let (context, revealed) = (self.context.clone(), Rc::clone(&revealed));
            let of = Rc::downgrade(self);
            Rc::new(move |_, _, id| {
                // Over the chat it would hide what was picked.
                if let Some(this) = of.upgrade()
                    && context.layout.get().narrow
                {
                    this.picked.set(true);
                    context.side.update(|side| *side = Side::Nothing);
                }
                if let Some(rows) = context.chat.rows() {
                    rows.reveal(id);
                    revealed.set(true);
                }
            })
        };
        let panel = Panel::new(&self.context, &chat, on_open);
        self.root.append(&panel.root);
        self.root.set_visible(true);
        if let Some((_, query)) = self.kept.take().filter(|(of, _)| *of == chat) {
            panel.field.set_text(&query);
        }
        panel.field.grab_focus();

        let context = self.context.clone();
        let goes_on = Rc::clone(&revealed);
        let follows = window.connect_focus_widget_notify(move |window| {
            let is_somewhere = gtk::prelude::GtkWindowExt::focus(window).is_some();
            let in_messages = context.chat.rows().is_some_and(|rows| rows.has_focus());
            if is_somewhere && !in_messages {
                goes_on.set(false);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let context = self.context.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let ends = key == gdk::Key::Escape
                && revealed.get()
                && context.chat.rows().is_some_and(|rows| rows.has_focus());
            if ends {
                end(&context);
            }
            ends.into()
        });
        window.add_controller(keys.clone());
        self.open.replace(Some(Open {
            panel,
            window,
            keys,
            follows: Some(follows),
        }));
    }

    fn close(&self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        if let Some(follows) = open.follows.take() {
            open.window.disconnect(follows);
        }
        self.context.behind_side.let_in();
        if self.picked.replace(false) {
            let chat = open.panel.chat.clone();
            self.kept.replace(Some((chat, open.panel.field.text())));
            if let Some(rows) = self.context.chat.rows() {
                rows.focus_list();
            }
        } else if holds_focus(&open.panel.root) {
            self.context.go_on_writing();
        }
        self.root.set_visible(false);
        self.root.remove(&open.panel.root);
        // Not while one of its keys or buttons is still being pressed.
        glib::idle_add_local_once(move || {
            open.window.remove_controller(&open.keys);
            drop(open);
        });
    }
}

/// Closes the search, and has the user go on writing.
fn end(context: &Context) {
    context.side.update(|side| *side = Side::Nothing);
    context.go_on_writing();
}

struct Panel {
    root: gtk::Box,
    chat: ConversationId,
    search: Search,
    field: gtk::Text,
    pages: gtk::Stack,
    idle: gtk::Label,
    searching: gtk::Box,
    nothing: gtk::Box,
    nothing_says: gtk::Label,
    here: gtk::ScrolledWindow,
    count: gtk::Label,
    list: gtk::Box,
    rows: RefCell<Keyed<MessageId, Row>>,
    portraits: Portraits,
    on_open: OnOpen,
    watching: RefCell<Vec<Subscription>>,
}

impl Panel {
    fn new(context: &Context, chat: &ConversationId, on_open: OnOpen) -> Rc<Self> {
        let (line, field) = search_field("Search messages", "");
        line.remove_css_class("small");
        let close = icon_button(Shape::X, "Close search (Esc)", "");
        let with = context.clone();
        close.connect_clicked(move |_| end(&with));
        let head = gtk::Box::builder()
            .css_classes(["chat-search-head"])
            .build();
        head.append(&line);
        head.append(&close);

        let importing = says(
            "Still importing your phone's message history — results may be incomplete until it \
             finishes.",
            "chat-search-importing",
        );
        let idle = says(
            "Find messages in this conversation. Every word you type must appear in the message.",
            "chat-search-idle",
        );
        idle.set_valign(gtk::Align::Start);
        let searching = coming("chat-searching");
        let nothing = column("chat-search-nothing");
        let glass = Icon::new(Shape::SearchX, 32);
        glass.set_halign(gtk::Align::Center);
        nothing.append(&glass);
        let nothing_says = centred("", "chat-search-none");
        // A link is one long word.
        nothing_says.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        nothing.append(&nothing_says);
        nothing.append(&centred(
            "Only history stored on this device is searched.",
            "chat-search-where",
        ));

        let count = says("", "chat-search-count");
        count.set_accessible_role(gtk::AccessibleRole::Status);
        let list = column("chat-search-list");
        list.set_accessible_role(gtk::AccessibleRole::List);
        name(&list, "Results");
        let inside = column("chat-search-found");
        inside.append(&count);
        inside.append(&list);
        let here = gtk::ScrolledWindow::builder()
            .child(&inside)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let pages = gtk::Stack::builder().vexpand(true).build();
        let all: [&gtk::Widget; 4] = [
            idle.upcast_ref(),
            searching.upcast_ref(),
            nothing.upcast_ref(),
            here.upcast_ref(),
        ];
        for page in all {
            pages.add_child(page);
        }
        let root = column("chat-search");
        root.set_accessible_role(gtk::AccessibleRole::Region);
        root.hook("search-panel");
        root.append(&boxed::title("search"));
        root.append(&head);
        root.append(&importing);
        root.append(&pages);

        let this = Rc::new(Self {
            root,
            chat: chat.clone(),
            search: Search::new(&context.app, &context.dates, chat),
            field,
            pages,
            idle,
            searching,
            nothing,
            nothing_says,
            here,
            count,
            rows: RefCell::new(Keyed::new(list.clone())),
            list,
            portraits: context.portraits.clone(),
            on_open,
            watching: RefCell::default(),
        });
        this.listen(context, chat, &importing);
        this.draw();
        this
    }

    fn listen(self: &Rc<Self>, context: &Context, chat: &ConversationId, importing: &gtk::Label) {
        let stores = &context.app.stores;
        let of = Rc::downgrade(self);
        let changed = self.search.changed().subscribe(move |()| {
            if let Some(this) = of.upgrade() {
                this.draw();
            }
        });
        let importing = importing.clone();
        let import = stores.session.watch(
            |session: &Session| matches!(session.history_import, HistoryImport::Importing { .. }),
            move |now| importing.set_visible(*now),
        );
        let (of, chat) = (Rc::downgrade(self), chat.clone());
        let title = stores.conversations.watch(
            move |all: &Conversations| {
                let chat = all.get(&chat)?;
                Some((chat.kind == ConversationKind::Group, chat.title.clone()))
            },
            move |title| {
                if let (Some(this), Some((is_group, title))) = (of.upgrade(), title) {
                    let sign = if *is_group { '#' } else { '@' };
                    let example = format!("Search {sign}{title}");
                    this.field.set_placeholder_text(Some(&example));
                    name(&this.root, &format!("Search {title}"));
                }
            },
        );
        self.watching.replace(vec![changed, import, title]);

        let of = Rc::downgrade(self);
        self.field.connect_text_notify(move |field| {
            if let Some(this) = of.upgrade() {
                this.search.set_query(&field.text());
            }
        });
        // Enter opens the newest one.
        let of = Rc::downgrade(self);
        self.field.connect_activate(move |_| {
            let Some(this) = of.upgrade() else { return };
            let best = this.search.best();
            let root = best.and_then(|best| this.row(&best));
            if let Some(root) = root.and_downcast::<gtk::Button>() {
                root.emit_clicked();
            }
        });
        // From anywhere in it, also with something typed, which Escape would clear first.
        let escape = gtk::EventControllerKey::new();
        escape.set_propagation_phase(gtk::PropagationPhase::Capture);
        let with = context.clone();
        escape.connect_key_pressed(move |_, key, _, _| {
            let ends = key == gdk::Key::Escape;
            if ends {
                end(&with);
            }
            ends.into()
        });
        self.root.add_controller(escape);
        let arrows = gtk::EventControllerKey::new();
        let of = Rc::downgrade(self);
        arrows.connect_key_pressed(move |_, key, _, _| {
            let down = match key {
                gdk::Key::Down | gdk::Key::KP_Down => true,
                gdk::Key::Up | gdk::Key::KP_Up => false,
                _ => return glib::Propagation::Proceed,
            };
            of.upgrade().is_some_and(|this| this.step(down)).into()
        });
        self.root.add_controller(arrows);
    }

    /// From the field into what was found, along it, and back.
    fn step(&self, down: bool) -> bool {
        let to = {
            let rows = self.rows.borrow();
            let rows = rows.shown();
            if rows.is_empty()
                || self.pages.visible_child().as_ref() != Some(self.here.upcast_ref())
            {
                return false;
            }
            let at = rows.iter().position(|(_, row)| row.is_focus());
            let to = match at {
                None if down => Some(0),
                Some(at) if down => Some((at + 1).min(rows.len() - 1)),
                Some(at) => at.checked_sub(1),
                None => None,
            };
            to.map(|to| rows[to].1.widget())
        };
        match to {
            Some(row) => drop(row.grab_focus()),
            None => self.focus_field(),
        }
        true
    }

    fn focus_field(&self) {
        // What is typed is gone on with, not typed over.
        self.field.grab_focus_without_selecting();
    }

    fn row(&self, id: &MessageId) -> Option<gtk::Widget> {
        let rows = self.rows.borrow();
        let row = rows.shown().iter().find(|(own, _)| own == id);
        row.map(|(_, row)| row.widget())
    }

    fn draw(&self) {
        let before: Vec<MessageId> = {
            let rows = self.rows.borrow();
            rows.shown().iter().map(|(id, _)| id.clone()).collect()
        };
        let focused = {
            let rows = self.rows.borrow();
            rows.shown().iter().position(|(_, row)| row.is_focus())
        };
        let (page, found): (&gtk::Widget, Vec<Found>) = match self.search.shown() {
            Searched::Idle => (self.idle.upcast_ref(), Vec::new()),
            Searched::Searching => (self.searching.upcast_ref(), Vec::new()),
            Searched::Nothing(query) => {
                let says = format!("No messages match “{query}”.");
                self.nothing_says.set_text(&says);
                (self.nothing.upcast_ref(), Vec::new())
            }
            Searched::Here {
                found,
                count,
                current,
            } => {
                self.count.set_text(&count);
                self.list
                    .update_state(&[gtk::accessible::State::Busy(!current)]);
                (self.here.upcast_ref(), found)
            }
        };
        let is_there = |id: &MessageId| found.iter().any(|found| found.id == *id);
        // What had the focus is gone: the next one gets it, else the one before, else the field.
        let gone = focused.filter(|at| !is_there(&before[*at]));
        let heir = gone.map(|at| {
            let (earlier, later) = before.split_at(at);
            let mut around = later.iter().chain(earlier.iter().rev());
            around.find(|id| is_there(id)).cloned()
        });
        let models = found.iter().map(|found| (found.id.clone(), found));
        let make = |found: &Found| Row::new(&self.portraits, found, &self.on_open);
        self.rows.borrow_mut().show(models, make);
        self.pages.set_visible_child(page);
        if let Some(heir) = heir {
            match heir.and_then(|heir| self.row(&heir)) {
                Some(row) => drop(row.grab_focus()),
                None => self.focus_field(),
            }
        }
    }
}

/// A paragraph as wide as the panel.
pub fn says(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .max_width_chars(1)
        .hexpand(true)
        .build()
}
