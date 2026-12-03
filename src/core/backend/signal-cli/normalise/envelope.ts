/**
 * signal-cli envelope → adapter events. Pure: same input, same output.
 *
 * One envelope carries at most one "thing" (a data message, an edit, a sync
 * transcript, a receipt, a typing indicator…), and a data message is either
 * an action on another message (reaction, delete, pin) or visible content.
 * Anything unknown or unsupported (calls, stories) is skipped
 * with a debug log — never an exception.
 */
import {
  directConversationId,
  groupConversationId,
  isSentTime,
  SESSION_RESET_TEXT,
  type ConversationId,
  type MessageStatus,
} from '@/core/domain';
import { isReactionEmoji, stripInvisible } from '@/core/lib';
import type {
  BackendEvents,
  DeletedForMeAttachment,
  DeletedForMeConversation,
  MessageRef,
  ReceiptType,
  SyncedRequestAnswer,
} from '../../types';
import { noteServerReceived } from '../../serverTime';
import { decode } from '../validate';
import {
  addressId,
  wireReceive,
  type WireDataMessage,
  type WireEditMessage,
  type WireEnvelope,
  type WireSyncDeleteForMe,
} from '../wire';
import { buildMessage, systemMessage, toLinkPreviews } from './content';
import { timerSentence } from './directory';
import { toBodyRanges } from './ranges';
import type { AdapterEvent, NormaliseContext } from './types';

/** Typing indicators older than this are dropped (Signal clients expire them after 15 s). */
export const TYPING_STALE_MS = 15_000;

/** signal-cli's `messageRequestResponse` types we act on (UNKNOWN and anything newer are ignored). */
const SYNCED_ANSWERS: ReadonlyMap<string, SyncedRequestAnswer> = new Map([
  ['ACCEPT', 'accept'],
  ['UNBLOCK_AND_ACCEPT', 'unblockAndAccept'],
  ['DELETE', 'delete'],
  ['BLOCK', 'block'],
  ['BLOCK_AND_DELETE', 'blockAndDelete'],
  ['SPAM', 'spam'],
  ['BLOCK_AND_SPAM', 'blockAndSpam'],
]);

/** Server receive time (epoch ms), when the daemon reported one. */
function serverTime(envelope: WireEnvelope): number | undefined {
  const t = envelope.serverReceivedTimestamp;
  return t !== undefined && isSentTime(t) ? t : undefined;
}

/**
 * The same envelope with every sender-supplied time that is not a real
 * sent time (not a positive whole number, or beyond the Date range) replaced by `fallback`. A time like that
 * would otherwise be stored and break every date it is formatted into.
 */
function withValidTimestamps(envelope: WireEnvelope, fallback: number): WireEnvelope {
  const fix = (t: number): number => (isSentTime(t) ? t : fallback);
  const data = (d: WireDataMessage): WireDataMessage =>
    isSentTime(d.timestamp) ? d : { ...d, timestamp: fallback };
  const edit = (e: WireEditMessage): WireEditMessage => ({
    ...e,
    dataMessage: data(e.dataMessage),
  });
  const sent = envelope.syncMessage?.sentMessage;
  const typing = envelope.typingMessage;
  return {
    ...envelope,
    timestamp: fix(envelope.timestamp),
    ...(envelope.dataMessage ? { dataMessage: data(envelope.dataMessage) } : {}),
    ...(envelope.editMessage ? { editMessage: edit(envelope.editMessage) } : {}),
    ...(envelope.syncMessage && sent
      ? {
          syncMessage: {
            ...envelope.syncMessage,
            sentMessage: {
              ...sent,
              ...(sent.dataMessage ? { dataMessage: data(sent.dataMessage) } : {}),
              ...(sent.editMessage ? { editMessage: edit(sent.editMessage) } : {}),
            },
          },
        }
      : {}),
    ...(typing && typing.timestamp !== undefined
      ? { typingMessage: { ...typing, timestamp: fix(typing.timestamp) } }
      : {}),
  };
}

/** Who sent the data message and where it belongs. */
interface Origin {
  authorId: string;
  conversationId: ConversationId;
  /** Our own message from another linked device (sync transcript). */
  own: boolean;
  /** Human name of the author for system texts. */
  actorName: string;
  /** When an own message's disappearing timer starts (see buildMessage). */
  timerStart: number;
  /** When the server got the envelope, if the daemon said. */
  serverAt?: number;
}

/**
 * Parses one SSE `receive` payload (already JSON-decoded) into events.
 * Returns [] for anything we can't or needn't represent.
 */
export function normaliseReceive(payload: unknown, ctx: NormaliseContext): AdapterEvent[] {
  const decoded = decode(wireReceive, payload);
  if (!decoded.ok) {
    ctx.debug('ignored malformed receive payload', decoded.error.message);
    return [];
  }
  if (decoded.issues.length > 0) ctx.debug('lenient decode issues', decoded.issues);
  const { envelope, exception } = decoded.value;
  if (exception) {
    ctx.debug('daemon reported a receive exception', exception);
    const notice = envelope
      ? decryptionFailure(
          withValidTimestamps(envelope, serverTime(envelope) ?? ctx.now),
          exception.type,
          ctx,
        )
      : null;
    if (notice) return [notice];
  }
  if (!envelope) return [];
  return normaliseEnvelope(envelope, ctx);
}

/**
 * An envelope we couldn't decrypt (untrusted identity, broken session…).
 * Dropping it silently would leave an invisible gap in the conversation, so
 * it becomes a system line pointing the user at their phone.
 */
function decryptionFailure(
  envelope: WireEnvelope,
  type: string | undefined,
  ctx: NormaliseContext,
): AdapterEvent | null {
  const hasContent =
    envelope.dataMessage ??
    envelope.editMessage ??
    envelope.syncMessage ??
    envelope.receiptMessage ??
    envelope.typingMessage;
  if (hasContent) return null;
  const raw = addressId(envelope.sourceUuid, envelope.sourceNumber, envelope.source);
  if (!raw || ctx.selfAliases.has(raw)) return null;
  const name = stripInvisible(ctx.nameOf(raw) ?? envelope.sourceName ?? raw).trim() || raw;
  if (type === 'UntrustedIdentityException') {
    // As Signal Desktop words it, with its "View safety number" button. signal-cli
    // holds the message until the user trusts the new key, then delivers it.
    return {
      kind: 'message',
      payload: systemMessage(
        { conversationId: directConversationId(raw), authorId: raw, receivedAt: ctx.now },
        envelope.timestamp,
        `Safety Number with ${name} has changed`,
        'decrypt',
        { kind: 'safety-number', contactId: raw },
      ),
    };
  }
  return {
    kind: 'message',
    payload: systemMessage(
      { conversationId: directConversationId(raw), authorId: raw, receivedAt: ctx.now },
      envelope.timestamp,
      `Couldn't decrypt a message from ${name}. Check the safety number on your phone.`,
      'decrypt',
    ),
  };
}

export function normaliseEnvelope(wire: WireEnvelope, ctx: NormaliseContext): AdapterEvent[] {
  // A time that is not a real one becomes the server's receive time, else ours.
  const envelope = withValidTimestamps(wire, serverTime(wire) ?? ctx.now);
  const rawSource = addressId(envelope.sourceUuid, envelope.sourceNumber, envelope.source);
  if (!rawSource) {
    ctx.debug('ignored envelope without a source', envelope.timestamp);
    return [];
  }
  // Self first (an alias of ours always wins), then fold the id to whichever
  // form is canonical for that peer — see NormaliseContext.resolvePeer.
  const resolve = (id: string): string =>
    ctx.selfAliases.has(id) ? ctx.selfId : ctx.resolvePeer(id);
  const source = resolve(rawSource);
  // Stripped here, once, since the result is interpolated into plain-text
  // system sentences (timerSentence, the group-call line) that no later CSS
  // isolation can protect.
  const nameOf = (id: string, fallback?: string): string =>
    id === ctx.selfId ? 'You' : stripInvisible(ctx.nameOf(id) ?? fallback ?? id).trim() || id;
  // Server time, so a replayed message of the user's own expires on schedule
  // instead of getting a fresh timer from "now".
  const timerStart = Math.min(ctx.now, serverTime(envelope) ?? ctx.now);
  const serverAt = serverTime(envelope);
  const serverAtField = serverAt !== undefined ? { serverAt } : {};

  if (envelope.receiptMessage) {
    const r = envelope.receiptMessage;
    const type: ReceiptType | undefined = r.isRead
      ? 'read'
      : r.isViewed
        ? 'viewed'
        : r.isDelivery
          ? 'delivered'
          : undefined;
    if (!type || r.timestamps.length === 0) return [];
    return [{ kind: 'receipt', payload: { authorId: source, sentAts: r.timestamps, type } }];
  }

  if (envelope.typingMessage) {
    const t = envelope.typingMessage;
    if (source === ctx.selfId) return [];
    // Typing is ephemeral: a replay after reconnect (the daemon re-sends up to
    // 1000 buffered events) must not show people typing minutes ago. The
    // server's receive time is immune to the sender's clock skew; the typing
    // message's own timestamp is the sender's clock and only a last resort.
    const at = serverTime(envelope) ?? t.timestamp ?? envelope.timestamp;
    if (ctx.now - at > TYPING_STALE_MS) return [];
    const conversationId =
      t.groupId !== undefined ? groupConversationId(t.groupId) : directConversationId(source);
    return [
      {
        kind: 'typing',
        payload: { conversationId, authorId: source, typing: t.action.toUpperCase() === 'STARTED' },
      },
    ];
  }

  if (envelope.syncMessage) {
    // Only our own devices send sync messages: from anyone else it is forged
    // or misrouted, and none of it (a transcript, read marks, a request
    // answer, a verification, a delete) is acted on.
    if (source !== ctx.selfId) {
      ctx.debug('ignored a sync message not from us');
      return [];
    }
    const sync = envelope.syncMessage;
    const events: AdapterEvent[] = [];
    const sent = sync.sentMessage;
    if (sent) {
      const destination = addressId(sent.destinationUuid, sent.destinationNumber, sent.destination);
      // No destination and no group ⇒ note to self.
      const peer = destination ? resolve(destination) : ctx.selfId;
      const dataOrEdit = sent.dataMessage ?? sent.editMessage?.dataMessage;
      const groupId = dataOrEdit?.groupInfo?.groupId;
      const origin: Origin = {
        authorId: ctx.selfId,
        conversationId:
          groupId !== undefined ? groupConversationId(groupId) : directConversationId(peer),
        own: true,
        actorName: 'You',
        timerStart,
        ...serverAtField,
      };
      if (sent.editMessage)
        events.push(...fromEdit(sent.editMessage, origin, resolve, serverTime(envelope)));
      if (sent.dataMessage)
        events.push(...fromData(sent.dataMessage, origin, ctx, resolve, nameOf));
    }
    if (sync.readMessages.length > 0) {
      events.push({
        kind: 'readSync',
        payload: {
          // The sync message's own timestamp is when the other device sent it, i.e. read.
          readAt: envelope.timestamp,
          messages: sync.readMessages.flatMap((r) => {
            const author = addressId(r.senderUuid, r.senderNumber, r.sender);
            return author ? [{ authorId: resolve(author), sentAt: r.timestamp }] : [];
          }),
        },
      });
    }
    if (sync.deleteForMe) {
      const deleted = deleteForMeEvent(sync.deleteForMe, resolve);
      if (deleted) events.push({ kind: 'deleteForMe', payload: { ...deleted, ...serverAtField } });
      else ctx.debug('ignored a synced delete', 'nothing to apply');
    }
    const answer = sync.messageRequestResponse;
    if (answer) {
      const kind = SYNCED_ANSWERS.get(answer.type ?? '');
      const person = addressId(answer.threadAci, answer.threadE164);
      const target = answer.groupId
        ? groupConversationId(answer.groupId)
        : person !== undefined
          ? directConversationId(resolve(person))
          : undefined;
      // A person named by both ACI and number may be stored under the number.
      const byNumber =
        !answer.groupId && answer.threadAci !== undefined && answer.threadE164 !== undefined
          ? directConversationId(resolve(answer.threadE164))
          : undefined;
      if (kind && target) {
        events.push({
          kind: 'messageRequestResponse',
          payload: {
            conversationId: target,
            ...(byNumber !== undefined && byNumber !== target ? { alsoKnownAs: byNumber } : {}),
            answer: kind,
            at: envelope.timestamp,
          },
        });
      } else
        ctx.debug('ignored a synced message request answer', kind ? 'no target' : 'unknown type');
    }
    const verified = sync.verified;
    if (verified) {
      const who = addressId(verified.destinationAci, verified.destinationNumber);
      const state = verified.state;
      if (
        who !== undefined &&
        (state === 'VERIFIED' || state === 'DEFAULT' || state === 'UNVERIFIED')
      ) {
        events.push({
          kind: 'identityVerified',
          payload: {
            contactId: resolve(who),
            verified: state === 'VERIFIED',
            at: envelope.timestamp,
          },
        });
      } else
        ctx.debug(
          'ignored a synced verification',
          who === undefined ? 'no target' : 'unknown state',
        );
    }
    // Right after linking, signal-cli is still receiving the contacts/groups
    // sync it requested from the phone automatically; CONTACTS_SYNC and
    // GROUPS_SYNC (and a non-empty block list) are the daemon's signal that
    // there's fresh directory data to re-list, bypassing the cache TTL.
    if (
      sync.type === 'CONTACTS_SYNC' ||
      sync.type === 'GROUPS_SYNC' ||
      sync.blockedNumbers.length > 0 ||
      sync.blockedGroupIds.length > 0
    ) {
      events.push({ kind: 'contactsChanged' });
    }
    if (events.length === 0) {
      ctx.debug('unrecognised sync message', Object.keys(sync));
      // The type (when it has one) tells the directory whether it has already reacted to this kind.
      events.push({
        kind: 'directoryHint',
        ...(sync.type ? { syncType: sync.type.slice(0, 64) } : {}),
      });
    }
    return events;
  }

  const data = envelope.dataMessage ?? envelope.editMessage?.dataMessage;
  if (data) {
    const groupId = data.groupInfo?.groupId;
    const origin: Origin = {
      authorId: source,
      conversationId:
        groupId !== undefined ? groupConversationId(groupId) : directConversationId(source),
      own: source === ctx.selfId,
      actorName: nameOf(source, envelope.sourceName),
      timerStart,
      ...serverAtField,
    };
    if (envelope.editMessage)
      return fromEdit(envelope.editMessage, origin, resolve, serverTime(envelope));
    return fromData(data, origin, ctx, resolve, nameOf);
  }

  if (envelope.callMessage !== undefined) ctx.debug('ignored call message');
  else if (envelope.storyMessage !== undefined) ctx.debug('ignored story');
  else ctx.debug('ignored empty envelope', envelope.timestamp);
  return [];
}

/**
 * A service id as signal-cli prints it (a PNI carries a `PNI:` prefix),
 * as the plain uuid every other sender or peer id arrives as, so it folds
 * to the same local id.
 */
const plainServiceId = (id: string): string => (id.startsWith('PNI:') ? id.slice(4) : id);

/**
 * The conversation a "delete for me" names, in Snowdrop's ids (the same
 * folding as any other sender or peer); undefined when it names none.
 */
function deletedConversationId(
  c: {
    threadServiceId?: string | undefined;
    threadE164?: string | undefined;
    threadGroupId?: string | undefined;
  },
  resolve: (id: string) => string,
): ConversationId | undefined {
  if (c.threadGroupId) return groupConversationId(c.threadGroupId);
  const person = c.threadServiceId ? plainServiceId(c.threadServiceId) : c.threadE164;
  return person ? directConversationId(resolve(person)) : undefined;
}

/** A message a "delete for me" names, as author and sent time; undefined without an author. */
function deletedMessageRef(
  m: {
    authorServiceId?: string | undefined;
    authorE164?: string | undefined;
    sentTimestamp: number;
  },
  resolve: (id: string) => string,
): MessageRef | undefined {
  const author = m.authorServiceId ? plainServiceId(m.authorServiceId) : m.authorE164;
  return author ? { authorId: resolve(author), sentAt: m.sentTimestamp } : undefined;
}

/**
 * A synced "delete for me" as one event: the single messages, and the chats
 * cleared (a "local only" delete is a full delete that names no message).
 * Entries naming no chat or message are dropped; null when nothing is left.
 */
function deleteForMeEvent(
  deleted: WireSyncDeleteForMe,
  resolve: (id: string) => string,
): BackendEvents['deleteForMe'] | null {
  const refs = (list: readonly Parameters<typeof deletedMessageRef>[0][]): MessageRef[] =>
    list.flatMap((m) => deletedMessageRef(m, resolve) ?? []);
  const messages = deleted.messageDeletes.flatMap((d) => {
    const conversationId = d.conversation && deletedConversationId(d.conversation, resolve);
    return conversationId ? refs(d.messages).map((ref) => ({ ...ref, conversationId })) : [];
  });
  const conversations: DeletedForMeConversation[] = [
    ...deleted.conversationDeletes.flatMap((d) => {
      const conversationId = d.conversation && deletedConversationId(d.conversation, resolve);
      if (!conversationId) return [];
      return [
        {
          conversationId,
          mostRecent: refs(d.mostRecentMessages),
          mostRecentNonExpiring: refs(d.mostRecentNonExpiringMessages),
          isFullDelete: d.isFullDelete === true,
        },
      ];
    }),
    ...deleted.localOnlyConversationDeletes.flatMap((d) => {
      const conversationId = d.conversation && deletedConversationId(d.conversation, resolve);
      return conversationId
        ? [{ conversationId, mostRecent: [], mostRecentNonExpiring: [], isFullDelete: true }]
        : [];
    }),
  ];
  const attachments: DeletedForMeAttachment[] = deleted.attachmentDeletes.flatMap((d) => {
    const conversationId = d.conversation && deletedConversationId(d.conversation, resolve);
    const ref = d.targetMessage && deletedMessageRef(d.targetMessage, resolve);
    // Naming no attachment, nor the message it was on, there is nothing to find.
    if (!conversationId || !ref) return [];
    const named = {
      ...(d.clientUuid ? { clientUuid: d.clientUuid } : {}),
      ...(d.fallbackDigest ? { digest: d.fallbackDigest } : {}),
      ...(d.fallbackPlaintextHash ? { plaintextHash: d.fallbackPlaintextHash } : {}),
    };
    return Object.keys(named).length > 0 ? [{ ...ref, conversationId, ...named }] : [];
  });
  return messages.length > 0 || conversations.length > 0 || attachments.length > 0
    ? { messages, conversations, ...(attachments.length > 0 ? { attachments } : {}) }
    : null;
}

function fromEdit(
  edit: WireEditMessage,
  origin: Origin,
  resolve: (id: string) => string,
  serverAt: number | undefined,
): AdapterEvent[] {
  const data = edit.dataMessage;
  const body = data.message ?? '';
  const ranges = toBodyRanges(body, data.textStyles, data.mentions).map((r) =>
    r.mentionId === undefined ? r : { ...r, mentionId: resolve(r.mentionId) },
  );
  const previews = toLinkPreviews(
    data.previews,
    (i) => `${origin.authorId}:${data.timestamp}:preview:${i}`,
  );
  return [
    {
      kind: 'messageEdited',
      payload: {
        conversationId: origin.conversationId,
        authorId: origin.authorId,
        targetSentAt: edit.targetSentTimestamp,
        body,
        ranges,
        editedAt: data.timestamp,
        ...(serverAt !== undefined ? { serverAt } : {}),
        ...(previews.length > 0 ? { previews } : {}),
      },
    },
  ];
}

function fromData(
  data: WireDataMessage,
  origin: Origin,
  ctx: NormaliseContext,
  resolve: (id: string) => string,
  nameOf: (id: string, fallback?: string) => string,
): AdapterEvent[] {
  const { conversationId, authorId } = origin;
  const target = (t: {
    targetAuthor: string | undefined;
    targetAuthorNumber: string | undefined;
    targetAuthorUuid: string | undefined;
  }): string | undefined => {
    const id = addressId(t.targetAuthorUuid, t.targetAuthorNumber, t.targetAuthor);
    return id === undefined ? undefined : resolve(id);
  };

  if (data.reaction) {
    const r = data.reaction;
    const targetAuthorId = target(r);
    if (!targetAuthorId) return [];
    // A reaction is one emoji; free text from a sender is dropped.
    if (!isReactionEmoji(r.emoji)) {
      ctx.debug('ignored a reaction that is not a single emoji');
      return [];
    }
    return [
      {
        kind: 'reaction',
        payload: {
          conversationId,
          targetAuthorId,
          targetSentAt: r.targetSentTimestamp,
          reaction: { emoji: r.emoji, authorId, at: data.timestamp },
          remove: r.isRemove,
          ...(origin.serverAt !== undefined ? { serverAt: origin.serverAt } : {}),
        },
      },
    ];
  }

  if (data.remoteDelete) {
    return [
      {
        kind: 'messageDeleted',
        payload: { conversationId, authorId, targetSentAt: data.remoteDelete.timestamp },
      },
    ];
  }

  if (data.adminDelete) {
    const targetAuthorId = target(data.adminDelete);
    if (!targetAuthorId) return [];
    return [
      {
        kind: 'messageDeleted',
        payload: {
          conversationId,
          authorId: targetAuthorId,
          targetSentAt: data.adminDelete.targetSentTimestamp,
          deletedBy: authorId,
        },
      },
    ];
  }

  const pin = data.pinMessage ?? data.unpinMessage;
  if (pin) {
    const targetAuthorId = target(pin);
    if (!targetAuthorId) return [];
    return [
      {
        kind: 'messagePinned',
        payload: {
          conversationId,
          targetAuthorId,
          targetSentAt: pin.targetSentTimestamp,
          pinned: data.pinMessage !== undefined,
          by: authorId,
          at: data.timestamp,
        },
      },
    ];
  }

  if (data.pollVote) {
    const v = data.pollVote;
    const targetAuthorId = target({
      targetAuthor: v.author,
      targetAuthorNumber: v.authorNumber,
      targetAuthorUuid: v.authorUuid,
    });
    if (!targetAuthorId) return [];
    return [
      {
        kind: 'pollVote',
        payload: {
          conversationId,
          targetAuthorId,
          targetSentAt: v.targetSentTimestamp,
          voterId: authorId,
          // A repeated index would count one choice twice.
          optionIndexes: [...new Set(v.optionIndexes)],
          voteCount: v.voteCount,
          at: data.timestamp,
          ...(origin.serverAt !== undefined ? { serverAt: origin.serverAt } : {}),
        },
      },
    ];
  }

  if (data.pollTerminate) {
    return [
      {
        kind: 'pollTerminate',
        payload: {
          conversationId,
          authorId,
          targetSentAt: data.pollTerminate.targetSentTimestamp,
          at: data.timestamp,
          ...(origin.serverAt !== undefined ? { serverAt: origin.serverAt } : {}),
        },
      },
    ];
  }

  const events: AdapterEvent[] = [];
  const meta = { conversationId, authorId, receivedAt: ctx.now };

  if (data.groupInfo?.type === 'UPDATE') {
    // What changed (title, members, timer…) is only knowable by re-listing
    // the group; the backend diffs and writes the system line. Emitting a
    // timer line here too would collide on the same (author, sentAt) id.
    events.push({
      kind: 'groupChanged',
      groupId: data.groupInfo.groupId,
      conversationId,
      actorId: authorId,
      sentAt: data.timestamp,
    });
    const hasContent =
      (data.message ?? '') !== '' || data.attachments.length > 0 || data.quote !== undefined;
    if (!hasContent) return events;
  } else if (data.isExpirationUpdate) {
    const seconds = data.expiresInSeconds ?? 0;
    events.push({ kind: 'expirationChanged', conversationId, seconds });
    const text = timerSentence(origin.actorName, seconds);
    events.push({ kind: 'message', payload: systemMessage(meta, data.timestamp, text, 'timer') });
    // Expiration updates carry no content of their own.
    return events;
  }

  if (data.groupCallUpdate !== undefined) {
    const text = `${nameOf(authorId, origin.actorName)} started a group call.`;
    events.push({ kind: 'message', payload: systemMessage(meta, data.timestamp, text, 'call') });
    return events;
  }

  // A reset of the secure session with this person: Desktop's "Secure session reset" line.
  if (data.isEndSession === true && !data.groupInfo) {
    events.push({
      kind: 'message',
      payload: systemMessage(meta, data.timestamp, SESSION_RESET_TEXT, 'end-session'),
    });
    return events;
  }

  const status: MessageStatus = origin.own ? 'sent' : 'read';
  const message = buildMessage(data, {
    ...meta,
    status,
    resolveId: resolve,
    own: origin.own,
    timerStart: origin.timerStart,
  });
  if (message) {
    noteServerReceived(message, origin.serverAt);
    events.push({ kind: 'message', payload: message });
  } else if (events.length === 0) ctx.debug('ignored data message without content', data.timestamp);
  return events;
}
