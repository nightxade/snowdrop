//! Who chose what in a poll.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_domain::poll::tally_poll;
use snowdrop_domain::{ConversationId, MessageId};

use super::message::{Person, person};
use crate::look::Look;
use crate::poll::votes;

#[derive(Clone, PartialEq, Eq)]
pub struct PollVotes {
    pub question: String,
    pub options: Vec<Votes>,
    /// It is the user's own, and still open.
    pub can_end: bool,
}

/// Those for one option.
#[derive(Clone, PartialEq, Eq)]
pub struct Votes {
    pub text: String,
    /// "2 votes", or nothing for none.
    pub count: Option<String>,
    /// No other has more.
    pub leads: bool,
    pub voters: Vec<Person>,
}

/// Quiet about who.
impl fmt::Debug for PollVotes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PollVotes").finish_non_exhaustive()
    }
}

impl fmt::Debug for Votes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Votes").finish_non_exhaustive()
    }
}

impl PollVotes {
    /// `None` once the poll is gone.
    pub fn of(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Option<Self> {
        let message = app.message(chat, id)?;
        let poll = message.poll.as_ref()?;
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let me = look.session.self_id();
        let tally = tally_poll(poll);
        let options = tally.options.iter().map(|option| {
            let count = option.voter_ids.len();
            let voters = option.voter_ids.iter().map(|id| {
                // The face stays the user's own; only the name is "You".
                let mut voter = person(&look, chat, id, String::new());
                if me == Some(*id) {
                    "You".clone_into(&mut voter.name);
                }
                voter
            });
            Votes {
                text: option.text.to_owned(),
                count: (count > 0).then(|| votes(count)),
                leads: count > 0 && count == tally.top_count,
                voters: voters.collect(),
            }
        });
        Some(Self {
            question: poll.question.clone(),
            options: options.collect(),
            can_end: app.permissions(&message).can_end_poll,
        })
    }
}
