//! A poll in a message. A vote shows at once.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::ui::{MessageDialog, Modal};
use snowdrop_domain::MessageId;
use snowdrop_view::{Answers, MessageRow, Poll, PollOption};

use super::Here;
use super::files::Settled;
use crate::controls::{Tick, Variant, button};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::name;
use crate::plan::{Plan, Planned};
use crate::style::Mark;

/// How wide it is, if there is room, in px of the design.
const WIDTH: u32 = 360;

pub struct PollCard {
    /// Nothing is made for the many messages without one.
    card: RefCell<Option<Rc<Card>>>,
    pub root: gtk::Box,
    here: Here,
    settled: Settled,
}

struct Card {
    here: Here,
    /// The message it is in.
    id: RefCell<MessageId>,
    root: gtk::Box,
    plan: Planned,
    question: gtk::Label,
    status: gtk::Label,
    options: RefCell<Keyed<(usize, bool), Choice>>,
    votes: gtk::Button,
    none: gtk::Label,
    shown: RefCell<Option<Poll>>,
}

/// One option, which can be ticked for as long as the poll is open to the user.
struct Choice {
    root: gtk::Widget,
    tick: Option<Tick>,
    voted: gtk::Box,
    text: gtk::Label,
    count: gtk::Label,
    share: gtk::ProgressBar,
}

struct Shown {
    at: usize,
    option: PollOption,
    answers: Answers,
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

/// What a sender wrote, whole.
fn words(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

impl PollCard {
    pub fn new(here: &Here, settled: Settled) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_visible(false);
        Self {
            card: RefCell::default(),
            root,
            here: here.clone(),
            settled,
        }
    }

    pub fn draw(&self, of: &MessageRow) {
        self.root.set_visible(of.poll.is_some());
        let Some(poll) = &of.poll else {
            if let Some(card) = self.card.take() {
                self.root.remove(&card.root);
            }
            return;
        };
        let mut card = self.card.borrow_mut();
        let card = card.get_or_insert_with(|| {
            let card = Card::new(&self.here, &of.id);
            self.root.append(&card.root);
            card
        });
        card.id.replace(of.id.clone());
        self.settled.around(&self.root, || card.draw(poll));
    }
}

impl Card {
    fn new(here: &Here, id: &MessageId) -> Rc<Self> {
        let (root, plan) = Planned::parent("poll-place");
        let inside = column("poll");
        inside.set_accessible_role(gtk::AccessibleRole::Group);
        inside.hook("poll");
        root.append(&inside);
        let question = words("poll-question");
        let status = words("poll-status");
        let list = column("poll-options");
        list.set_accessible_role(gtk::AccessibleRole::List);
        let votes = button("View votes", Variant::Secondary);
        votes.add_css_class("small");
        votes.set_focusable(false);
        let none = gtk::Label::builder()
            .css_classes(["poll-none"])
            .label("No votes")
            .build();
        let footer = gtk::Box::builder()
            .css_classes(["poll-footer"])
            .halign(gtk::Align::Center)
            .build();
        footer.append(&votes);
        footer.append(&none);
        inside.append(&question);
        inside.append(&status);
        inside.append(&list);
        inside.append(&footer);
        let this = Rc::new(Self {
            here: here.clone(),
            id: RefCell::new(id.clone()),
            root,
            plan,
            question,
            status,
            options: RefCell::new(Keyed::new(list)),
            votes,
            none,
            shown: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        this.votes.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                let modal = Modal::Message {
                    chat: this.here.chat.clone(),
                    message: this.id.borrow().clone(),
                    dialog: MessageDialog::PollVotes,
                };
                this.here.context.app.act(Action::Open(modal));
            }
        });
        this
    }

    fn draw(self: &Rc<Self>, now: &Poll) {
        self.plan
            .set_plan(Plan::Card(WIDTH), self.here.context.scale());
        self.question.set_text(&now.question);
        self.status.set_text(now.status);
        if let Some(inside) = self.root.first_child() {
            name(&inside, &format!("{}, {}", now.question, now.status));
        }
        self.votes.set_visible(now.has_votes);
        self.none.set_visible(!now.has_votes);
        let options = now.options.iter().enumerate();
        let options: Vec<_> = options
            .map(|(at, option)| Shown {
                at,
                option: option.clone(),
                answers: now.answers,
            })
            .collect();
        let is_closed = now.answers == Answers::Closed;
        let models = options.iter().map(|shown| ((shown.at, is_closed), shown));
        self.options
            .borrow_mut()
            .show(models, |shown| Choice::new(self, shown));
        self.shown.replace(Some(now.clone()));
    }

    fn choose(self: &Rc<Self>, option: usize, chosen: bool) {
        let Some(poll) = self.shown.borrow().clone() else {
            return;
        };
        // It shows what the app knows, not what was pressed.
        self.draw(&poll);
        if poll.answers == Answers::Open {
            let vote = OnMessage::Vote(poll.answer(option, chosen));
            let id = self.id.borrow().clone();
            let vote = Action::Message(self.here.chat.clone(), id, vote);
            self.here.context.app.act(vote);
        }
    }
}

impl Choice {
    fn new(card: &Rc<Card>, shown: &Shown) -> Self {
        let text = words("poll-text");
        let count = gtk::Label::builder().css_classes(["poll-count"]).build();
        let voted = gtk::Box::builder()
            .css_classes(["poll-voted"])
            // Its icon is in the middle of it, not of the line.
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        let check = Icon::new(Shape::Check, 12);
        check.set_hexpand(true);
        voted.append(&check);
        let counted = gtk::Box::builder()
            .css_classes(["poll-counted"])
            .valign(gtk::Align::Start)
            .build();
        counted.append(&voted);
        counted.append(&count);
        let line = gtk::Box::builder().css_classes(["poll-line"]).build();
        line.append(&text);
        line.append(&counted);
        let share = gtk::ProgressBar::builder()
            .css_classes(["poll-share"])
            // The name of the option says it.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let body = column("poll-option");
        body.set_hexpand(true);
        body.append(&line);
        body.append(&share);
        let tick = (shown.answers != Answers::Closed).then(|| {
            let (card, at) = (Rc::downgrade(card), shown.at);
            let tick = Tick::new("poll-choice", &[body.upcast_ref()], move |on| {
                if let Some(card) = card.upgrade() {
                    card.choose(at, on);
                }
            });
            tick.mark.set_valign(gtk::Align::Start);
            tick.root.set_focusable(false);
            tick
        });
        let root = tick.as_ref().map_or_else(
            || {
                body.set_accessible_role(gtk::AccessibleRole::ListItem);
                body.clone().upcast()
            },
            |tick| tick.root.clone().upcast(),
        );
        Self {
            root,
            tick,
            voted,
            text,
            count,
            share,
        }
    }
}

impl Drawn<Shown> for Choice {
    fn root(&self) -> gtk::Widget {
        self.root.clone()
    }

    fn draw(&self, now: &Shown) {
        let option = &now.option;
        self.text.set_text(&option.text);
        self.count.set_text(&option.votes.to_string());
        self.share.set_fraction(f64::from(option.share) / 100.0);
        let voted = option.chosen && self.tick.is_none();
        self.voted.set_visible(voted);
        if let Some(tick) = &self.tick {
            tick.set(option.chosen);
            let waits = now.answers == Answers::Soon;
            tick.root.mark("disabled", waits);
            tick.root.update_state(&[State::Disabled(waits)]);
        }
        let voted = if voted { "You voted. " } else { "" };
        let label = format!("{}, {voted}{}", option.text, option.stands());
        name(&self.root, &label);
    }
}
