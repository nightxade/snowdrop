//! Whom to write to.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::{Modal, Place};
use snowdrop_domain::ConversationId;
use snowdrop_view::new_message::{NewMessage as View, Whom};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::navigation;
use crate::palette::{About, Item, Line, Nothing, Palette, Picture, hint};
use crate::style::Mark;

const GROUP: &str = "group";
const STRANGER: &str = "stranger";
const PERSON: &str = "person:";

pub struct NewMessage {
    inner: Rc<Inner>,
    _watching: [Subscription; 2],
}

struct Inner {
    context: Context,
    frame: Frame,
    palette: Palette,
    view: View,
    busy: Notice,
    failure: Notice,
    /// Someone else is searched for.
    afresh: Cell<bool>,
}

/// What is said above the list.
struct Notice {
    root: gtk::Box,
    text: gtk::Label,
}

impl Notice {
    fn new(icon: Option<Shape>, role: gtk::AccessibleRole) -> Self {
        let text = gtk::Label::builder()
            .accessible_role(role)
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .max_width_chars(1)
            .build();
        let root = gtk::Box::builder()
            .css_classes(["palette-notice"])
            .visible(false)
            .build();
        if let Some(icon) = icon {
            let icon = Icon::new(icon, 16);
            icon.mark("spinning", true);
            root.append(&icon);
        }
        root.append(&text);
        Self { root, text }
    }

    fn say(&self, words: Option<&str>, priority: gtk::AccessibleAnnouncementPriority) {
        let words = words.unwrap_or_default();
        self.root.set_visible(!words.is_empty());
        if self.text.text() != words {
            self.text.set_text(words);
            if !words.is_empty() {
                self.text.announce(words, priority);
            }
        }
    }
}

impl NewMessage {
    pub fn new(context: &Context) -> Rc<Self> {
        let inner = Rc::new_cyclic(|this: &Weak<Inner>| {
            let with = this.clone();
            let search = move |typed: &str| {
                if let Some(this) = with.upgrade() {
                    this.afresh.set(true);
                    this.view.set_query(typed);
                }
            };
            let with = this.clone();
            let pick = move |key: &str| {
                if let Some(this) = with.upgrade() {
                    this.pick(key);
                }
            };
            let labels = [
                "Name, username or number",
                "Name, username, or number",
                "People",
            ];
            let palette = Palette::new(context, labels, search, pick);
            let busy = Notice::new(Some(Shape::Loader), gtk::AccessibleRole::Status);
            let failure = Notice::new(None, gtk::AccessibleRole::Alert);
            failure.root.mark("error", true);
            palette.notices.append(&busy.root);
            palette.notices.append(&failure.root);

            let view = View::new(&context.app, &context.order);
            let frame = Frame::of_list(Size::Large);
            let about = if view.can_look_up() {
                "Choose a contact, or enter a phone number or a username like name.123 to find \
                 someone new."
            } else {
                "Choose a contact."
            };
            frame.say("New message", Some(about));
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
                view,
                busy,
                failure,
                afresh: Cell::new(true),
            }
        });
        let of = Rc::downgrade(&inner);
        let changed = inner.view.changed().subscribe(move |()| {
            if let Some(inner) = of.upgrade() {
                inner.draw();
            }
        });
        let of = Rc::downgrade(&inner);
        let found = inner.view.found().subscribe(move |chat| {
            if let Some(inner) = of.upgrade() {
                inner.go_to(chat);
            }
        });
        inner.draw();
        Rc::new(Self {
            inner,
            _watching: [changed, found],
        })
    }
}

impl Dialog for NewMessage {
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

/// A heading and one line below it.
fn alone(heading: &str, key: &str, title: String, icon: Shape, busy: bool) -> [Line; 2] {
    let item = Item {
        key: key.to_owned(),
        title,
        marks: Vec::new(),
        about: About {
            busy,
            ..About::default()
        },
        picture: Picture::Icon(icon),
        ticked: None,
    };
    [Line::Heading(heading.to_owned()), Line::Item(item)]
}

fn lines(shown: Whom) -> Vec<Line> {
    let mut lines = Vec::new();
    if shown.offers_group {
        let title = "New group".to_owned();
        lines.extend(alone("Group", GROUP, title, Shape::UsersRound, false));
    }
    if let Some(stranger) = shown.stranger {
        let (heading, icon) = if stranger.by_phone {
            ("Find by phone number", Shape::Phone)
        } else {
            ("Find by username", Shape::AtSign)
        };
        let is_busy = shown.busy.is_some();
        lines.extend(alone(heading, STRANGER, stranger.label, icon, is_busy));
    }
    if !shown.people.is_empty() {
        lines.push(Line::Heading("Contacts".to_owned()));
    }
    lines.extend(shown.people.into_iter().map(|person| {
        Line::Item(Item {
            key: format!("{PERSON}{}", person.id),
            title: person.name,
            marks: person.marks,
            about: person.number.map(About::from).unwrap_or_default(),
            picture: Picture::Face(person.face),
            ticked: None,
        })
    }));
    lines
}

impl Inner {
    fn draw(&self) {
        let shown = self.view.shown();
        let priority = gtk::AccessibleAnnouncementPriority::Medium;
        self.busy.say(shown.busy.as_deref(), priority);
        let priority = gtk::AccessibleAnnouncementPriority::High;
        self.failure.say(shown.failure.as_deref(), priority);
        let nothing = Nothing::from(shown.nothing.clone());
        self.palette
            .show(lines(shown), &nothing, self.afresh.take());
    }

    fn pick(&self, key: &str) {
        let app = &self.context.app;
        if let Some(who) = key.strip_prefix(PERSON) {
            if let Some(chat) = app.chat_with(&who.into()) {
                self.go_to(&chat);
            }
        } else if key == STRANGER {
            self.view.look_up();
        } else {
            app.stores.ui.update(|ui| ui.open_modal(Modal::NewGroup));
        }
    }

    /// To write: that is what the window was opened for.
    fn go_to(&self, chat: &ConversationId) {
        dismiss(&self.context);
        navigation::go_to_chat(&self.context, Place::Home, chat);
        self.context.go_on_writing();
        self.context.picked();
    }
}
