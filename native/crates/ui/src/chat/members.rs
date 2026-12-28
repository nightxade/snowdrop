//! The members of the open group, beside its messages.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{glib, pango};
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::Ui;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::{Member, MemberLine as Line, Members, Pending, Spot, after_gone, member_menu};

use super::Side;
use crate::avatar::Avatar;
use crate::boxed;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::menu::{self, Menu, shape_of};
use crate::parts::{color_class, holds_focus, icon_button, line, name, row};
use crate::popover::At;
use crate::profile;
use crate::roving::{Roving, make_item};
use crate::style::Mark;

/// Between a row and the card it opens, in px.
const BESIDE: i32 = 12;

/// How the rest of the window gets at the list.
#[derive(Clone, Default)]
pub struct Handle(Rc<RefCell<Weak<Inner>>>);

impl Handle {
    /// Shows the card of someone in the list.
    pub fn show_profile(&self, who: &ContactId) {
        let inner = self.0.borrow().upgrade();
        if let Some(inner) = inner {
            inner.show_profile(who);
        }
    }

    /// Where the focus goes once the request or invite of `who` was answered: to the one after it,
    /// or to them if they are a member now, or to the list. To be called before it is answered,
    /// and what it gives after.
    pub fn after_answering(&self, who: &ContactId) -> Option<Box<dyn FnOnce()>> {
        let inner = self.0.borrow().upgrade()?;
        let gone = Spot::Pending(who.clone());
        let after: Vec<Spot> = {
            let shown = inner.shown.borrow();
            let spots = shown.as_ref()?.1.spots();
            let at = spots.iter().position(|spot| *spot == gone)?;
            spots[at + 1..].to_vec()
        };
        let member = Spot::Member(who.clone());
        Some(Box::new(move || {
            inner.draw();
            let shown = inner.shown.borrow().as_ref().map(|(_, m)| m.spots());
            // Still there: the button that asked has the focus again.
            if shown.is_none_or(|spots| spots.contains(&gone)) {
                return;
            }
            let mut next = after.iter().chain([&member]);
            if !next.any(|spot| inner.focus(spot)) {
                inner.roving.focus_tab_stop();
            }
        }))
    }
}

pub struct Panel {
    pub root: gtk::Box,
    _inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    context: Context,
    root: gtk::Box,
    /// It gets the focus when the list closes with it.
    toggle: glib::WeakRef<gtk::Button>,
    add: gtk::Button,
    roving: Roving,
    people: RefCell<Keyed<Key, PersonLine>>,
    pending: RefCell<Keyed<Key, PendingLine>>,
    pending_box: gtk::Box,
    /// Only seen while the list is over the chat.
    head: gtk::Box,
    shown: RefCell<Option<(ConversationId, Members)>>,
    /// Whose card is open. It stays while they are in the group, wherever their row goes.
    card: RefCell<Option<(ContactId, glib::WeakRef<gtk::Popover>)>>,
    due: Cell<bool>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Heading(&'static str),
    Person(ContactId),
}

impl Panel {
    pub fn new(context: &Context, toggle: &gtk::Button) -> Self {
        let inner = Rc::new(Inner::new(context, toggle));
        let of = Rc::downgrade(&inner);
        inner.add.connect_clicked(move |_| {
            if let Some(inner) = of.upgrade() {
                inner.add_members();
            }
        });
        context.members.0.replace(Rc::downgrade(&inner));
        let soon = || {
            let of = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = of.upgrade() {
                    inner.draw_soon();
                }
            }
        };
        let stores = &context.app.stores;
        let of = Rc::downgrade(&inner);
        let (of_side, of) = (of.clone(), of);
        let place = |ui: &Ui| (ui.member_list_open(), ui.selected().cloned());
        let watching = vec![
            stores.ui.watch(place, move |_| {
                if let Some(inner) = of.upgrade() {
                    inner.draw();
                }
            }),
            context.side.subscribe(move || {
                if let Some(inner) = of_side.upgrade() {
                    inner.draw();
                }
            }),
            stores.conversations.subscribe(soon()),
            stores.contacts.subscribe(soon()),
            stores.session.subscribe(soon()),
        ];
        Self {
            root: inner.root.clone(),
            _inner: inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn new(context: &Context, toggle: &gtk::Button) -> Self {
        let add = button("", Variant::Secondary);
        add.add_css_class("small");
        add.add_css_class("add-members");
        let column = || gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (people, pending) = (column(), column());
        for list in [&people, &pending] {
            list.set_accessible_role(gtk::AccessibleRole::List);
        }
        name(&people, "Members");
        name(&pending, "Requests and invites");
        let roving = Roving::new(&people);
        let inside = column();
        inside.add_css_class("member-list");
        pending.add_css_class("members-pending");
        inside.append(&add);
        inside.append(&roving);
        inside.append(&pending);
        let label = row(&[
            Icon::new(Shape::UserPlus, 14).upcast_ref(),
            gtk::Label::new(Some("Add members")).upcast_ref(),
        ]);
        label.set_halign(gtk::Align::Center);
        add.set_child(Some(&label));
        name(&add, "Add members");
        let scroller = gtk::ScrolledWindow::builder()
            .child(&inside)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .build();
        let root = gtk::Box::builder()
            .css_classes(["members"])
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Region)
            // What is in it may grow, it does not.
            .hexpand(false)
            .visible(false)
            .build();
        root.hook("members");
        name(&root, "Members");
        let head = head(context);
        root.append(&boxed::title("members"));
        root.append(&head);
        root.append(&scroller);
        Self {
            context: context.clone(),
            root,
            toggle: toggle.downgrade(),
            add,
            roving,
            people: RefCell::new(Keyed::new(people)),
            pending: RefCell::new(Keyed::new(pending.clone())),
            pending_box: pending,
            head,
            shown: RefCell::default(),
            card: RefCell::default(),
            due: Cell::default(),
        }
    }
    fn add_members(&self) {
        let add = {
            let shown = self.shown.borrow();
            shown.as_ref().and_then(|(_, members)| members.add.clone())
        };
        if let Some(add) = add {
            self.context.choose(&add.choice);
        }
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

    fn draw(self: &Rc<Self>) {
        let app = &self.context.app;
        let chat = {
            let ui = app.stores.ui.get();
            let is_free = *self.context.side.get() == Side::Nothing;
            ui.selected()
                .filter(|_| is_free && ui.member_list_open())
                .cloned()
        };
        let order = &self.context.order;
        let now = chat.and_then(|chat| Members::of(app, &chat, order).map(|m| (chat, m)));
        if *self.shown.borrow() == now {
            return;
        }
        let Some((chat, members)) = &now else {
            self.hide();
            return;
        };
        let before = self.shown.replace(now.clone());
        // Another group: what was here says nothing about it.
        let before = before.filter(|(before, _)| before == chat);
        let left = self.focused();
        if before.is_none() {
            self.close_card();
            self.people.borrow_mut().show([], |_| unreachable!());
            self.pending.borrow_mut().show([], |_| unreachable!());
        }
        self.add.set_visible(members.add.is_some());
        let people: Vec<_> = members
            .people
            .iter()
            .map(|line| (key(line), line))
            .collect();
        self.people
            .borrow_mut()
            .show(people, |line| PersonLine::new(self, chat, line));
        let pending: Vec<_> = members
            .pending
            .iter()
            .map(|line| (key(line), line))
            .collect();
        self.pending
            .borrow_mut()
            .show(pending, |line| PendingLine::new(&self.context, line));
        self.pending_box.set_visible(!members.pending.is_empty());
        self.head.set_visible(self.context.layout.get().narrow);
        self.root.set_visible(true);

        let spots = members.spots();
        if let (Some(left), Some((_, before))) = (left, before)
            && !spots.contains(&left)
        {
            let next = after_gone(&before.spots(), &spots, &left);
            if !next.is_some_and(|next| self.focus(&next)) {
                self.roving.focus_tab_stop();
            }
        }
        self.keep_card(members);
    }

    fn hide(&self) {
        let had_focus = holds_focus(&self.root);
        self.shown.replace(None);
        self.close_card();
        self.context.behind_side.let_in();
        if had_focus {
            let toggle = self.toggle.upgrade();
            if !toggle.is_some_and(|toggle| toggle.is_visible() && toggle.grab_focus())
                && let Some(rows) = self.context.chat.rows()
            {
                rows.focus_list();
            }
        }
        self.root.set_visible(false);
    }

    // The focus

    fn focused(&self) -> Option<Spot> {
        let people = self.people.borrow();
        let member = people.shown().iter().find_map(|(key, line)| match key {
            Key::Person(who) if line.root.is_focus() => Some(Spot::Member(who.clone())),
            _ => None,
        });
        member.or_else(|| {
            let pending = self.pending.borrow();
            pending.shown().iter().find_map(|(key, line)| match key {
                Key::Person(who) if holds_focus(&line.root) => Some(Spot::Pending(who.clone())),
                _ => None,
            })
        })
    }

    fn focus(&self, spot: &Spot) -> bool {
        match spot {
            Spot::Member(who) => self.row(who).is_some_and(|row| row.grab_focus()),
            Spot::Pending(who) => {
                let pending = self.pending.borrow();
                let mut lines = pending.shown().iter();
                let line = lines.find(|(key, _)| *key == Key::Person(who.clone()));
                line.is_some_and(|(_, line)| {
                    // Asked again it would go to the button after.
                    holds_focus(&line.root) || line.root.child_focus(gtk::DirectionType::TabForward)
                })
            }
        }
    }

    fn row(&self, who: &ContactId) -> Option<gtk::Widget> {
        let people = self.people.borrow();
        let mut lines = people.shown().iter();
        let line = lines.find(|(key, _)| *key == Key::Person(who.clone()));
        line.map(|(_, line)| line.root.clone())
    }

    // The card

    fn show_profile(&self, who: &ContactId) {
        let chat = {
            let shown = self.shown.borrow();
            shown.as_ref().map(|(chat, _)| chat.clone())
        };
        let Some((chat, row)) = chat.zip(self.row(who)) else {
            return;
        };
        // It comes back here, also after a right click.
        row.grab_focus();
        let at = At::Before(BESIDE);
        let card = profile::open(&self.context, who, Some(&chat), &row, at, || {});
        self.card
            .replace(card.map(|card| (who.clone(), card.downgrade())));
    }

    fn keep_card(&self, members: &Members) {
        let is_gone = self.card.borrow().as_ref().is_some_and(|(who, _)| {
            let mut people = members.people.iter().filter_map(Line::row);
            !people.any(|member| member.id == *who)
        });
        if is_gone {
            self.close_card();
        }
    }

    fn close_card(&self) {
        let card = self.card.take();
        if let Some(card) = card.and_then(|(_, card)| card.upgrade()) {
            card.popdown();
        }
    }
}

trait Who {
    fn who(&self) -> &ContactId;
}

impl Who for Member {
    fn who(&self) -> &ContactId {
        &self.id
    }
}

impl Who for Pending {
    fn who(&self) -> &ContactId {
        &self.id
    }
}

fn key<T: Who>(line: &Line<T>) -> Key {
    match line {
        Line::Heading(title, _) => Key::Heading(title),
        Line::Row(row) => Key::Person(row.who().clone()),
    }
}

/// What it is, and how to close it.
fn head(context: &Context) -> gtk::Box {
    let title = line("members-title");
    title.set_text("Members");
    title.set_hexpand(true);
    let close = icon_button(Shape::X, "Close member list", "");
    let with = context.clone();
    close.connect_clicked(move |_| with.close_side());
    let head = gtk::Box::builder()
        .css_classes(["members-head"])
        .visible(false)
        .build();
    head.append(&title);
    head.append(&close);
    head
}

fn heading() -> gtk::Label {
    let heading = line("members-heading");
    heading.set_accessible_role(gtk::AccessibleRole::Heading);
    heading
}

/// Someone in the group, or what is over them.
struct PersonLine {
    root: gtk::Widget,
    draws: PersonParts,
}

enum PersonParts {
    Heading(gtk::Label),
    Member(MemberParts),
}

struct MemberParts {
    avatar: Avatar,
    name: gtk::Label,
    label: gtk::Label,
    emoji: gtk::Label,
}

impl PersonLine {
    fn new(list: &Rc<Inner>, chat: &ConversationId, line: &Line<Member>) -> Self {
        let Line::Row(member) = line else {
            let heading = heading();
            return Self {
                root: heading.clone().upcast(),
                draws: PersonParts::Heading(heading),
            };
        };
        let parts = MemberParts {
            avatar: Avatar::new(&list.context.portraits, 32),
            name: crate::parts::line("member-name"),
            label: gtk::Label::builder()
                .css_classes(["member-label"])
                .ellipsize(pango::EllipsizeMode::End)
                .max_width_chars(12)
                .valign(gtk::Align::Center)
                .build(),
            emoji: gtk::Label::builder().css_classes(["member-emoji"]).build(),
        };
        boxed::never(&parts.avatar.root);
        let button = gtk::Button::builder()
            .css_classes(["member"])
            .child(&row(&[
                parts.avatar.root.upcast_ref(),
                parts.name.upcast_ref(),
                parts.label.upcast_ref(),
                parts.emoji.upcast_ref(),
            ]))
            .build();
        button.hook("member-row");
        make_item(&button);
        let (of, who) = (Rc::downgrade(list), member.id.clone());
        button.connect_clicked(move |_| {
            if let Some(list) = of.upgrade() {
                list.show_profile(&who);
            }
        });
        let spoken = snowdrop_domain::text::strip_bidi_controls(&member.name);
        let label = format!("{spoken} options");
        let (chat, who) = (chat.clone(), member.id.clone());
        menu::on_right_click(&button, &list.context, move |context| {
            Menu::new(label.clone(), member_menu(&context.app, &chat, &who))
        });
        Self {
            root: button.upcast(),
            draws: PersonParts::Member(parts),
        }
    }
}

impl Drawn<Line<Member>> for PersonLine {
    fn root(&self) -> gtk::Widget {
        self.root.clone()
    }

    fn draw(&self, line: &Line<Member>) {
        match (&self.draws, line) {
            (PersonParts::Heading(label), Line::Heading(title, count)) => {
                label.set_text(&format!("{title} · {count}"));
            }
            (PersonParts::Member(parts), Line::Row(member)) => {
                parts.draw(member);
                name(&self.root, &member.says());
            }
            // They have different keys.
            _ => {}
        }
    }
}

impl MemberParts {
    fn draw(&self, member: &Member) {
        self.avatar.draw(&member.face);
        let color = color_class(&member.face.color);
        self.name.set_css_classes(&["member-name", &color]);
        let you = if member.is_self { " (you)" } else { "" };
        self.name.set_text(&format!("{}{you}", member.name));
        self.name.set_attributes(Some(&quiet(member.name.len())));
        for (label, says) in [
            (&self.label, &member.label),
            (&self.emoji, &member.about_emoji),
        ] {
            label.set_visible(says.is_some());
            label.set_text(says.as_deref().unwrap_or_default());
        }
        self.emoji.set_tooltip_text(member.about.as_deref());
    }
}

/// Makes what comes after the name step back.
fn quiet(from: usize) -> pango::AttrList {
    let from = u32::try_from(from).unwrap_or(u32::MAX);
    let list = pango::AttrList::new();
    let faint = pango::AttrInt::new_foreground_alpha(u16::MAX / 2);
    let regular = pango::AttrInt::new_weight(pango::Weight::Normal);
    for mut attribute in [pango::Attribute::from(faint), regular.into()] {
        attribute.set_start_index(from);
        list.insert(attribute);
    }
    list
}

/// Someone who may join, or what is over them.
struct PendingLine {
    root: gtk::Widget,
    draws: PendingParts,
}

enum PendingParts {
    Heading(gtk::Label),
    Pending(Box<PendingRow>),
}

struct PendingRow {
    context: Context,
    line: gtk::Box,
    avatar: Avatar,
    name: gtk::Label,
    answers: RefCell<Vec<gtk::Button>>,
    shown: RefCell<Option<Pending>>,
}

impl PendingLine {
    fn new(context: &Context, line: &Line<Pending>) -> Self {
        if let Line::Heading(..) = line {
            let heading = heading();
            return Self {
                root: heading.clone().upcast(),
                draws: PendingParts::Heading(heading),
            };
        }
        let avatar = Avatar::new(&context.portraits, 32);
        let called = crate::parts::line("pending-name");
        let line = row(&[avatar.root.upcast_ref(), called.upcast_ref()]);
        line.add_css_class("pending");
        line.set_accessible_role(gtk::AccessibleRole::ListItem);
        line.hook("pending-row");
        Self {
            root: line.clone().upcast(),
            draws: PendingParts::Pending(Box::new(PendingRow {
                context: context.clone(),
                line,
                avatar,
                name: called,
                answers: RefCell::default(),
                shown: RefCell::default(),
            })),
        }
    }
}

impl Drawn<Line<Pending>> for PendingLine {
    fn root(&self) -> gtk::Widget {
        self.root.clone()
    }

    fn draw(&self, now: &Line<Pending>) {
        match (&self.draws, now) {
            (PendingParts::Heading(label), Line::Heading(title, count)) => {
                label.set_text(&format!("{title} · {count}"));
            }
            (PendingParts::Pending(row), Line::Row(now)) => row.draw(now),
            // They have different keys.
            _ => {}
        }
    }
}

impl PendingRow {
    fn draw(&self, now: &Pending) {
        // A button with the focus stays.
        if self.shown.borrow().as_ref() == Some(now) {
            return;
        }
        self.avatar.draw(&now.face);
        self.name.set_text(&now.name);
        for before in self.answers.take() {
            self.line.remove(&before);
        }
        for item in &now.answers {
            let Some(glyph) = item.icon else { continue };
            let answer = icon_button(shape_of(glyph), &item.label, "small");
            let (with, choice) = (self.context.clone(), item.choice.clone());
            answer.connect_clicked(move |_| with.choose(&choice));
            self.line.append(&answer);
            self.answers.borrow_mut().push(answer);
        }
        self.shown.replace(Some(now.clone()));
    }
}
