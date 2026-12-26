//! Voting, and ending the user's own polls.

use snowdrop_domain::message::PollVote;
use snowdrop_domain::poll::{apply_poll_vote, next_poll_vote_count, poll_ended_text, poll_vote_of};
use snowdrop_domain::{ConversationId, Message};

use super::super::system_line::{SystemLine, add_local_system_line};
use super::SendService;
use super::change::Change;
use crate::backend::Feature;
use crate::error::Result;

/// How a vote, or the end of a poll, went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollOutcome {
    Done,
    /// There was nothing to do: the poll is not sent, ended or deleted, or does not take that
    /// answer, or it is the answer already given. Or a vote on it was still on its way, and this
    /// one follows it.
    Ignored,
    /// It could not be sent, and what it showed is taken back.
    Failed,
}

/// A poll with a vote on its way.
#[derive(Debug)]
pub(super) struct Voting {
    /// The newest answer not sent yet. A vote is a whole answer, so an older one need not go.
    wanted: Option<PollVote>,
    /// The count of our newest vote shown.
    pub shown: u32,
}

fn is_same_choice(vote: &PollVote, other: Option<&PollVote>) -> bool {
    let mut chosen = vote.option_indexes.clone();
    let mut current = other.map_or_else(Vec::new, |o| o.option_indexes.clone());
    chosen.sort_unstable();
    current.sort_unstable();
    chosen == current
}

impl SendService {
    /// Makes `options` the user's whole answer (none takes it back). An answer changed while the
    /// one before is on its way shows at once and follows it; only the first call tells how that
    /// went. If it fails, the answer is again what the server last took.
    pub fn vote_poll(
        &self,
        target: &Message,
        options: &[usize],
    ) -> impl Future<Output = Result<PollOutcome>> + use<> {
        let (this, target, options) = (self.clone(), target.clone(), options.to_vec());
        self.run(async move { this.vote(target, options).await })
    }

    async fn vote(&self, target: Message, options: Vec<usize>) -> Result<PollOutcome> {
        let (chat, id) = (&target.conversation_id, &target.id);
        if !self.0.app.can(Feature::Polls) || id.is_pending() {
            return Ok(PollOutcome::Ignored);
        }
        if self.refusal(chat).is_some() {
            return Ok(PollOutcome::Failed);
        }
        let me = self.me()?;
        // The newest copy: a vote, or the end, may have come since the user looked.
        let latest = self
            .loaded(chat, id)
            .map_or_else(|| target.clone(), |m| (*m).clone());
        let Some(poll) = latest.poll.as_ref().filter(|p| !p.ended && !latest.deleted) else {
            return Ok(PollOutcome::Ignored);
        };
        let mut accepted = poll_vote_of(poll, &me).cloned();
        let vote = PollVote {
            vote_count: next_poll_vote_count(poll, &me),
            voter_id: me,
            option_indexes: options,
            at: self.0.app.runtime.now(),
        };
        if is_same_choice(&vote, accepted.as_ref())
            || !apply_poll_vote(&mut latest.clone(), vote.clone())
        {
            return Ok(PollOutcome::Ignored);
        }
        let shown = vote.vote_count;
        if let Some(running) = self.0.votes.borrow_mut().get_mut(id) {
            running.wanted = Some(vote.clone());
            running.shown = shown;
        } else {
            let wanted = Some(vote);
            let first = Voting { wanted, shown };
            self.0.votes.borrow_mut().insert(id.clone(), first);
            let outcome = self.send_votes(&target, &mut accepted).await;
            self.0.votes.borrow_mut().remove(id);
            return outcome;
        }
        self.change_shown(chat, id, |m| {
            apply_poll_vote(m, vote.clone());
        });
        Ok(PollOutcome::Ignored)
    }

    async fn send_votes(
        &self,
        target: &Message,
        accepted: &mut Option<PollVote>,
    ) -> Result<PollOutcome> {
        let (chat, id) = (&target.conversation_id, &target.id);
        loop {
            let next = {
                let mut votes = self.0.votes.borrow_mut();
                votes.get_mut(id).and_then(|v| v.wanted.take())
            };
            let Some(vote) = next else {
                return Ok(PollOutcome::Done);
            };
            // Back to what the server has: nothing to tell it.
            if is_same_choice(&vote, accepted.as_ref()) {
                continue;
            }
            let change = Change::Vote {
                vote: vote.clone(),
                accepted: accepted.clone(),
            };
            if !self.change_sent(chat, id, change).await? {
                return Ok(PollOutcome::Failed);
            }
            *accepted = Some(vote);
        }
    }

    /// Ends a poll of the user's own: it shows its results at once, and the chat gets the line that
    /// says so once the end is out.
    pub fn end_poll(&self, target: &Message) -> impl Future<Output = Result<PollOutcome>> + use<> {
        let (this, target) = (self.clone(), target.clone());
        self.run(async move {
            let (chat, id): (&ConversationId, _) = (&target.conversation_id, &target.id);
            if !this.0.app.can(Feature::Polls) || id.is_pending() {
                return Ok(PollOutcome::Ignored);
            }
            if this.refusal(chat).is_some() {
                return Ok(PollOutcome::Failed);
            }
            let me = this.me()?;
            let latest = this
                .loaded(chat, id)
                .map_or_else(|| target.clone(), |m| (*m).clone());
            let open = latest.poll.filter(|p| !p.ended && !latest.deleted);
            let Some(poll) = open.filter(|_| latest.author_id == me) else {
                return Ok(PollOutcome::Ignored);
            };
            if !this.change_sent(chat, id, Change::EndPoll).await? {
                return Ok(PollOutcome::Failed);
            }
            let text = poll_ended_text("You", &poll.question);
            let line = SystemLine::new(chat.clone(), me, text, "poll-end");
            add_local_system_line(&this.0.app, line).await?;
            Ok(PollOutcome::Done)
        })
    }
}
