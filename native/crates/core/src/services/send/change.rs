//! A change to a sent message: shown at once, then told to the backend, and undone if that fails.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::Shared;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{BodyRange, LinkPreview, PollVote, Reaction, SentCustomEmoji};
use snowdrop_domain::message_ops::{Edit, apply_delete, apply_edit, react_to};
use snowdrop_domain::poll::{
    apply_poll_terminate, apply_poll_vote, poll_vote_of, reopen_poll, restore_poll_vote,
};
use snowdrop_domain::{ContactId, Message, MessageId};

use super::super::App;
use super::super::early::Watch;
use super::delivery::with_size;
use crate::backend::{
    EditInput, Feature, MessageRef, OutgoingEmoji, OutgoingPreview, PinInput, PollVoteInput,
    ReactInput,
};
use crate::error::{Error, ErrorKind, Result};

#[derive(Clone, Debug)]
pub(super) struct Edited {
    pub body: String,
    pub ranges: Vec<BodyRange>,
    /// When it was made here, then when the server says.
    pub at: Millis,
    pub sent_emoji: Vec<SentCustomEmoji>,
    pub images: Vec<OutgoingEmoji>,
    /// What the message shows once edited: what was fetched here, then what was sent.
    pub shown: Option<Vec<LinkPreview>>,
    pub preview: Option<OutgoingPreview>,
    /// The preview is the one the message had.
    pub kept: bool,
    pub before: Box<Message>,
}

#[derive(Clone, Debug)]
pub(super) enum Change {
    Edit(Box<Edited>),
    React {
        reaction: Reaction,
        remove: bool,
        /// Ours that was there before.
        previous: Option<Reaction>,
    },
    Delete {
        /// Set when an admin deletes someone else's message.
        admin: Option<ContactId>,
        before: Box<Message>,
    },
    Pin {
        pin: bool,
        was: bool,
    },
    Vote {
        vote: PollVote,
        /// The answer the server last took.
        accepted: Option<PollVote>,
    },
    EndPoll,
}

/// What is known when a change is undone.
#[derive(Debug, Default)]
pub(super) struct Meanwhile<'a> {
    /// What the backend last accepted, where it is not simply what was there before.
    pub confirmed: Option<&'a Message>,
    /// Who took their reaction back.
    pub taken_back: Option<&'a Watch>,
    /// The count of our newest vote shown. A newer answer than that came from elsewhere, and stays.
    pub newest_vote: u32,
}

impl Change {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Edit(_) => "an edit",
            Self::React { .. } => "a reaction",
            Self::Delete { .. } => "a delete",
            Self::Pin { pin: true, .. } => "a pin",
            Self::Pin { pin: false, .. } => "an unpin",
            Self::Vote { .. } => "a vote",
            Self::EndPoll => "ending a poll",
        }
    }

    /// Several of these at once each cover the whole content: see [`Sequences`].
    pub fn rewrites(&self) -> bool {
        matches!(self, Self::Edit(_) | Self::Delete { .. })
    }

    pub fn apply(&self, message: &mut Message) {
        match self {
            Self::Edit(edited) => {
                let edit = Edit {
                    body: edited.body.clone(),
                    ranges: edited.ranges.clone(),
                    edited_at: edited.at,
                    previews: edited.shown.clone(),
                    sent_emoji: Some(edited.sent_emoji.clone()),
                };
                apply_edit(message, edit);
            }
            Self::React {
                reaction, remove, ..
            } => react_to(message, reaction.clone(), *remove),
            Self::Delete { admin, .. } => apply_delete(message, admin.as_ref()),
            Self::Pin { pin, .. } => message.pinned = pin.then_some(true),
            Self::Vote { vote, .. } => {
                apply_poll_vote(message, vote.clone());
            }
            Self::EndPoll => {
                apply_poll_terminate(message, None);
            }
        }
    }

    /// Takes the change back, and only that: whatever else happened to the message since stays.
    pub fn undo(&self, message: &mut Message, meanwhile: &Meanwhile<'_>) {
        match self {
            Self::Edit(edited) => {
                let to = meanwhile.confirmed.unwrap_or(&edited.before);
                message.body.clone_from(&to.body);
                message.ranges.clone_from(&to.ranges);
                message.sent_emoji.clone_from(&to.sent_emoji);
                message.edits = to.edits;
                message.edited_at = to.edited_at;
                message.previews.clone_from(&to.previews);
            }
            Self::React {
                reaction,
                remove,
                previous,
            } => {
                let me = &reaction.author_id;
                let current = message.reactions.iter().find(|r| r.author_id == *me);
                // A later click has made it another one already.
                let ours = if *remove {
                    current.is_none()
                } else {
                    current == Some(reaction)
                };
                if ours {
                    message.reactions.retain(|r| r.author_id != *me);
                    message.reactions.extend(previous.clone());
                }
            }
            Self::Delete { before, .. } => {
                let to = meanwhile.confirmed.unwrap_or(before);
                restore_deleted(message, to, meanwhile.taken_back);
            }
            Self::Pin { was, .. } => message.pinned = was.then_some(true),
            Self::Vote { vote, accepted } => {
                let poll = message.poll.as_ref();
                let current = poll.and_then(|p| poll_vote_of(p, &vote.voter_id)).cloned();
                if let Some(current) = current.filter(|c| c.vote_count <= meanwhile.newest_vote) {
                    restore_poll_vote(message, &vote.voter_id, accepted.clone(), &current);
                }
            }
            Self::EndPoll => {
                reopen_poll(message);
            }
        }
    }

    /// Tells the backend. An edit takes over what it says was sent.
    pub async fn send(&mut self, app: &App, to: &Message) -> Result<()> {
        let chat = to.conversation_id.clone();
        let target = MessageRef::to(to);
        let backend = &app.backend;
        match self {
            Self::Edit(edited) => {
                let images = if app.can(Feature::CustomEmojiDelivery) {
                    edited.images.clone()
                } else {
                    Vec::new()
                };
                let sent = backend
                    .edit(EditInput {
                        chat,
                        target_sent_at: to.sent_at,
                        body: edited.body.clone(),
                        ranges: edited.ranges.clone(),
                        quote: to.quote.clone(),
                        custom_emoji: images,
                        preview: edited.preview.clone(),
                    })
                    .await?;
                edited.at = sent.sent_at;
                if let (Some(mut preview), Some(shown), false) =
                    (sent.preview, &mut edited.shown, edited.kept)
                {
                    let local = shown.first().and_then(|p| p.image.as_ref());
                    preview.image = preview.image.map(|image| with_size(image, local));
                    *shown = vec![preview];
                }
                Ok(())
            }
            Self::React {
                reaction, remove, ..
            } => {
                let reaction = ReactInput {
                    chat,
                    target,
                    emoji: reaction.emoji.clone(),
                    remove: *remove,
                };
                backend.react(reaction).await
            }
            Self::Delete { admin: None, .. } => {
                backend.delete_for_everyone(&chat, to.sent_at).await
            }
            Self::Delete { .. } => backend.admin_delete(&chat, &target).await,
            Self::Pin { pin, .. } => {
                let pin = PinInput {
                    chat,
                    target,
                    pin: *pin,
                    seconds: None,
                };
                backend.pin(pin).await
            }
            Self::Vote { vote, .. } => {
                let vote = PollVoteInput {
                    chat,
                    poll: target,
                    options: vote.option_indexes.clone(),
                    vote_count: vote.vote_count,
                };
                backend.vote_poll(vote).await
            }
            Self::EndPoll => backend.end_poll(&chat, to.sent_at).await,
        }
    }
}

/// Brings back the content a delete took away. Receipts, status and reactions are as they became.
fn restore_deleted(message: &mut Message, before: &Message, taken_back: Option<&Watch>) {
    let gone = |who: &ContactId| {
        message.reactions.iter().any(|r| r.author_id == *who)
            || taken_back.is_some_and(|watch| watch.has(who))
    };
    let mut reactions = before.reactions.clone();
    reactions.retain(|r| !gone(&r.author_id));
    reactions.append(&mut message.reactions);
    message.reactions = reactions;
    message.deleted = false;
    message.deleted_by = None;
    message.body.clone_from(&before.body);
    message.ranges.clone_from(&before.ranges);
    message.attachments.clone_from(&before.attachments);
    macro_rules! put_back {
        ($($field:ident),*) => { $(
            if before.$field.is_some() {
                message.$field.clone_from(&before.$field);
            }
        )* };
    }
    put_back!(
        quote,
        pinned,
        sticker,
        poll,
        previews,
        custom_emoji,
        sent_emoji,
        unshown_attachment_ids,
        failed_recipients
    );
}

/// The edits and deletes of a message that are on their way. Each covers what the one before it
/// did, so only the newest may undo itself, and only back to what the backend last accepted.
#[derive(Debug, Default)]
pub(super) struct Sequences(RefCell<HashMap<MessageId, Weak<RefCell<Sequence>>>>);

#[derive(Debug)]
struct Sequence {
    newest: u64,
    confirmed: Message,
}

/// A change's place among those.
#[derive(Debug)]
pub(super) struct Turn {
    sequence: Rc<RefCell<Sequence>>,
    number: u64,
}

impl Sequences {
    /// `before`: the message without this change.
    fn join(&self, id: &MessageId, before: &Message) -> Turn {
        let mut all = self.0.borrow_mut();
        all.retain(|_, sequence| sequence.strong_count() > 0);
        let going = all.get(id).and_then(Weak::upgrade);
        let sequence = going.unwrap_or_else(|| {
            Rc::new(RefCell::new(Sequence {
                newest: 0,
                confirmed: before.clone(),
            }))
        });
        all.insert(id.clone(), Rc::downgrade(&sequence));
        let number = sequence.borrow().newest + 1;
        sequence.borrow_mut().newest = number;
        Turn { sequence, number }
    }

    /// The message has its real id now.
    pub fn rename(&self, from: &MessageId, to: &MessageId) {
        let mut all = self.0.borrow_mut();
        if let Some(sequence) = all.remove(from) {
            all.insert(to.clone(), sequence);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().values().all(|s| s.strong_count() == 0)
    }
}

/// A change on its way.
#[derive(Debug)]
pub(super) struct Ongoing {
    pub change: Change,
    turn: Option<Turn>,
}

/// What a change that failed goes back to.
#[derive(Debug)]
pub(super) enum Back {
    Before,
    To(Box<Message>),
}

impl Ongoing {
    pub fn new(
        sequences: &Sequences,
        id: &MessageId,
        before: Option<&Message>,
        change: Change,
    ) -> Self {
        let turn = before
            .filter(|_| change.rewrites())
            .map(|before| sequences.join(id, before));
        Self { change, turn }
    }

    pub fn succeeded(&mut self) {
        if let Some(turn) = self.turn.take() {
            self.change.apply(&mut turn.sequence.borrow_mut().confirmed);
        }
    }

    /// `None`: a newer change is what shows, so there is nothing to undo.
    pub fn failed(&mut self) -> Option<Back> {
        let Some(turn) = self.turn.take() else {
            return Some(Back::Before);
        };
        let sequence = turn.sequence.borrow();
        (turn.number == sequence.newest).then(|| Back::To(Box::new(sequence.confirmed.clone())))
    }
}

/// How a reaction's call ended, for the one after it: with the error if nobody answered.
type Ended = Shared<oneshot::Receiver<Option<Error>>>;

/// Reactions to one message reach the backend in the order they were made.
#[derive(Debug, Default)]
pub(super) struct Reactions(Rc<RefCell<HashMap<MessageId, Ended>>>);

impl Reactions {
    /// Takes the next turn for `id` now, and runs `call` in it.
    pub fn in_order<C: Future<Output = Result<()>>>(
        &self,
        id: &MessageId,
        call: C,
    ) -> impl Future<Output = Result<()>> + use<C> {
        let (done, end) = oneshot::channel();
        let end = end.shared();
        let before = self.0.borrow_mut().insert(id.clone(), end.clone());
        let (all, id) = (Rc::clone(&self.0), id.clone());
        async move {
            let before = match before {
                Some(before) => before.await.ok().flatten(),
                None => None,
            };
            // Without an answer to the one before, this would only wait at the same wall.
            let result = match before {
                Some(error) => Err(error),
                None => call.await,
            };
            let unanswered = result.as_ref().err().filter(|e| is_unanswered(e.kind));
            // Nobody has to be behind it.
            let _ = done.send(unanswered.cloned());
            let mut all = all.borrow_mut();
            if all.get(&id).is_some_and(|last| last.ptr_eq(&end)) {
                all.remove(&id);
            }
            result
        }
    }
}

fn is_unanswered(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Unreachable | ErrorKind::ConnectionLost | ErrorKind::Timeout
    )
}
