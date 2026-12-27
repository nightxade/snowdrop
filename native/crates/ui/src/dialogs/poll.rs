//! Who chose what in a poll. Its author can end it here.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::{MessageDialog, Modal};
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::dialog::{PollVotes, Votes};

use super::details::{column, person, says};
use snowdrop_view::Portraits;

use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::name;

pub struct PollDetails {
    context: Context,
    chat: ConversationId,
    message: MessageId,
    frame: Frame,
    shown: RefCell<Option<PollVotes>>,
}

impl PollDetails {
    pub fn new(context: &Context, chat: &ConversationId, message: &MessageId) -> Option<Rc<Self>> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say("Poll details", None);
        frame.root.set_focusable(true);
        let end = button("End poll", Variant::Danger);
        frame.end_with(&[&end]);
        let this = Rc::new(Self {
            context: context.clone(),
            chat: chat.clone(),
            message: message.clone(),
            frame,
            shown: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        end.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                let ask = Modal::Message {
                    chat: this.chat.clone(),
                    message: this.message.clone(),
                    dialog: MessageDialog::EndPoll,
                };
                this.context.app.act(Action::Open(ask));
            }
        });
        this.refresh().then_some(this)
    }

    fn draw(&self, now: &PollVotes) {
        let body = &self.frame.body;
        while let Some(part) = body.first_child() {
            body.remove(&part);
        }
        body.append(&says("poll-asked", &now.question));
        for option in &now.options {
            body.append(&chosen(&self.context.portraits, option));
        }
        self.frame.show_footer(now.can_end);
    }
}

fn chosen(portraits: &Portraits, option: &Votes) -> gtk::Box {
    let text = says("poll-voted-for", &option.text);
    text.set_hexpand(true);
    let heading = gtk::Box::builder().css_classes(["poll-heading"]).build();
    heading.set_accessible_role(gtk::AccessibleRole::Heading);
    heading.append(&text);
    let root = column("poll-votes");
    root.append(&heading);
    let Some(count) = &option.count else {
        name(&heading, &option.text);
        root.append(&says("poll-none", "No votes"));
        return root;
    };
    let counted = gtk::Box::builder()
        .css_classes(["poll-total"])
        .valign(gtk::Align::Start)
        .build();
    if option.leads {
        let star = Icon::new(Shape::Star, 12).filled();
        star.add_css_class("poll-leads");
        counted.append(&star);
    }
    counted.append(&gtk::Label::new(Some(count)));
    heading.append(&counted);
    let leads = if option.leads { "Winning, " } else { "" };
    name(&heading, &format!("{}, {leads}{count}", option.text));
    let voters = column("people");
    voters.set_accessible_role(gtk::AccessibleRole::List);
    for voter in &option.voters {
        let row = person(portraits, voter);
        row.set_accessible_role(gtk::AccessibleRole::ListItem);
        voters.append(&row);
    }
    root.append(&voters);
    root
}

impl Dialog for PollDetails {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.frame.root.clone().upcast()
    }

    fn refresh(&self) -> bool {
        let now = PollVotes::of(&self.context.app, &self.chat, &self.message);
        if let Some(votes) = &now
            && *self.shown.borrow() != now
        {
            self.draw(votes);
            self.shown.replace(now.clone());
        }
        now.is_some()
    }
}
