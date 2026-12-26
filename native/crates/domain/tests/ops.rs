//! Message, poll and attachment rules answer as the TypeScript does.

mod common;

use common::replay;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use snowdrop_domain::attachments::{
    attachment_ids_of, attachment_kind, is_deletable_attachment_id, is_voice_note,
};
use snowdrop_domain::limits::{
    AttachmentProblem, attachment_problem, attachment_problem_message, rejected_files_message,
};
use snowdrop_domain::message::{
    Attachment, LinkPreview, MessageStatus, PollContent, PollVote, Reaction, ReceiptStatus,
    Receipts, SentCustomEmoji,
};
use snowdrop_domain::message_ops::{
    Edit, MAX_REACTIONS_PER_MESSAGE, advance_status, apply_delete, apply_edit, apply_reaction,
    apply_recipient_receipt, has_legacy_history_sticker, merge_duplicate, merge_outgoing_commit,
    merge_receipts, react_to, summarize_reactions, upgrade_history_sticker,
};
use snowdrop_domain::poll::{
    apply_poll_terminate, apply_poll_vote, is_valid_poll_vote, merge_polls, next_poll_vote_count,
    poll_ended_text, poll_vote_of, reopen_poll, restore_poll_vote, tally_poll,
};
use snowdrop_domain::{BodyRange, ContactId, Message};

fn value<T: Serialize>(it: T) -> Value {
    serde_json::to_value(it).expect("plain data")
}

#[derive(Debug, Deserialize)]
struct Reacting {
    reactions: Vec<Reaction>,
    reaction: Reaction,
    remove: bool,
}

#[derive(Debug, Deserialize)]
struct ReactingTo {
    message: Message,
    reaction: Reaction,
    remove: bool,
}

#[derive(Debug, Deserialize)]
struct Bound {
    size: usize,
    author: ContactId,
    remove: bool,
}

#[derive(Debug, Deserialize)]
struct Receipting {
    receipts: Option<Receipts>,
    recipient: ContactId,
    status: ReceiptStatus,
    at: i64,
}

#[derive(Debug, Deserialize)]
struct TwoReceipts {
    existing: Option<Receipts>,
    incoming: Option<Receipts>,
}

#[test]
fn reactions_are_the_same() {
    replay("apply_reaction", |it: &Reacting| {
        let mut reactions = it.reactions.clone();
        apply_reaction(&mut reactions, it.reaction.clone(), it.remove);
        value(reactions)
    });
    replay("react_to", |it: &ReactingTo| {
        let mut message = it.message.clone();
        react_to(&mut message, it.reaction.clone(), it.remove);
        value(message)
    });
    replay("reaction_bound", |it: &Bound| {
        assert_eq!(MAX_REACTIONS_PER_MESSAGE, 1000);
        let reaction = |author: ContactId, at| Reaction {
            emoji: "👍".to_owned(),
            author_id: author,
            at,
        };
        let full: Vec<Reaction> = (0..it.size)
            .map(|i| reaction(format!("m{i}").into(), 1))
            .collect();
        let mut out = full.clone();
        apply_reaction(&mut out, reaction(it.author.clone(), 2), it.remove);
        let mut message: Message = serde_json::from_value(json!({
            "id": "a:1", "conversationId": "dm:a", "authorId": "a", "sentAt": 1, "receivedAt": 1,
            "body": "", "ranges": [], "attachments": [], "reactions": [], "status": "read",
            "kind": "normal",
        }))
        .expect("a message");
        message.reaction_removals = Some(
            full.iter()
                .map(|r| snowdrop_domain::message::ReactionRemoval {
                    author_id: format!("old{}", r.author_id).into(),
                    at: 0,
                })
                .collect(),
        );
        message.reactions = full;
        react_to(&mut message, reaction(it.author.clone(), 2), it.remove);
        let removals = message.reaction_removals.unwrap_or_default();
        json!({
            "length": out.len(),
            "last": out.last(),
            "removals": removals.len(),
            "firstRemoval": removals.first().map(|r| &r.author_id),
        })
    });
    replay("summarize_reactions", |reactions: &Vec<Reaction>| {
        value(summarize_reactions(reactions))
    });
}

#[test]
fn statuses_and_receipts_are_the_same() {
    replay(
        "advance_status",
        |&(a, b): &(MessageStatus, MessageStatus)| advance_status(a, b),
    );
    replay("apply_receipt", |it: &Receipting| {
        let mut receipts = it.receipts.clone();
        apply_recipient_receipt(&mut receipts, &it.recipient, it.status, it.at);
        value(receipts)
    });
    replay("merge_receipts", |it: &TwoReceipts| {
        let mut receipts = it.existing.clone();
        merge_receipts(&mut receipts, it.incoming.as_ref());
        value(receipts)
    });
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditInput {
    body: String,
    ranges: Vec<BodyRange>,
    edited_at: i64,
    previews: Option<Vec<LinkPreview>>,
    sent_emoji: Option<Vec<SentCustomEmoji>>,
}

#[derive(Debug, Deserialize)]
struct Editing {
    message: Message,
    edit: EditInput,
}

#[derive(Debug, Deserialize)]
struct Deleting {
    message: Message,
    by: Option<ContactId>,
}

#[derive(Debug, Deserialize)]
struct Pair {
    existing: Message,
    incoming: Message,
}

#[derive(Debug, Deserialize)]
struct Upgrading {
    existing: Message,
    remapped: Message,
}

#[test]
fn edits_and_deletes_are_the_same() {
    replay("apply_edit", |it: &Editing| {
        let mut message = it.message.clone();
        let edit = &it.edit;
        apply_edit(
            &mut message,
            Edit {
                body: edit.body.clone(),
                ranges: edit.ranges.clone(),
                edited_at: edit.edited_at,
                previews: edit.previews.clone(),
                sent_emoji: edit.sent_emoji.clone(),
            },
        );
        value(message)
    });
    replay("apply_delete", |it: &Deleting| {
        let mut message = it.message.clone();
        apply_delete(&mut message, it.by.as_ref());
        value(message)
    });
}

#[test]
fn copies_merge_the_same() {
    replay("merge_duplicate", |it: &Pair| {
        value(merge_duplicate(it.existing.clone(), it.incoming.clone()))
    });
    replay("merge_outgoing", |it: &Pair| {
        value(merge_outgoing_commit(
            it.existing.clone(),
            it.incoming.clone(),
        ))
    });
    replay("legacy_sticker", |message: &Message| {
        has_legacy_history_sticker(message)
    });
    replay("upgrade_sticker", |it: &Upgrading| {
        let mut message = it.existing.clone();
        upgrade_history_sticker(&mut message, &it.remapped);
        value(message)
    });
}

#[derive(Debug, Deserialize)]
struct Choosing {
    poll: PollContent,
    indexes: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct Voting {
    message: Message,
    vote: PollVote,
}

#[derive(Debug, Deserialize)]
struct Restoring {
    message: Message,
    voter: ContactId,
    previous: Option<PollVote>,
    expected: PollVote,
}

#[derive(Debug, Deserialize)]
struct Ending {
    message: Message,
    at: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct TwoPolls {
    existing: PollContent,
    incoming: PollContent,
}

#[derive(Debug, Deserialize)]
struct Tallying {
    poll: PollContent,
    voter: ContactId,
}

/// The message after `change`, which must say whether it changed anything.
fn changed(message: &Message, change: impl FnOnce(&mut Message) -> bool) -> Value {
    let mut after = message.clone();
    let said = change(&mut after);
    assert_eq!(said, after != *message, "{message:?}");
    value(after)
}

#[test]
fn polls_are_the_same() {
    replay("valid_vote", |it: &Choosing| {
        is_valid_poll_vote(&it.poll, &it.indexes)
    });
    replay("apply_vote", |it: &Voting| {
        changed(&it.message, |m| apply_poll_vote(m, it.vote.clone()))
    });
    replay("restore_vote", |it: &Restoring| {
        let mut message = it.message.clone();
        restore_poll_vote(&mut message, &it.voter, it.previous.clone(), &it.expected);
        value(message)
    });
    replay("terminate", |it: &Ending| {
        changed(&it.message, |m| apply_poll_terminate(m, it.at))
    });
    replay("reopen", |message: &Message| changed(message, reopen_poll));
    replay("merge_polls", |it: &TwoPolls| {
        let mut poll = it.existing.clone();
        merge_polls(&mut poll, &it.incoming);
        value(poll)
    });
    replay("tally", |it: &Tallying| {
        json!({
            "tally": tally_poll(&it.poll),
            "vote": poll_vote_of(&it.poll, &it.voter),
            "next": next_poll_vote_count(&it.poll, &it.voter),
        })
    });
    replay("poll_ended", |(actor, question): &(String, String)| {
        poll_ended_text(actor, question)
    });
}

#[derive(Debug, Deserialize)]
struct Refused {
    name: Option<String>,
    problem: AttachmentProblem,
}

#[derive(Debug, Deserialize)]
struct Rejected {
    name: String,
    problem: AttachmentProblem,
}

#[test]
fn attachment_rules_are_the_same() {
    replay("attachment_ids", |message: &Message| {
        value(attachment_ids_of(message))
    });
    replay("deletable_id", |id: &String| is_deletable_attachment_id(id));
    replay(
        "attachment_kind",
        |a: &Attachment| json!({ "kind": attachment_kind(a), "voice": is_voice_note(a) }),
    );
    replay("attachment_problem", |&size: &u64| {
        value(attachment_problem(size))
    });
    replay("problem_message", |it: &Refused| {
        attachment_problem_message(it.name.as_deref(), it.problem)
    });
    replay("rejected_files", |files: &Vec<Rejected>| {
        let files: Vec<(&str, AttachmentProblem)> =
            files.iter().map(|f| (f.name.as_str(), f.problem)).collect();
        rejected_files_message(&files)
    });
}
