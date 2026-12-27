//! Takes an emoji that came with a message into the collection.

use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::message::CustomEmojiDelivery;
use snowdrop_domain::{ConversationId, MessageId};

use crate::context::Context;
use crate::emoji::Card;
use crate::modal::{Dialog, Frame, Size};

pub struct TakeEmoji {
    context: Context,
    chat: ConversationId,
    message: MessageId,
    emoji: String,
    frame: Frame,
    card: Card,
}

impl TakeEmoji {
    pub fn new(
        context: &Context,
        chat: &ConversationId,
        message: &MessageId,
        emoji: &str,
    ) -> Option<Rc<Self>> {
        let came = delivered(context, chat, message, emoji)?;
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say("Add to my emoji", None);
        let card = Card::new(context, chat, emoji, &came.attachment);
        frame.body.append(card.root());
        Some(Rc::new(Self {
            context: context.clone(),
            chat: chat.clone(),
            message: message.clone(),
            emoji: emoji.to_owned(),
            frame,
            card,
        }))
    }
}

fn delivered(
    context: &Context,
    chat: &ConversationId,
    message: &MessageId,
    emoji: &str,
) -> Option<CustomEmojiDelivery> {
    let message = context.app.message(chat, message)?;
    let mut came = message.custom_emoji.iter().flatten();
    came.find(|came| came.name == emoji).cloned()
}

impl Dialog for TakeEmoji {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.card.first()
    }

    fn refresh(&self) -> bool {
        delivered(&self.context, &self.chat, &self.message, &self.emoji).is_some()
    }
}
