//! Signal's polls: how votes fold in, how a poll ends, what the results are.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::ids::{ContactId, Millis};
use crate::message::{Message, PollContent, PollVote};

/// The marker of a poll where only text fits.
pub const POLL_EMOJI: &str = "📊";

/// What a poll quotes as, and reads as in the chat list.
pub fn poll_preview_text(question: &str) -> String {
    format!("Poll: {question}")
}

/// The line for an ended poll.
pub fn poll_ended_text(actor: &str, question: &str) -> String {
    format!("{actor} ended the poll: {question}")
}

pub fn is_valid_poll_vote(poll: &PollContent, option_indexes: &[usize]) -> bool {
    let mut seen = BTreeSet::new();
    (poll.allow_multiple || option_indexes.len() <= 1)
        && option_indexes
            .iter()
            .all(|&index| index < poll.options.len() && seen.insert(index))
}

/// Folds one vote in; a voter keeps their place however often they vote. The higher count wins,
/// then the later vote, whatever order they arrive in.
fn fold_vote(votes: &mut Vec<PollVote>, vote: PollVote) -> bool {
    match votes.iter_mut().find(|v| v.voter_id == vote.voter_id) {
        None => votes.push(vote),
        Some(current) if (vote.vote_count, vote.at) > (current.vote_count, current.at) => {
            *current = vote;
        }
        Some(_) => return false,
    }
    true
}

/// Applies a vote, ignoring one the poll does not accept. A vote sent before the poll was ended
/// still counts when it arrives after.
pub fn apply_poll_vote(message: &mut Message, vote: PollVote) -> bool {
    let Some(poll) = &mut message.poll else {
        return false;
    };
    let too_late = poll.ended && poll.ended_at.is_none_or(|end| vote.at >= end);
    if message.deleted || too_late || !is_valid_poll_vote(poll, &vote.option_indexes) {
        return false;
    }
    fold_vote(&mut poll.votes, vote)
}

/// Puts a voter's answer back as it was (`None`: they had none), but only while theirs is still
/// `expected`, so a newer one is not lost.
pub fn restore_poll_vote(
    message: &mut Message,
    voter: &ContactId,
    previous: Option<PollVote>,
    expected: &PollVote,
) -> bool {
    let Some(poll) = &mut message.poll else {
        return false;
    };
    let Some(at) = poll.votes.iter().position(|v| v.voter_id == *voter) else {
        return false;
    };
    if poll.votes[at].vote_count != expected.vote_count {
        return false;
    }
    match previous {
        Some(previous) => poll.votes[at] = previous,
        None => {
            poll.votes.remove(at);
        }
    }
    true
}

pub fn apply_poll_terminate(message: &mut Message, at: Option<Millis>) -> bool {
    match &mut message.poll {
        Some(poll) if !message.deleted && !poll.ended => {
            poll.ended = true;
            poll.ended_at = at.or(poll.ended_at);
            true
        }
        _ => false,
    }
}

/// Opens an ended poll again (the end failed to send).
pub fn reopen_poll(message: &mut Message) -> bool {
    match &mut message.poll {
        Some(poll) if poll.ended => {
            poll.ended = false;
            poll.ended_at = None;
            true
        }
        _ => false,
    }
}

/// Two copies of one poll: votes and the end both survive.
pub fn merge_polls(existing: &mut PollContent, incoming: &PollContent) {
    for vote in &incoming.votes {
        if is_valid_poll_vote(existing, &vote.option_indexes) {
            fold_vote(&mut existing.votes, vote.clone());
        }
    }
    existing.ended |= incoming.ended;
    existing.ended_at = existing
        .ended
        .then(|| existing.ended_at.into_iter().chain(incoming.ended_at).min())
        .flatten();
}

/// The voter's answer, which may be an empty one (taken back).
pub fn poll_vote_of<'a>(poll: &'a PollContent, voter: &ContactId) -> Option<&'a PollVote> {
    poll.votes.iter().find(|v| v.voter_id == *voter)
}

/// The count to send with this voter's next change.
pub fn next_poll_vote_count(poll: &PollContent, voter: &ContactId) -> u32 {
    poll_vote_of(poll, voter)
        .map_or(0, |v| v.vote_count)
        .saturating_add(1)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionTally<'a> {
    pub index: usize,
    pub text: &'a str,
    /// In the order their votes were first seen.
    pub voter_ids: Vec<&'a ContactId>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollTally<'a> {
    pub options: Vec<OptionTally<'a>>,
    /// Choices made: a voter choosing two options counts twice.
    pub total_votes: usize,
    /// Voters with a choice, which each option's share is of.
    pub unique_voters: usize,
    pub top_count: usize,
}

pub fn tally_poll(poll: &PollContent) -> PollTally<'_> {
    let mut options: Vec<OptionTally<'_>> = poll
        .options
        .iter()
        .enumerate()
        .map(|(index, text)| OptionTally {
            index,
            text,
            voter_ids: Vec::new(),
        })
        .collect();
    let mut voters = BTreeSet::new();
    let mut total_votes = 0;
    for vote in &poll.votes {
        for &index in &vote.option_indexes {
            if let Some(option) = options.get_mut(index) {
                option.voter_ids.push(&vote.voter_id);
                voters.insert(&vote.voter_id);
                total_votes += 1;
            }
        }
    }
    let top_count = options.iter().map(|o| o.voter_ids.len()).max().unwrap_or(0);
    PollTally {
        options,
        total_votes,
        unique_voters: voters.len(),
        top_count,
    }
}
