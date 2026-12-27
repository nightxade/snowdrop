//! The top of the chat: which one it is, what it is about, and what opens from there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::{core_ids as ids, navigation_ids as navigation};
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::ConversationId;
use snowdrop_view::{Header as Shown, Timer, What, ask_for_trust};

use super::{Side, about, found};
use crate::avatar::Avatar;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, line, name, set_expanded};
use crate::sidebar::with_keys;
use crate::style::Mark;

pub struct Header {
    pub root: gtk::Box,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

type Open = (ConversationId, Shown);

struct Inner {
    context: Context,
    title: gtk::Button,
    avatar: Avatar,
    hash: Icon,
    title_text: gtk::Label,
    verified: gtk::Box,
    divider: gtk::Box,
    topic: gtk::Button,
    topic_text: gtk::Label,
    timer: gtk::Box,
    timer_text: gtk::Label,
    pins: gtk::Button,
    members: gtk::Button,
    gallery: gtk::Button,
    search: gtk::Button,
    actions: gtk::Box,
    root: gtk::Box,
    shown: RefCell<Option<Open>>,
    topic_open: Cell<bool>,
    due: Cell<bool>,
}

/// The sign beside the name of someone whose safety number the user compared.
pub fn verified_badge() -> gtk::Box {
    let badge = gtk::Box::builder()
        .css_classes(["verified"])
        .accessible_role(gtk::AccessibleRole::Img)
        .tooltip_text("Verified")
        .focusable(true)
        .valign(gtk::Align::Center)
        .build();
    name(&badge, "Verified");
    badge.append(&Icon::new(Shape::BadgeCheck, 16));
    badge
}

/// How long messages stay.
fn timer_chip() -> (gtk::Box, gtk::Label) {
    let text = gtk::Label::new(None);
    let chip = gtk::Box::builder()
        .css_classes(["timer-chip"])
        .accessible_role(gtk::AccessibleRole::Img)
        .focusable(true)
        .valign(gtk::Align::Center)
        .build();
    chip.append(&Icon::new(Shape::Timer, 16));
    chip.append(&text);
    (chip, text)
}

impl Header {
    pub fn gallery(&self) -> &gtk::Button {
        &self.inner.gallery
    }

    /// The button that shows the members and hides them.
    pub fn members(&self) -> &gtk::Button {
        &self.inner.members
    }

    pub fn new(context: &Context) -> Self {
        let inner = Rc::new(Inner::new(context));
        inner.listen();
        inner.show(None, None);
        let stores = &context.app.stores;
        // One look for however much changed at once.
        let soon = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.draw_soon();
                }
            }
        };
        let now = Rc::downgrade(&inner);
        let selected = stores.ui.watch(
            |ui: &Ui| ui.selected().cloned(),
            move |_| {
                if let Some(inner) = now.upgrade() {
                    inner.draw();
                }
            },
        );
        let members = inner.members.clone();
        let with = context.clone();
        let list = stores.ui.watch(Ui::member_list_open, move |open| {
            let label = if *open {
                "Hide member list"
            } else {
                "Show member list"
            };
            name(&members, label);
            let tooltip = with_keys(&with, label, ids::TOGGLE_MEMBER_LIST);
            members.set_tooltip_text(Some(&tooltip));
            members.mark("active", *open);
        });
        let gallery = inner.gallery.clone();
        let with = context.clone();
        let media = context.side.watch(
            |side| *side == Side::Gallery,
            move |open| {
                let label = if *open {
                    "Hide media, files & links"
                } else {
                    "Media, files & links"
                };
                name(&gallery, label);
                let tooltip = with_keys(&with, label, navigation::TOGGLE_GALLERY);
                gallery.set_tooltip_text(Some(&tooltip));
                gallery.mark("active", *open);
            },
        );
        let search = inner.search.clone();
        let with = context.clone();
        let side = context.side.watch(
            |side| *side == Side::Search,
            move |open| {
                let label = if *open {
                    "Close search"
                } else {
                    "Search this conversation"
                };
                name(&search, label);
                let tooltip = with_keys(&with, label, ids::SEARCH_CONVERSATION);
                search.set_tooltip_text(Some(&tooltip));
                search.mark("active", *open);
            },
        );
        let watching = vec![
            selected,
            list,
            media,
            side,
            stores.conversations.subscribe(soon()),
            stores.contacts.subscribe(soon()),
            stores.identities.subscribe(soon()),
            stores.session.subscribe(soon()),
        ];
        Self {
            root: inner.root.clone(),
            inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn new(context: &Context) -> Self {
        let avatar = Avatar::new(&context.portraits, 24);
        let hash = Icon::new(Shape::Hash, 20);
        let title_text = gtk::Label::builder()
            .css_classes(["chat-title-text"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            // A long name leaves room for the topic.
            .max_width_chars(40)
            .xalign(0.0)
            .build();
        let inside = crate::parts::row(&[
            avatar.root.upcast_ref(),
            hash.upcast_ref(),
            title_text.upcast_ref(),
        ]);
        let title = gtk::Button::builder()
            .css_classes(["chat-title"])
            .child(&inside)
            .valign(gtk::Align::Center)
            .build();
        let verified = verified_badge();
        let divider = gtk::Box::builder()
            .css_classes(["header-divider"])
            .valign(gtk::Align::Center)
            .build();
        let topic_text = line("topic-text");
        let topic = gtk::Button::builder()
            .css_classes(["topic"])
            .child(&topic_text)
            .hexpand(true)
            .build();
        let chat = gtk::Box::builder()
            .css_classes(["chat-heading"])
            .hexpand(true)
            .build();
        for part in [
            title.upcast_ref::<gtk::Widget>(),
            verified.upcast_ref(),
            divider.upcast_ref(),
            topic.upcast_ref(),
        ] {
            chat.append(part);
        }

        let (timer, timer_text) = timer_chip();
        let pins = icon_button(Shape::Pin, "Pinned messages", "");
        pins.hook("pins");
        let mentions = icon_button(Shape::Inbox, "Mentions", "");
        mentions.hook("mentions");
        opens(&mentions, context, |_| Some(What::Mentions));
        let members = icon_button(Shape::Users, "", "");
        members.hook("member-toggle");
        let with = context.clone();
        members.connect_clicked(move |_| with.execute(ids::TOGGLE_MEMBER_LIST));
        let gallery = icon_button(Shape::Images, "", "");
        gallery.hook("gallery-toggle");
        let with = context.clone();
        gallery.connect_clicked(move |_| with.execute(navigation::TOGGLE_GALLERY));
        let search = icon_button(Shape::Search, "", "");
        search.hook("search-toggle");
        let with = context.clone();
        search.connect_clicked(move |_| with.execute(ids::SEARCH_CONVERSATION));
        let actions = gtk::Box::builder()
            .css_classes(["header-actions"])
            .halign(gtk::Align::End)
            .build();
        for part in [
            timer.upcast_ref::<gtk::Widget>(),
            pins.upcast_ref(),
            members.upcast_ref(),
            gallery.upcast_ref(),
            search.upcast_ref(),
            mentions.upcast_ref(),
        ] {
            actions.append(part);
        }
        let root = gtk::Box::builder().css_classes(["chat-header"]).build();
        root.hook("chat-header");
        root.append(&chat);
        root.append(&actions);
        Self {
            context: context.clone(),
            title,
            avatar,
            hash,
            title_text,
            verified,
            divider,
            topic,
            topic_text,
            timer,
            timer_text,
            pins,
            members,
            gallery,
            search,
            actions,
            root,
            shown: RefCell::default(),
            topic_open: Cell::default(),
            due: Cell::default(),
        }
    }

    fn listen(self: &Rc<Self>) {
        let of = Rc::downgrade(self);
        self.topic.connect_clicked(move |_| {
            if let Some(this) = of.upgrade() {
                this.topic_open.set(!this.topic_open.get());
                this.draw_topic();
            }
        });
        let context = self.context.clone();
        self.title.connect_clicked(move |title| {
            let chat = context.app.stores.ui.get().selected().cloned();
            if let Some(chat) = chat {
                about::open(&context, &chat, title);
            }
        });
        opens(&self.pins, &self.context, |context| {
            let ui = context.app.stores.ui.get();
            ui.selected().cloned().map(What::Pinned)
        });
    }

    fn draw_soon(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let of = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = of.upgrade() {
                this.due.set(false);
                this.draw();
            }
        });
    }

    fn draw(&self) {
        let app = &self.context.app;
        let chat = app.stores.ui.get().selected().cloned();
        let now = chat.and_then(|chat| Shown::of(app, &chat).map(|shown| (chat, shown)));
        let before = self.shown.replace(now.clone());
        if before == now {
            return;
        }
        self.show(before, now);
    }

    fn show(&self, before: Option<Open>, now: Option<Open>) {
        self.root.set_visible(now.is_some());
        let Some((chat, shown)) = now else { return };
        if before.is_none_or(|(before, _)| before != chat) {
            self.topic_open.set(false);
            ask_for_trust(&self.context.app, &chat);
        }
        self.title_text.set_text(&shown.title);
        name(&self.title, &shown.title);
        self.avatar.root.set_visible(shown.face.is_some());
        self.hash.set_visible(shown.face.is_none());
        if let Some(face) = &shown.face {
            self.avatar.draw(face);
        }
        self.verified.set_visible(shown.verified);
        self.pins.set_visible(shown.has_pins);
        // A person has a face, a group has members.
        self.members.set_visible(shown.face.is_none());
        self.timer.set_visible(shown.timer.is_some());
        if let Some(Timer { short, label }) = &shown.timer {
            self.timer_text.set_text(short);
            self.timer.set_tooltip_text(Some(label));
            name(&self.timer, label);
        }
        self.draw_topic();
    }

    fn draw_topic(&self) {
        let shown = self.shown.borrow();
        let topic = shown.as_ref().and_then(|(_, shown)| shown.topic.as_ref());
        self.divider.set_visible(topic.is_some());
        self.topic.set_visible(topic.is_some());
        let is_open = self.topic_open.get() && topic.is_some();
        self.root.mark("expanded", is_open);
        set_expanded(&self.topic, is_open);
        // The rest stays on the first line.
        let place = if is_open {
            gtk::Align::Start
        } else {
            gtk::Align::Center
        };
        for part in [
            self.title.upcast_ref::<gtk::Widget>(),
            self.verified.upcast_ref(),
            self.divider.upcast_ref(),
            self.actions.upcast_ref(),
        ] {
            part.set_valign(place);
        }
        let Some(topic) = topic else { return };
        self.topic_text.set_text(topic);
        self.topic_text.set_wrap(is_open);
        self.topic_text.set_ellipsize(if is_open {
            gtk::pango::EllipsizeMode::None
        } else {
            gtk::pango::EllipsizeMode::End
        });
        if is_open {
            name(&self.topic, "Collapse topic");
        } else {
            name(&self.topic, &format!("Topic: {topic}"));
        }
    }
}

/// Makes `button` open a list of messages.
fn opens(
    button: &gtk::Button,
    context: &Context,
    what: impl Fn(&Context) -> Option<What> + 'static,
) {
    let context = context.clone();
    button.connect_clicked(move |button| {
        if let Some(what) = what(&context) {
            found::open(&context, what, button);
        }
    });
}
