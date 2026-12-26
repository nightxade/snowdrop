//! How a message changes. The sync engine, the send pipeline and the demo backend all go through
//! here, so they apply the protocol the same way.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::ids::{ContactId, Millis};
use crate::message::{
    Attachment, BodyRange, LinkPreview, Message, MessageStatus, Reaction, ReactionRemoval,
    ReceiptStatus, Receipts, RecipientReceipt, SentCustomEmoji,
};
use crate::poll::merge_polls;

/// Reactions one message keeps: one per member, and groups top out at 1000.
pub const MAX_REACTIONS_PER_MESSAGE: usize = 1000;

/// One reaction per author: a new one replaces the old.
pub fn apply_reaction(reactions: &mut Vec<Reaction>, reaction: Reaction, remove: bool) {
    let existing = reactions.iter().find(|r| r.author_id == reaction.author_id);
    // A replayed or late older reaction (or removal) must not undo a newer one.
    if existing.is_some_and(|old| reaction.at < old.at) {
        return;
    }
    if remove {
        // A late "remove" of an earlier emoji must not wipe a newer one.
        if existing.is_none_or(|old| old.emoji == reaction.emoji) {
            reactions.retain(|r| r.author_id != reaction.author_id);
        }
        return;
    }
    // Past the bound a new author's reaction is not kept; a replacement always is.
    if existing.is_none() && reactions.len() >= MAX_REACTIONS_PER_MESSAGE {
        return;
    }
    reactions.retain(|r| r.author_id != reaction.author_id);
    reactions.push(reaction);
}

/// [`apply_reaction`] on a message, remembering a removal.
pub fn react_to(message: &mut Message, reaction: Reaction, remove: bool) {
    let before = message.reactions.len();
    let removal = remove.then(|| ReactionRemoval {
        author_id: reaction.author_id.clone(),
        at: reaction.at,
    });
    apply_reaction(&mut message.reactions, reaction, remove);
    if let Some(removal) = removal.filter(|_| message.reactions.len() < before) {
        let removals = message.reaction_removals.get_or_insert_default();
        removals.retain(|r| r.author_id != removal.author_id);
        removals.push(removal);
        let excess = removals.len().saturating_sub(MAX_REACTIONS_PER_MESSAGE);
        removals.drain(..excess);
    }
}

/// The history archive a message's cursor (`<archive>:<position>`) points into. A cursor without
/// a colon loses its last character; none is written that way.
fn archive_of(message: &Message) -> Option<&str> {
    let cursor = message.history_cursor.as_deref()?;
    Some(if let Some((archive, _)) = cursor.rsplit_once(':') {
        archive
    } else {
        let mut chars = cursor.chars();
        chars.next_back();
        chars.as_str()
    })
}

/// Adds to the stored reactions what another archive's copy knows: what was reacted while this
/// computer was not linked. The newer of the two per person, and nothing removed since.
fn add_archived_reactions(existing: &mut Message, incoming: &Message) {
    let archive = archive_of(incoming);
    if archive.is_none() || archive == archive_of(existing) {
        return;
    }
    for reaction in &incoming.reactions {
        let removed = existing
            .reaction_removals
            .iter()
            .flatten()
            .find(|r| r.author_id == reaction.author_id);
        if removed.is_none_or(|removal| reaction.at > removal.at) {
            apply_reaction(&mut existing.reactions, reaction.clone(), false);
        }
    }
}

fn status_rank(status: MessageStatus) -> i8 {
    match status {
        MessageStatus::Failed => -1,
        MessageStatus::Pending => 0,
        MessageStatus::Sent => 1,
        MessageStatus::Delivered => 2,
        MessageStatus::Read => 3,
    }
}

/// Receipts may arrive out of order; status only moves forward.
pub fn advance_status(current: MessageStatus, next: MessageStatus) -> MessageStatus {
    if status_rank(next) > status_rank(current) {
        next
    } else {
        current
    }
}

/// One recipient's receipt. Their own state only moves forward.
pub fn apply_recipient_receipt(
    receipts: &mut Option<Receipts>,
    recipient: &ContactId,
    status: ReceiptStatus,
    at: Millis,
) {
    let known = receipts.as_ref().and_then(|r| r.get(recipient));
    if known.is_none_or(|known| known.status < status) {
        receipts
            .get_or_insert_default()
            .insert(recipient.clone(), RecipientReceipt { status, at });
    }
}

pub fn merge_receipts(existing: &mut Option<Receipts>, incoming: Option<&Receipts>) {
    for (recipient, receipt) in incoming.into_iter().flatten() {
        apply_recipient_receipt(existing, recipient, receipt.status, receipt.at);
    }
}

/// A new version of a message's content.
#[derive(Debug)]
pub struct Edit {
    pub body: String,
    pub ranges: Vec<BodyRange>,
    pub edited_at: Millis,
    pub previews: Option<Vec<LinkPreview>>,
    /// The emoji the user's edited message is sent with; `None` keeps what it had.
    pub sent_emoji: Option<Vec<SentCustomEmoji>>,
}

/// Applies an edit, unless it is not newer than what is shown: edits arrive out of order.
pub fn apply_edit(message: &mut Message, edit: Edit) -> bool {
    if message.deleted
        || message
            .edited_at
            .is_some_and(|shown| edit.edited_at <= shown)
    {
        return false;
    }
    message.body = edit.body;
    message.ranges = edit.ranges;
    message.edits = Some(message.edits.unwrap_or(0).saturating_add(1));
    message.edited_at = Some(edit.edited_at);
    // signal-cli rebuilds the whole message for an edit, so the preview is replaced too.
    message.previews = edit.previews.filter(|previews| !previews.is_empty());
    if edit.sent_emoji.is_some() {
        message.sent_emoji = edit.sent_emoji;
    }
    true
}

/// Remote delete: the row stays, so the timeline does not shift, and the content goes.
/// `deleted_by` is recorded when it is someone other than the author (an admin).
pub fn apply_delete(message: &mut Message, deleted_by: Option<&ContactId>) {
    message.deleted = true;
    message.body.clear();
    message.ranges.clear();
    message.attachments.clear();
    message.reactions.clear();
    message.quote = None;
    message.pinned = None;
    message.sticker = None;
    message.poll = None;
    message.previews = None;
    message.custom_emoji = None;
    message.unshown_attachment_ids = None;
    message.sent_emoji = None;
    message.failed_recipients = None;
    if let Some(by) = deleted_by.filter(|&by| *by != message.author_id) {
        message.deleted_by = Some(by.clone());
    }
}

/// A copy with a history cursor was just read from the phone's archive: its cursor and archive
/// attachment ids replace stored ones, which may name an archive that linking again replaced.
fn repoint_history(existing: &mut Message, incoming: &Message) {
    let Some(cursor) = &incoming.history_cursor else {
        return;
    };
    existing.history_cursor = Some(cursor.clone());
    let repoint = |stored: &mut Attachment, fresh: Option<&Attachment>| {
        if let Some(fresh) = fresh.filter(|fresh| fresh.id.starts_with("history:"))
            && stored.id.starts_with("history:")
        {
            stored.id.clone_from(&fresh.id);
        }
    };
    for (at, stored) in existing.attachments.iter_mut().enumerate() {
        repoint(stored, incoming.attachments.get(at));
    }
    for (at, preview) in existing.previews.iter_mut().flatten().enumerate() {
        if let Some(image) = &mut preview.image {
            let fresh = incoming.previews.as_deref().and_then(|p| p.get(at));
            repoint(image, fresh.and_then(|p| p.image.as_ref()));
        }
    }
}

/// Takes from `incoming` whatever `existing` has not set.
fn fill_unset(existing: &mut Message, incoming: Message) {
    macro_rules! fill {
        ($($option:ident),*) => { $( existing.$option = existing.$option.take().or(incoming.$option); )* };
    }
    macro_rules! either {
        ($($flag:ident),*) => { $( existing.$flag |= incoming.$flag; )* };
    }
    fill!(
        seq,
        quote,
        previews,
        custom_emoji,
        unshown_attachment_ids,
        sent_emoji,
        sticker,
        poll,
        reaction_removals,
        edits,
        edited_at,
        deleted_by,
        expires_at,
        expires_after_read_ms,
        history_cursor,
        system_text,
        system_action,
        pinned,
        failed_recipients,
        failure_reason,
        blocked_by_identity,
        receipts,
        nonce
    );
    either!(
        phone_unread,
        deleted,
        previewless,
        view_once,
        send_unconfirmed,
        send_started
    );
}

/// Merges a stored message with another delivery of it (a duplicate envelope, the sync echo of our
/// own send, history). The stored copy wins for what later events change; status only advances.
pub fn merge_duplicate(mut existing: Message, mut incoming: Message) -> Message {
    existing.status = advance_status(existing.status, incoming.status);
    merge_receipts(&mut existing.receipts, incoming.receipts.as_ref());
    add_archived_reactions(&mut existing, &incoming);
    // Votes and the end of a poll accumulate from every copy.
    if let (Some(poll), Some(other)) = (&mut existing.poll, &incoming.poll) {
        merge_polls(poll, other);
    }
    repoint_history(&mut existing, &incoming);
    // A newer edit carried by the incoming copy still applies, unless either copy is deleted.
    let deleted = existing.deleted || incoming.deleted;
    let newer = incoming
        .edited_at
        .is_some_and(|theirs| existing.edited_at.is_none_or(|ours| theirs > ours));
    if newer && !deleted {
        existing.body = std::mem::take(&mut incoming.body);
        existing.ranges = std::mem::take(&mut incoming.ranges);
        existing.edited_at = incoming.edited_at;
        existing.edits = Some(existing.edits.unwrap_or(0).max(incoming.edits.unwrap_or(0)));
    }
    fill_unset(&mut existing, incoming);
    // A countdown that already runs is not "after reading" any more.
    if existing.expires_at.is_some() {
        existing.expires_after_read_ms = None;
    }
    // Deleted for everyone by either copy: none of the other's content may stay or come back.
    if existing.deleted {
        apply_delete(&mut existing, None);
    }
    existing
}

/// Merges the result of our own send into the row. Its place in the timeline (`seq`), nonce,
/// attachments and previews win, even if a sync echo created the row first.
pub fn merge_outgoing_commit(existing: Message, sent: Message) -> Message {
    let was_deleted = existing.deleted;
    let (nonce, seq) = (sent.nonce.clone(), sent.seq);
    let (attachments, previews) = (sent.attachments.clone(), sent.previews.clone());
    let mut merged = merge_duplicate(existing, sent);
    merged.nonce = nonce;
    merged.seq = seq.or(merged.seq);
    // Deleted already: nothing of what was sent comes back. (`merge_duplicate` has emptied it.)
    if !was_deleted {
        merged.attachments = attachments;
        merged.previews = previews;
    }
    merged
}

/// A reaction pill: who reacted with one emoji.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionGroup<'a> {
    pub emoji: &'a str,
    pub author_ids: Vec<&'a ContactId>,
    pub first_at: Millis,
}

/// Grouped by emoji, in the order first used.
pub fn summarize_reactions(reactions: &[Reaction]) -> Vec<ReactionGroup<'_>> {
    let mut by_time: Vec<&Reaction> = reactions.iter().collect();
    by_time.sort_by_key(|r| r.at);
    let mut groups: Vec<ReactionGroup<'_>> = Vec::new();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    for reaction in by_time {
        let at = *places.entry(&reaction.emoji).or_insert(groups.len());
        match groups.get_mut(at) {
            Some(group) => group.author_ids.push(&reaction.author_id),
            None => groups.push(ReactionGroup {
                emoji: &reaction.emoji,
                author_ids: vec![&reaction.author_id],
                first_at: reaction.at,
            }),
        }
    }
    groups
}

/// The id history gave a sticker's image before stickers had a field of their own.
fn is_legacy_sticker_attachment(attachment: &Attachment) -> bool {
    attachment
        .id
        .strip_prefix("history:")
        .and_then(|rest| rest.rsplit_once(":sticker:"))
        .is_some_and(|(chat, number)| {
            !chat.is_empty()
                && !chat.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
        })
}

/// An archive message stored with its sticker as a fake attachment and its body just the emoji.
pub fn has_legacy_history_sticker(message: &Message) -> bool {
    message.sticker.is_none()
        && message.history_cursor.is_some()
        && message.attachments.iter().any(is_legacy_sticker_attachment)
}

/// Upgrades such a row from a fresh mapping of the same archive message: only what was mapped
/// wrong comes from `remapped`.
pub fn upgrade_history_sticker(existing: &mut Message, remapped: &Message) -> bool {
    if !has_legacy_history_sticker(existing) || remapped.sticker.is_none() {
        return false;
    }
    existing.body.clone_from(&remapped.body);
    existing.ranges.clone_from(&remapped.ranges);
    existing.sticker.clone_from(&remapped.sticker);
    existing
        .attachments
        .retain(|a| !is_legacy_sticker_attachment(a));
    true
}
