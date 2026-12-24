import {
  capMessage,
  MAX_ATTACHMENTS,
  MAX_BODY_RANGES,
  MAX_RECEIVED_PREVIEWS,
  MAX_RECEIVED_QUOTE_ATTACHMENTS,
  MAX_REACTIONS_PER_MESSAGE,
  messageId,
  systemMessageId,
  TEXT_STYLES,
  type Attachment,
  type BodyRange,
  type LinkPreview,
  type Message,
  type MessageStatus,
  type PollContent,
  type PollVote,
  type Quote,
  type Reaction,
  type TextStyle,
} from '@/core/domain';
import { isReactionEmoji } from '@/core/lib';
import { isRecord, MAX_EXPIRE_SECONDS } from '../validate';
import { backupUuid, type BackupDirectory } from './directory';
import { additionalContent, clean } from './content';
import {
  decimal,
  record,
  records,
  sentTime,
  text,
  timestamp,
  uint32,
  type BackupRecord,
} from './wire';

function bodyRanges(value: BackupRecord): BodyRange[] {
  const body = text(value.body);
  const out = records(value.bodyRanges).flatMap((range): BodyRange[] => {
    const start = uint32(range.start ?? 0);
    const length = uint32(range.length);
    if (start === undefined || !length || start + length > body.length) return [];
    const mentionId = backupUuid(range.mentionAci);
    if (mentionId) return [{ start, length, mentionId }];
    const style = text(range.style).toLowerCase() as TextStyle;
    return TEXT_STYLES.includes(style) ? [{ start, length, style }] : [];
  });
  // Mentions first, like live messages: a hostile archive can't push them out.
  const mentions = out.filter((r) => r.mentionId !== undefined);
  const styles = out.filter((r) => r.mentionId === undefined);
  return out.length <= MAX_BODY_RANGES
    ? out
    : [...mentions, ...styles]
        .slice(0, MAX_BODY_RANGES)
        .sort((a, b) => a.start - b.start || b.length - a.length);
}

/** A time from the archive, or `fallback` when it is not a real sent time (see DECISIONS V21). */
function validTime(value: unknown, fallback: number): number {
  return sentTime(value) ?? fallback;
}

/** Only single-emoji reactions, at most one per member and a bounded count, as on the live path. */
function reactions(value: unknown, directory: BackupDirectory, now: number): Reaction[] {
  return records(value)
    .flatMap((reaction) => {
      const authorId = directory.author(decimal(reaction.authorId));
      const emoji = text(reaction.emoji);
      return authorId && isReactionEmoji(emoji)
        ? [{ authorId, emoji, at: validTime(reaction.sentTimestamp, now) }]
        : [];
    })
    .slice(0, MAX_REACTIONS_PER_MESSAGE);
}

function quote(value: unknown, directory: BackupDirectory): Quote | undefined {
  if (!isRecord(value) || value.targetSentTimestamp === undefined) return undefined;
  const authorId = directory.author(decimal(value.authorId));
  const sentAt = sentTime(value.targetSentTimestamp);
  if (!authorId || sentAt === undefined) return undefined;
  const body = record(value.text);
  // View-once quotes must never expose thumbnails or captions from old archives.
  if (value.type === 'VIEW_ONCE') {
    return { authorId, sentAt, text: 'View-once media' };
  }
  return {
    authorId,
    sentAt,
    text: text(body.body),
    ranges: bodyRanges(body),
    attachments: records(value.attachments)
      .slice(0, MAX_RECEIVED_QUOTE_ATTACHMENTS)
      .map((attachment) => ({
        contentType: text(attachment.contentType) || 'application/octet-stream',
        ...(clean(attachment.fileName) ? { fileName: clean(attachment.fileName) } : {}),
      })),
  };
}

/**
 * `MessageAttachment.flag` (Backups.proto): protobuf JSON spells the enum by name; a bare number
 * is accepted too (VOICE_MESSAGE = 1).
 */
function isVoiceFlag(flag: unknown): boolean {
  return flag === 'VOICE_MESSAGE' || flag === 1;
}

/** Only display metadata crosses into the domain; download keys stay in signal-cli. */
function attachment(
  pointer: BackupRecord,
  id: string,
  flag?: unknown,
  clientUuid?: unknown,
): Attachment {
  const result: Attachment = {
    id,
    contentType: text(pointer.contentType) || 'application/octet-stream',
  };
  if (isVoiceFlag(flag)) result.voiceNote = true;
  // Also used as an `<a download>` name, which CSS isolation can't protect.
  if (clean(pointer.fileName)) result.fileName = clean(pointer.fileName);
  if (text(pointer.blurHash)) result.blurhash = text(pointer.blurHash);
  // What a synced single-attachment delete names it by (base64, as the live attachments carry them).
  if (text(clientUuid)) result.clientUuid = text(clientUuid);
  const digest = text(record(pointer.locatorInfo).encryptedDigest);
  if (digest) result.digest = digest;
  const size = uint32(record(pointer.locatorInfo).size);
  const width = uint32(pointer.width);
  const height = uint32(pointer.height);
  if (size !== undefined) result.size = size;
  if (width) result.width = width;
  if (height) result.height = height;
  return result;
}

/** `StandardMessage.linkPreview` (Backups.proto): url, title?, image? (FilePointer), description?. */
function linkPreviews(value: unknown, archiveId: string, cursor: string): LinkPreview[] {
  return records(value)
    .flatMap((entry, index): LinkPreview[] => {
      const url = text(entry.url);
      if (!url) return [];
      const preview: LinkPreview = { url };
      if (clean(entry.title)) preview.title = clean(entry.title);
      if (clean(entry.description)) preview.description = clean(entry.description);
      if (isRecord(entry.image)) {
        preview.image = attachment(entry.image, `history:${archiveId}:${cursor}:preview:${index}`);
      }
      return [preview];
    })
    .slice(0, MAX_RECEIVED_PREVIEWS);
}

/**
 * A `Poll` with its votes. The archive lists each option's voters; a voter's
 * answer is every option they appear under, and `voteCount` (the same on all
 * of their entries) orders it against votes that arrive live afterwards.
 */
function backupPoll(poll: BackupRecord, directory: BackupDirectory): PollContent {
  const options = records(poll.options);
  const byVoter = new Map<string, PollVote>();
  options.forEach((option, index) => {
    for (const vote of records(option.votes)) {
      const voterId = directory.author(decimal(vote.voterId));
      if (!voterId) continue;
      const entry = byVoter.get(voterId) ?? { voterId, optionIndexes: [], voteCount: 0, at: 0 };
      entry.optionIndexes.push(index);
      entry.voteCount = Math.max(entry.voteCount, uint32(vote.voteCount, 0) ?? 0);
      byVoter.set(voterId, entry);
    }
  });
  return {
    question: clean(poll.question),
    options: options.map((option) => clean(option.option)),
    allowMultiple: poll.allowMultiple === true,
    ...(poll.hasEnded === true ? { ended: true } : {}),
    // A single-choice poll with several entries for one voter is not a vote Signal would accept.
    votes: [...byVoter.values()].filter(
      (v) => poll.allowMultiple === true || v.optionIndexes.length <= 1,
    ),
  };
}

function status(item: BackupRecord): MessageStatus {
  if (!isRecord(item.outgoing)) return 'read';
  const statuses = records(item.outgoing.sendStatus);
  if (statuses.some((entry) => isRecord(entry.read) || isRecord(entry.viewed))) return 'read';
  if (statuses.some((entry) => isRecord(entry.delivered))) return 'delivered';
  if (statuses.some((entry) => isRecord(entry.sent))) return 'sent';
  if (statuses.some((entry) => isRecord(entry.failed))) return 'failed';
  return 'pending'; // This is display state only; imported messages never enter the outbox.
}

export interface BackupMessageInput {
  archiveId: string;
  cursor: string;
  item: BackupRecord;
  directory: BackupDirectory;
  now: number;
}

/** Convert a current ChatItem; revisions supply identity, never resurrected content. */
export function backupMessage(input: BackupMessageInput): Message | null {
  const message = readChatItem(input);
  return message && capMessage(message);
}

function readChatItem({
  archiveId,
  cursor,
  item,
  directory,
  now,
}: BackupMessageInput): Message | null {
  if (!isRecord(item.incoming) && !isRecord(item.outgoing) && !isRecord(item.directionless))
    return null;
  const conversation = directory.conversation(decimal(item.chatId));
  const authorId = directory.author(decimal(item.authorId));
  if (!conversation || !authorId) return null;
  const revisions = records(item.revisions);
  const original = revisions[0] ?? item;
  // A time beyond the Date range is replaced by the receive time, else now.
  const receivedValid = sentTime(record(original.incoming ?? original.outgoing).dateReceived);
  const sentAt = validTime(original.dateSent, receivedValid ?? now);
  const receivedAt = receivedValid ?? sentAt;
  // A timer is at most what the protocol can carry (a uint32 of seconds), never negative.
  const duration = Math.min(Math.max(timestamp(item.expiresInMs), 0), MAX_EXPIRE_SECONDS * 1000);
  const start = timestamp(item.expireStartDate);
  const expiresAt = duration && start ? start + duration : undefined;
  if (expiresAt !== undefined && (!Number.isSafeInteger(expiresAt) || expiresAt <= now))
    return null;
  const message: Message = {
    id: messageId(authorId, sentAt),
    conversationId: conversation.id,
    authorId,
    sentAt,
    receivedAt,
    body: '',
    ranges: [],
    attachments: [],
    reactions: [],
    status: status(item),
    kind: 'normal',
    // Unset fields are left out of the archive's JSON: unread is anything but `true`.
    ...(isRecord(item.incoming) && item.incoming.read !== true
      ? { phoneUnread: true as const }
      : {}),
    historyCursor: `${archiveId}:${cursor}`,
    ...(expiresAt !== undefined ? { expiresAt } : {}),
    ...(duration && !start ? { expiresAfterReadMs: duration } : {}),
  };
  if (isRecord(item.remoteDeletedMessage) || isRecord(item.adminDeletedMessage)) {
    message.deleted = true;
    const deletedBy = directory.author(decimal(record(item.adminDeletedMessage).adminId));
    if (deletedBy) message.deletedBy = deletedBy;
    return message;
  }
  if (isRecord(item.viewOnceMessage)) {
    message.body = 'View-once media — open it on your phone.';
    message.reactions = reactions(item.viewOnceMessage.reactions, directory, now);
    return message;
  }
  if (!isRecord(item.standardMessage)) {
    const content = additionalContent(item);
    if (!content) return null;
    message.body = content.body;
    message.reactions = reactions(content.reactions, directory, now);
    if (content.formattedText) message.ranges = bodyRanges(content.formattedText);
    if (content.sticker) {
      message.sticker = {
        packId: content.sticker.packId,
        stickerId: content.sticker.stickerId,
        ...(content.sticker.emoji ? { emoji: content.sticker.emoji } : {}),
        ...(content.sticker.data
          ? {
              backupAttachment: attachment(
                content.sticker.data,
                `history:${archiveId}:${cursor}:sticker:0`,
              ),
            }
          : {}),
      };
    }
    if (content.poll) message.poll = backupPoll(content.poll, directory);
    if (content.longText)
      message.attachments.push(
        attachment(
          { ...content.longText, fileName: text(content.longText.fileName) || 'message.txt' },
          `history:${archiveId}:${cursor}:longText:0`,
        ),
      );
    if (content.system) {
      message.kind = 'system';
      message.systemText = content.body;
      message.id = systemMessageId(authorId, sentAt, 'history-update');
    }
    return message;
  }
  const standard = item.standardMessage;
  const body = record(standard.text);
  message.body = text(body.body);
  message.ranges = bodyRanges(body);
  const quoted = quote(standard.quote, directory);
  if (quoted) message.quote = quoted;
  message.attachments = records(standard.attachments)
    .flatMap((entry, index) =>
      isRecord(entry.pointer)
        ? [
            attachment(
              entry.pointer,
              `history:${archiveId}:${cursor}:attachment:${index}`,
              entry.flag,
              entry.clientUuid,
            ),
          ]
        : [],
    )
    .slice(0, MAX_ATTACHMENTS);
  message.reactions = reactions(standard.reactions, directory, now);
  const previews = linkPreviews(standard.linkPreview, archiveId, cursor);
  if (previews.length > 0) message.previews = previews;
  if (isRecord(standard.longText) && message.attachments.length < MAX_ATTACHMENTS)
    message.attachments.push(
      attachment(
        { ...standard.longText, fileName: text(standard.longText.fileName) || 'message.txt' },
        `history:${archiveId}:${cursor}:longText:0`,
      ),
    );
  if (revisions.length) {
    message.edits = revisions.length;
    message.editedAt = validTime(item.dateSent, now);
  }
  return message;
}
