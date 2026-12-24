/**
 * Pure, immutable message transitions shared by the sync engine, the send
 * pipeline and the mock backend, so every layer applies protocol semantics
 * identically.
 */
import type {
  Attachment,
  BodyRange,
  LinkPreview,
  Message,
  MessageStatus,
  Reaction,
  RecipientReceipt,
  SentCustomEmoji,
} from './types';
import { MAX_REACTIONS_PER_MESSAGE } from './limits';
import { mergePolls } from './poll';

/** Signal allows one reaction per author per message; a new one replaces the old. */
export function applyReaction(
  reactions: readonly Reaction[],
  reaction: Reaction,
  remove: boolean,
): Reaction[] {
  const others = reactions.filter((r) => r.authorId !== reaction.authorId);
  const existing = reactions.find((r) => r.authorId === reaction.authorId);
  // A replayed or late older reaction (or removal) must not undo a newer one.
  if (existing && reaction.at < existing.at) return [...reactions];
  if (remove) {
    // Only remove if the emoji matches, otherwise a late "remove" could wipe a newer reaction.
    return existing && existing.emoji !== reaction.emoji ? [...reactions] : others;
  }
  // Past the bound a new author's reaction is not kept (a replacement always is).
  if (others.length >= MAX_REACTIONS_PER_MESSAGE && others.length === reactions.length)
    return [...reactions];
  return [...others, reaction];
}

/** `message` with `reaction` added or removed (`applyReaction`), remembering a removal. */
export function reactTo(message: Message, reaction: Reaction, remove: boolean): Message {
  const reactions = applyReaction(message.reactions, reaction, remove);
  const next = { ...message, reactions };
  const removed = remove && reactions.length < message.reactions.length;
  if (!removed) return next;
  const others = (message.reactionRemovals ?? []).filter((r) => r.authorId !== reaction.authorId);
  next.reactionRemovals = [...others, { authorId: reaction.authorId, at: reaction.at }].slice(
    -MAX_REACTIONS_PER_MESSAGE,
  );
  return next;
}

/** The history archive a message's cursor points into (`<archive>:<position>`). */
const archiveOf = (message: Message): string | undefined =>
  message.historyCursor?.slice(0, message.historyCursor.lastIndexOf(':'));

/**
 * The stored reactions plus what another archive's copy knows: what was reacted while this computer
 * was not linked. The newer of the two per person, and nothing removed since.
 */
function archivedReactions(existing: Message, incoming: Message): Reaction[] {
  const archive = archiveOf(incoming);
  if (archive === undefined || archive === archiveOf(existing)) return existing.reactions;
  return incoming.reactions.reduce((reactions, reaction) => {
    const removed = existing.reactionRemovals?.find((r) => r.authorId === reaction.authorId);
    return removed && reaction.at <= removed.at
      ? reactions
      : applyReaction(reactions, reaction, false);
  }, existing.reactions);
}

const STATUS_RANK: Record<MessageStatus, number> = {
  failed: -1,
  pending: 0,
  sent: 1,
  delivered: 2,
  read: 3,
};

/** Receipts may arrive out of order; status only ever moves forward. */
export function advanceStatus(current: MessageStatus, next: MessageStatus): MessageStatus {
  return STATUS_RANK[next] > STATUS_RANK[current] ? next : current;
}

const RECIPIENT_RANK: Record<RecipientReceipt['status'], number> = { delivered: 1, read: 2 };

/**
 * Records one recipient's receipt for an outgoing message (Message details'
 * "Read by" / "Delivered to"). Like `advanceStatus`, a recipient's own state
 * only ever moves forward — a `delivered` that arrives after a `read` (a
 * stale retry, or events out of order) is dropped rather than downgrading
 * them back to "delivered to".
 */
export function applyRecipientReceipt(
  receipts: Message['receipts'],
  recipientId: string,
  status: RecipientReceipt['status'],
  at: number,
): Message['receipts'] {
  const existing = receipts?.[recipientId];
  if (existing && RECIPIENT_RANK[existing.status] >= RECIPIENT_RANK[status]) return receipts;
  return { ...receipts, [recipientId]: { status, at } };
}

/** Folds every entry of `incoming` into `existing`, each through `applyRecipientReceipt`. */
export function mergeReceipts(
  existing: Message['receipts'],
  incoming: Message['receipts'],
): Message['receipts'] {
  if (!incoming) return existing;
  let merged = existing;
  for (const [recipientId, r] of Object.entries(incoming)) {
    merged = applyRecipientReceipt(merged, recipientId, r.status, r.at);
  }
  return merged;
}

/**
 * Applies an edit. Edits can arrive out of order (retries, multiple devices),
 * so one that isn't newer than what we already show is ignored — otherwise
 * the message could end on stale text.
 */
export function applyEdit(
  message: Message,
  edit: {
    body: string;
    ranges: BodyRange[];
    editedAt: number;
    previews?: LinkPreview[];
    /** The emoji the edited own message is sent with; absent keeps what the message had. */
    sentEmoji?: SentCustomEmoji[];
  },
): Message {
  if (message.deleted) return message;
  if (message.editedAt !== undefined && edit.editedAt <= message.editedAt) return message;
  // signal-cli rebuilds the whole data message for an edit, so the preview
  // is replaced wholesale too (absent on the edit ⇒ no preview any more).
  const { previews: _previews, sentEmoji: _sentEmoji, ...rest } = message;
  const sentEmoji = edit.sentEmoji ?? message.sentEmoji;
  return {
    ...rest,
    ...(sentEmoji ? { sentEmoji } : {}),
    body: edit.body,
    ranges: edit.ranges,
    edits: (message.edits ?? 0) + 1,
    editedAt: edit.editedAt,
    ...(edit.previews && edit.previews.length > 0 ? { previews: edit.previews } : {}),
  };
}

/**
 * Remote delete: keep the row (so the timeline doesn't shift) but drop
 * content. `deletedBy` is set for admin deletes (someone other than the author).
 */
export function applyDelete(message: Message, deletedBy?: string): Message {
  const {
    quote: _quote,
    pinned: _pinned,
    sticker: _sticker,
    poll: _poll,
    previews: _previews,
    customEmoji: _customEmoji,
    unshownAttachmentIds: _unshownAttachmentIds,
    sentEmoji: _sentEmoji,
    failedRecipients: _failedRecipients,
    ...rest
  } = message;
  const out: Message = {
    ...rest,
    deleted: true,
    body: '',
    ranges: [],
    attachments: [],
    reactions: [],
  };
  if (deletedBy !== undefined && deletedBy !== message.authorId) out.deletedBy = deletedBy;
  return out;
}

/**
 * A copy that carries a history cursor was just read from the phone's archive. Its cursor and its
 * archive attachment ids replace stored ones: those name an archive, and linking again replaces it.
 */
function repointHistory(existing: Message, incoming: Message): Partial<Message> {
  if (incoming.historyCursor === undefined) return {};
  const file = (stored: Attachment, fresh: Attachment | undefined): Attachment =>
    stored.id.startsWith('history:') && fresh?.id.startsWith('history:')
      ? { ...stored, id: fresh.id }
      : stored;
  return {
    historyCursor: incoming.historyCursor,
    attachments: existing.attachments.map((a, i) => file(a, incoming.attachments[i])),
    ...(existing.previews
      ? {
          previews: existing.previews.map((p, i) =>
            p.image ? { ...p, image: file(p.image, incoming.previews?.[i]?.image) } : p,
          ),
        }
      : {}),
  };
}

/**
 * Merges a message we already have with a re-delivery of it (duplicate
 * envelope, sync echo of our own send, backfilled history). The stored copy
 * wins for everything later events mutate — edits, reactions, deletion,
 * pinning, local seq — and delivery status only ever advances.
 */
export function mergeDuplicate(existing: Message, incoming: Message): Message {
  const receipts = mergeReceipts(existing.receipts, incoming.receipts);
  const merged: Message = {
    ...incoming,
    ...existing,
    ...repointHistory(existing, incoming),
    status: advanceStatus(existing.status, incoming.status),
    ...(receipts ? { receipts } : {}),
  };
  // A countdown that already runs is not "after reading" any more, whichever copy says so.
  if (merged.expiresAt !== undefined) delete merged.expiresAfterReadMs;
  // Deleted for everyone, by either copy (the archive records a delete we were not here to
  // receive): the other one still carries the content, and none of it may stay or come back.
  if (existing.deleted || incoming.deleted) return applyDelete(merged, merged.deletedBy);
  merged.reactions = archivedReactions(existing, incoming);
  // Votes and the end of a poll accumulate from every copy, wherever they came from.
  if (existing.poll && incoming.poll) merged.poll = mergePolls(existing.poll, incoming.poll);
  // A newer edit carried by the incoming copy still applies.
  if (
    incoming.editedAt !== undefined &&
    (existing.editedAt === undefined || incoming.editedAt > existing.editedAt)
  ) {
    merged.body = incoming.body;
    merged.ranges = incoming.ranges;
    merged.editedAt = incoming.editedAt;
    merged.edits = Math.max(existing.edits ?? 0, incoming.edits ?? 0);
  }
  return merged;
}

/**
 * Merge for `MessageRepository.commitOutgoing`: `final` is our own send's
 * authoritative result — its reserved seq (so the message keeps the spot the
 * optimistic row held, however long the round trip took), its nonce, and
 * attachment/preview fields already reconciled by `withLocalUrls`/
 * `finalPreview`. If a sync-transcript echo of our own send created the row
 * first, plain `mergeDuplicate` would let *that* row's independently-
 * allocated seq, attachments and preview win instead, moving the message in
 * the timeline and dropping the local preview. Everything else a duplicate
 * delivery should still keep — edits, reactions, deletion, pinning, and the
 * max of both statuses — still comes from `mergeDuplicate`, unchanged for
 * every other caller.
 */
export function mergeOutgoingCommit(existing: Message, final: Message): Message {
  const merged = mergeDuplicate(existing, final);
  const { nonce: _nonce, previews: _previews, ...rest } = merged;
  if (existing.deleted) {
    // Deleted for everyone already (a sync echo, then the delete): nothing of
    // the content `final` carries may come back; only our place in the timeline does.
    const {
      customEmoji: _emoji,
      unshownAttachmentIds: _unshown,
      sentEmoji: _sent,
      failedRecipients: _failed,
      ...kept
    } = rest;
    return {
      ...kept,
      attachments: [],
      ...(final.nonce === undefined ? {} : { nonce: final.nonce }),
      ...(final.seq === undefined ? {} : { seq: final.seq }),
    };
  }
  return {
    ...rest,
    attachments: final.attachments,
    ...(final.previews ? { previews: final.previews } : {}),
    ...(final.nonce === undefined ? {} : { nonce: final.nonce }),
    ...(final.seq === undefined ? {} : { seq: final.seq }),
  };
}

/** Summarises reactions into pills: emoji → authors, in first-seen order. */
export function summarizeReactions(
  reactions: readonly Reaction[],
): { emoji: string; authorIds: string[]; firstAt: number }[] {
  const byEmoji = new Map<string, { emoji: string; authorIds: string[]; firstAt: number }>();
  for (const r of [...reactions].sort((a, b) => a.at - b.at)) {
    const entry = byEmoji.get(r.emoji);
    if (entry) entry.authorIds.push(r.authorId);
    else byEmoji.set(r.emoji, { emoji: r.emoji, authorIds: [r.authorId], firstAt: r.at });
  }
  return [...byEmoji.values()];
}

const OLD_HISTORY_STICKER_ATTACHMENT = /^history:.+:sticker:\d+$/u;

/**
 * A history message stored before stickers had their own field: its sticker
 * image is a fake `history:…:sticker:N` attachment and its body just the
 * emoji. Only archive messages (those with a `historyCursor`) can be fixed.
 */
export function hasLegacyHistorySticker(message: Message): boolean {
  return (
    message.sticker === undefined &&
    message.historyCursor !== undefined &&
    message.attachments.some((a) => OLD_HISTORY_STICKER_ATTACHMENT.test(a.id))
  );
}

/**
 * Merge for upgrading a {@link hasLegacyHistorySticker} row from a fresh
 * archive mapping of the same message: only the content the old mapper got
 * wrong (the sticker itself, its body text and the fake image attachment)
 * comes from `remapped`; everything local — seq, reactions, receipts,
 * status, read/expiry state, pinning, deletion — stays the stored copy's.
 * A row that is already upgraded (or isn't a sticker) is returned as is.
 */
export function upgradeHistorySticker(existing: Message, remapped: Message): Message {
  if (!hasLegacyHistorySticker(existing) || remapped.sticker === undefined) return existing;
  return {
    ...existing,
    body: remapped.body,
    ranges: remapped.ranges,
    sticker: remapped.sticker,
    attachments: existing.attachments.filter((a) => !OLD_HISTORY_STICKER_ATTACHMENT.test(a.id)),
  };
}
