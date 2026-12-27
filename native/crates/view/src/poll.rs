//! A poll in the chat: what was asked, how it stands, and the user's own answer.

use std::collections::BTreeSet;
use std::fmt;

use snowdrop_domain::Message;
use snowdrop_domain::message_actions::MessagePermissions;
use snowdrop_domain::poll::{poll_vote_of, tally_poll};

use crate::look::Look;

#[derive(Clone, PartialEq, Eq)]
pub struct Poll {
    pub question: String,
    pub status: &'static str,
    pub options: Vec<PollOption>,
    pub answers: Answers,
    /// Someone chose something, which can be looked at.
    pub has_votes: bool,
    several: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct PollOption {
    pub text: String,
    pub votes: usize,
    /// Of the people who voted, in percent.
    pub share: u32,
    /// The user chose it.
    pub chosen: bool,
}

/// What the user can do about their answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answers {
    /// Change it.
    Open,
    /// Nothing yet: the poll has not gone out.
    Soon,
    /// Nothing: it has ended, or is not theirs to answer.
    Closed,
}

/// Quiet about what was asked.
impl fmt::Debug for Poll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Poll").finish_non_exhaustive()
    }
}

impl fmt::Debug for PollOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PollOption").finish_non_exhaustive()
    }
}

/// "1 vote", "3 votes".
pub(crate) fn votes(count: usize) -> String {
    format!("{count} {}", if count == 1 { "vote" } else { "votes" })
}

/// How many of the voters that is, in whole percent.
fn share(count: usize, voters: usize) -> u32 {
    if voters == 0 {
        return 0;
    }
    let half_up = (count * 200 + voters) / (voters * 2);
    u32::try_from(half_up).unwrap_or(100)
}

impl Poll {
    pub(crate) fn of(look: &Look<'_>, message: &Message, may: &MessagePermissions) -> Option<Self> {
        let poll = message.poll.as_ref().filter(|_| !message.deleted)?;
        let me = look.session.self_id();
        let own = me.and_then(|me| poll_vote_of(poll, me));
        let own = own.map_or(&[][..], |vote| &vote.option_indexes);
        let tally = tally_poll(poll);
        let options = tally.options.iter().map(|option| PollOption {
            text: option.text.to_owned(),
            votes: option.voter_ids.len(),
            share: share(option.voter_ids.len(), tally.unique_voters),
            chosen: own.contains(&option.index),
        });
        Some(Self {
            question: poll.question.clone(),
            status: match (poll.ended, poll.allow_multiple) {
                (true, _) => "Poll · Final results",
                (false, true) => "Poll · Select one or more",
                (false, false) => "Poll · Select one",
            },
            options: options.collect(),
            answers: if poll.ended {
                Answers::Closed
            } else if may.can_vote_poll {
                Answers::Open
            } else if may.pending || may.failed {
                Answers::Soon
            } else {
                Answers::Closed
            },
            has_votes: tally.total_votes > 0,
            several: poll.allow_multiple,
        })
    }

    /// The user's whole answer once they choose this option, or no longer do. Where only one can
    /// be chosen, it takes the place of the one before.
    pub fn answer(&self, option: usize, chosen: bool) -> Vec<usize> {
        let options = self.options.iter().enumerate();
        let before = options.filter(|(_, o)| self.several && o.chosen);
        let mut now: BTreeSet<usize> = before.map(|(at, _)| at).collect();
        if chosen {
            now.insert(option);
        } else {
            now.remove(&option);
        }
        now.into_iter().collect()
    }
}

impl PollOption {
    /// How it stands, for a screen reader: "2 votes, 67%".
    pub fn stands(&self) -> String {
        format!("{}, {}%", votes(self.votes), self.share)
    }
}
