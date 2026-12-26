//! Signal's polls: how votes fold in, how a poll ends, what the results are.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::ids::{ContactId, Millis};
use crate::message::{Message, PollContent, PollVote};
use crate::text::{graphemes, utf16_len};

/// The marker of a poll where only text fits.
pub const POLL_EMOJI: &str = "📊";

/// In characters as people count them, for the question.
pub const POLL_QUESTION_MAX: usize = 100;
/// In UTF-16 units, as signal-cli counts an answer it is to send.
pub const POLL_OPTION_MAX: usize = 100;
pub const POLL_MIN_OPTIONS: usize = 2;
pub const POLL_MAX_OPTIONS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollProblem {
    QuestionMissing,
    QuestionTooLong,
    OptionsMissing,
    TooManyOptions,
    OptionTooLong,
}

/// What keeps a tidied poll from being sent, in the order a person would fix it.
pub fn poll_problem(question: &str, options: &[String]) -> Option<PollProblem> {
    if question.is_empty() {
        Some(PollProblem::QuestionMissing)
    } else if graphemes(question).nth(POLL_QUESTION_MAX).is_some() {
        Some(PollProblem::QuestionTooLong)
    } else if options.len() < POLL_MIN_OPTIONS || options.iter().any(String::is_empty) {
        Some(PollProblem::OptionsMissing)
    } else if options.len() > POLL_MAX_OPTIONS {
        Some(PollProblem::TooManyOptions)
    } else if options.iter().any(|o| utf16_len(o) > POLL_OPTION_MAX) {
        Some(PollProblem::OptionTooLong)
    } else {
        None
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(question: &str, options: &[&str]) -> Option<PollProblem> {
        let options: Vec<_> = options.iter().map(|&o| o.to_owned()).collect();
        poll_problem(question, &options)
    }

    #[test]
    fn a_poll_has_a_question_and_two_to_ten_answers() {
        assert_eq!(problem("Where to eat?", &["Pizza", "Ramen"]), None);
        assert_eq!(problem("Where to eat?", &["o"; 10]), None);
        assert_eq!(problem("", &[]), Some(PollProblem::QuestionMissing));
        for few in [&["Pizza"][..], &["Pizza", ""]] {
            assert_eq!(problem("Where?", few), Some(PollProblem::OptionsMissing));
        }
        let many = problem("Where?", &["o"; 11]);
        assert_eq!(many, Some(PollProblem::TooManyOptions));
    }

    #[test]
    fn a_question_is_counted_in_characters_and_an_answer_in_units() {
        let family = "👨‍👩‍👧";
        assert_eq!(problem(&family.repeat(100), &["a", "b"]), None);
        let long = problem(&family.repeat(101), &["a", "b"]);
        assert_eq!(long, Some(PollProblem::QuestionTooLong));
        assert_eq!(problem("Where?", &[&"a".repeat(100), "b"]), None);
        for long in ["a".repeat(101), "😀".repeat(51)] {
            let found = problem("Where?", &[&long, "b"]);
            assert_eq!(found, Some(PollProblem::OptionTooLong));
        }
    }
}
