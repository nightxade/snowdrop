//! The dialogs about one message.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::privacy::effective_privacy;
use snowdrop_core::stores::ui::{DeleteFor, MessageDialog};
use snowdrop_domain::attachments::format_bytes;
use snowdrop_domain::color::initials_for;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Message, ReceiptStatus};
use snowdrop_domain::segments::{Spoilers, plain_text};
use snowdrop_domain::time::{DateFormat, format_remaining, is_valid_timestamp};
use snowdrop_domain::{ContactId, ConversationId, MessageId};

use super::{About, Question};
use crate::face::{Face, Shape};
use crate::look::Look;
use crate::message::clock_of;

impl Question {
    /// `None` once there is nothing left to ask: what sends into the chat is no question any more
    /// when the chat was blocked or left meanwhile.
    pub(super) fn of_message(
        app: &Snowdrop,
        chat: &ConversationId,
        id: &MessageId,
        dialog: &MessageDialog,
    ) -> Option<Self> {
        let message = app.message(chat, id)?;
        let may_send = Look::at(&app.app().runtime, &app.stores, &app.spaces).can_send(chat);
        let there = !message.deleted;
        let (title, body, confirm, danger) = match dialog {
            MessageDialog::Delete(DeleteFor::Me) => (
                "Delete for me",
                "This removes the message from this device only. Everyone else still has it.",
                "Delete for me",
                true,
            ),
            MessageDialog::Delete(DeleteFor::Everyone) if may_send && there => (
                "Delete for everyone",
                "This removes the message for everyone in the conversation. People may already \
                 have seen it.",
                "Delete for everyone",
                true,
            ),
            MessageDialog::Delete(DeleteFor::EveryoneAsAdmin) if may_send && there => (
                "Delete for everyone",
                "As an admin you can remove this message for all members. They will see that an \
                 admin deleted it.",
                "Delete for everyone",
                true,
            ),
            // Not once it is as asked for.
            MessageDialog::Pin(pin)
                if may_send && there && (message.pinned == Some(true)) != *pin =>
            {
                if *pin {
                    let body = "Everyone in the chat will see this message pinned.";
                    ("Pin message", body, "Pin", false)
                } else {
                    let body = "Everyone in the chat will see this message unpinned.";
                    ("Unpin message", body, "Unpin", false)
                }
            }
            MessageDialog::EndPoll
                if may_send && message.poll.as_ref().is_some_and(|poll| !poll.ended) =>
            {
                (
                    "End poll",
                    "Nobody will be able to vote after this, and everyone will see the results as \
                     final.",
                    "End poll",
                    true,
                )
            }
            _ => return None,
        };
        Some(Self {
            title: title.to_owned(),
            body: body.to_owned(),
            confirm,
            busy: confirm,
            danger,
            careful: false,
            refused: false,
            about: Some(about(app, &message, dialog)),
        })
    }
}

fn about(app: &Snowdrop, message: &Message, dialog: &MessageDialog) -> About {
    let poll = message.poll.as_ref();
    if let (MessageDialog::EndPoll, Some(poll)) = (dialog, poll) {
        return About {
            author: None,
            text: poll.question.clone(),
            can_skip: false,
        };
    }
    let contacts = app.stores.contacts.get();
    let name_of = |id: &ContactId| contacts.display_name(id).to_owned();
    let text = plain_text(&message.body, &message.ranges, &name_of, Spoilers::Show);
    About {
        author: Some(name_of(&message.author_id)),
        text: if text.is_empty() {
            "Attachment".to_owned()
        } else {
            text
        },
        can_skip: matches!(dialog, MessageDialog::Delete(_)),
    }
}

/// What a question about a message is answered with.
pub(super) fn answered(dialog: &MessageDialog) -> Option<OnMessage> {
    match dialog {
        MessageDialog::Delete(whom) => Some(OnMessage::Delete(*whom)),
        MessageDialog::Pin(pin) => Some(OnMessage::Pin(*pin)),
        MessageDialog::EndPoll => Some(OnMessage::EndPoll),
        MessageDialog::Details
        | MessageDialog::PollVotes
        | MessageDialog::StickerPack
        | MessageDialog::Emoji(_) => None,
    }
}

/// When a message was sent, whom it reached, and its files.
#[derive(Clone, PartialEq, Eq)]
pub struct Details {
    /// What it is, and the time: "Sent", "Wednesday, 10 June 2026 at 14:02".
    pub times: Vec<(&'static str, String)>,
    pub people: Vec<(&'static str, Vec<Person>)>,
    /// The name of each, and its kind and size.
    pub files: Vec<(Option<String>, String)>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub face: Face,
    pub name: String,
    /// When it got there, or why it did not.
    pub when: String,
}

/// Quiet about who.
impl fmt::Debug for Details {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Details").finish_non_exhaustive()
    }
}

impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person").finish_non_exhaustive()
    }
}

impl Details {
    /// `None` for a message that is gone.
    pub fn of(
        app: &Snowdrop,
        dates: &DateFormat,
        chat: &ConversationId,
        id: &MessageId,
    ) -> Option<Self> {
        let message = app.message(chat, id).filter(|message| !message.deleted)?;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let clock = clock_of(&look);
        let full = |at: Millis| dates.full(at, clock);
        let own = look.session.self_id() == Some(&message.author_id);
        let mut times = vec![("Sent", full(message.sent_at))];
        if !own && is_valid_timestamp(message.received_at) {
            times.push(("Received", full(message.received_at)));
        }
        let left = message
            .expires_at
            .map(|at| format_remaining(at.saturating_sub(look.now)));
        times.extend(left.filter(|l| !l.is_empty()).map(|l| ("Disappears in", l)));

        let files = message.attachments.iter().map(|file| {
            let name = file.file_name.clone().filter(|name| !name.is_empty());
            let size = file.size.map(format_bytes).unwrap_or_default();
            let kind = [file.content_type.clone(), size];
            let kind: Vec<_> = kind.into_iter().filter(|part| !part.is_empty()).collect();
            (name, kind.join(" · "))
        });
        Some(Self {
            times,
            people: if own {
                reached(&look, &message, &full)
            } else {
                let from = person(&look, &message.author_id, String::new());
                vec![("From", vec![from])]
            },
            files: files.collect(),
        })
    }
}

pub(super) fn person(look: &Look<'_>, id: &ContactId, when: String) -> Person {
    let name = look.contacts.display_name(id).to_owned();
    let contact = look.contacts.get(id);
    let color = contact.map_or("var(--snowdrop-avatar-1)", |contact| &contact.color);
    Person {
        face: Face {
            initials: initials_for(&name),
            color: color.to_owned(),
            shape: Shape::Circle,
        },
        name,
        when,
    }
}

/// How far the user's own message came with each of the others.
fn reached(
    look: &Look<'_>,
    message: &Message,
    full: &dyn Fn(Millis) -> String,
) -> Vec<(&'static str, Vec<Person>)> {
    let shown = effective_privacy(&look.settings.behaviour, look.session.phone_privacy);
    let missed = message.failed_recipients.as_deref().unwrap_or_default();
    let mut groups = ["Read by", "Delivered to", "Sent to", "Not delivered"].map(|t| (t, vec![]));
    let chat = look.conversations.get(&message.conversation_id);
    let members = chat.map(|chat| chat.member_ids.as_slice());
    let others = members.unwrap_or_default().iter();
    for id in others.filter(|id| **id != message.author_id) {
        let receipt = message.receipts.as_ref().and_then(|all| all.get(id));
        let (group, when) = if missed.contains(id) {
            (3, "Couldn't deliver".to_owned())
        } else {
            match receipt {
                // Whoever does not say what they read is not told either.
                Some(r) if r.status == ReceiptStatus::Read && shown.show_read_receipts => {
                    (0, full(r.at))
                }
                Some(r) => (1, full(r.at)),
                None => (2, full(message.sent_at)),
            }
        };
        groups[group].1.push(person(look, id, when));
    }
    groups
        .into_iter()
        .filter(|(_, who)| !who.is_empty())
        .collect()
}
