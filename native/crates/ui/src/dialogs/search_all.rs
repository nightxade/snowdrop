//! The search over all chats: opens a chat found by its name, or a message where it is.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_core::stores::ui::Place;
use snowdrop_view::switcher::{Hit, What};
use snowdrop_view::{Everywhere, FoundMessage, SearchAll as Search};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::navigation;
use crate::palette::{About, Item, Line, Message, Nothing, Palette, Picture, hint};

const IMPORTING: &str = "Still importing your phone's message history. Results may be incomplete \
                         until it finishes.";
const ABOUT: &str = "Type to search every conversation. Every word you type must appear in the \
                     message.";

pub struct SearchAll {
    inner: Rc<Inner>,
    _watching: [Subscription; 2],
}

struct Inner {
    context: Context,
    frame: Frame,
    palette: Palette,
    search: Search,
    importing: gtk::Label,
    shown: RefCell<Everywhere>,
    /// What was said last to a screen reader.
    status: RefCell<String>,
    /// Something else is searched for.
    afresh: Cell<bool>,
}

fn key_of_chat(hit: &Hit) -> Option<String> {
    match &hit.what {
        What::Chat(chat) => Some(format!("chat:{}", chat.id)),
        _ => None,
    }
}

fn key_of_message(message: &FoundMessage) -> String {
    format!("message:{}", message.id)
}

impl SearchAll {
    pub fn new(context: &Context) -> Rc<Self> {
        let inner = Rc::new_cyclic(|this: &Weak<Inner>| {
            let with = this.clone();
            let search = move |typed: &str| {
                if let Some(this) = with.upgrade() {
                    this.search.set_query(typed);
                    this.afresh.set(true);
                    this.draw();
                }
            };
            let with = this.clone();
            let pick = move |key: &str| {
                if let Some(this) = with.upgrade() {
                    this.pick(key);
                }
            };
            let labels = [
                "Search all chats",
                "Search chats, people and messages",
                "Results",
            ];
            let palette = Palette::new(context, labels, search, pick);
            palette.lead_with(&[Icon::new(Shape::Search, 18).upcast_ref()]);
            let importing = gtk::Label::builder()
                .css_classes(["import-hint"])
                .label(IMPORTING)
                .accessible_role(gtk::AccessibleRole::Status)
                .xalign(0.0)
                .wrap(true)
                .build();
            palette.notices.append(&importing);

            let frame = Frame::of_list(Size::Huge);
            frame.say("Search all chats", None);
            frame.hide_header();
            frame.body.append(&palette.root);
            frame.show_footer(true);
            frame.footer.add_css_class("palette-footer");
            for hint in [
                hint(&["↑", "↓"], "move"),
                hint(&["Enter"], "open"),
                hint(&["Esc"], "close"),
            ] {
                frame.footer.append(&hint);
            }
            Inner {
                context: context.clone(),
                frame,
                palette,
                search: Search::new(&context.app, &context.overview, &context.dates),
                importing,
                shown: RefCell::default(),
                status: RefCell::default(),
                afresh: Cell::new(true),
            }
        });
        let draws = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.draw();
                }
            }
        };
        let (found, session) = (draws(), draws());
        let importing =
            |session: &Session| matches!(session.history_import, HistoryImport::Importing { .. });
        let stores = &context.app.stores;
        let watching = [
            inner.search.changed().subscribe(move |()| found()),
            stores.session.watch(importing, move |_| session()),
        ];
        Rc::new(Self {
            inner,
            _watching: watching,
        })
    }
}

impl Dialog for SearchAll {
    fn frame(&self) -> &Frame {
        &self.inner.frame
    }

    fn first(&self) -> gtk::Widget {
        self.inner.palette.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        self.inner.draw();
        true
    }
}

impl Inner {
    fn draw(&self) {
        self.importing.set_visible(self.search.is_importing());
        let shown = self.search.shown();
        let mut lines = Vec::new();
        for (heading, hits) in [("Groups", &shown.groups), ("People", &shown.people)] {
            let mut items = hits.iter().filter_map(|hit| self.chat(hit)).peekable();
            if items.peek().is_some() {
                lines.push(Line::Heading(heading.to_owned()));
            }
            lines.extend(items.map(Line::Item));
        }
        if !shown.messages.is_empty() {
            lines.push(Line::Heading("Messages".to_owned()));
        }
        lines.extend(shown.messages.iter().map(message));
        if shown.searching {
            let coming = if shown.messages.is_empty() { 2 } else { 1 };
            lines.extend((0..coming).map(|_| Line::Coming));
        }
        let query = self.search.query();
        let nothing = if query.is_empty() {
            Nothing::from(ABOUT.to_owned())
        } else {
            Nothing {
                icon: Some(Shape::SearchX),
                text: format!("No results for “{query}”."),
                more: Some("Only history stored on this device is searched."),
            }
        };
        if *self.status.borrow() != shown.status {
            shown.status.clone_into(&mut self.status.borrow_mut());
            let priority = gtk::AccessibleAnnouncementPriority::Medium;
            self.palette.text.announce(&shown.status, priority);
        }
        self.shown.replace(shown);
        self.palette.show(lines, &nothing, self.afresh.take());
    }

    fn chat(&self, hit: &Hit) -> Option<Item> {
        let What::Chat(chat) = &hit.what else {
            return None;
        };
        let archived = chat.archived.then(|| "Archived".to_owned());
        Some(Item {
            key: key_of_chat(hit)?,
            title: hit.title.clone(),
            marks: hit.marks.clone(),
            about: About {
                words: archived.into_iter().collect(),
                ..About::default()
            },
            picture: Picture::Face(self.context.overview.row(&chat.id)?.face),
            ticked: None,
        })
    }

    fn pick(&self, key: &str) {
        let context = &self.context;
        let (chat, message) = {
            let shown = self.shown.borrow();
            let mut chats = shown.groups.iter().chain(&shown.people);
            let chat = chats.find(|hit| key_of_chat(hit).as_deref() == Some(key));
            let mut messages = shown.messages.iter();
            let message = messages.find(|message| key_of_message(message) == key);
            (chat.cloned(), message.cloned())
        };
        if let Some(What::Chat(chat)) = chat.map(|chat| chat.what) {
            dismiss(context);
            let place = chat.space.map_or(Place::Home, |(id, _)| Place::Space(id));
            navigation::go_to_chat(context, place, &chat.id);
            context.picked();
        } else if let Some(message) = message {
            dismiss(context);
            navigation::go_to_message(context, Some(message.place), &message.chat, &message.id);
            context.picked();
        }
    }
}

fn message(message: &FoundMessage) -> Line {
    Line::Message(Message {
        key: key_of_message(message),
        face: message.face.clone(),
        author: message.author.clone(),
        context: message.context.clone(),
        time: message.time.clone(),
        excerpt: message.snippet.text.clone(),
        marks: message.snippet.marks.clone(),
    })
}
