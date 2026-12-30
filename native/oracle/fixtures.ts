import type {
  Attachment,
  BodyRange,
  Contact,
  Conversation,
  ConversationId,
  LinkPreview,
  Message,
  MessageId,
  MessageStatus,
  PollContent,
  PollVote,
} from '@/core/domain';
import { TEXT_STYLES } from '@/core/domain';
import type { Random } from './random';

/** Made-up things shared by the golden files. Small pools, so that they often collide. */

export const PEOPLE = ['me', 'ana', 'bo', 'cy', '+15550100'];
export const STATUSES: MessageStatus[] = ['failed', 'pending', 'sent', 'delivered', 'read'];
export const CHATS = ['dm:me', 'dm:ana', 'dm:+15550100', 'group:g1', 'group:', 'odd'];

/** Sets `key` with probability `p`. */
export function maybe<T extends object, K extends keyof T>(
  random: Random,
  target: T,
  key: K,
  make: () => T[K],
  p = 0.3,
): void {
  if (random.chance(p)) target[key] = make();
}

export function contact(random: Random, id = random.pick(PEOPLE)): Contact {
  const c: Contact = { id, name: random.pick(['Ana', 'ana', 'Bo', 'Zoë', 'Zoe', id]), color: 'c' };
  maybe(random, c, 'number', () => '+15550101');
  maybe(random, c, 'profileName', () => 'P Q');
  maybe(random, c, 'profileGivenName', () => 'P');
  maybe(random, c, 'profileFamilyName', () => 'Q');
  maybe(random, c, 'about', () => 'hi');
  maybe(random, c, 'aboutEmoji', () => '👋');
  maybe(random, c, 'avatarUrl', () => 'blob:a');
  maybe(random, c, 'hasAvatar', () => true as const);
  maybe(random, c, 'avatarVersion', () => random.int(0, 9));
  for (const flag of [
    'isSelf',
    'blocked',
    'hidden',
    'unregistered',
    'profileSharing',
    'inContacts',
  ] as const)
    maybe(random, c, flag, () => true, 0.15);
  return c;
}

const ids = (random: Random): string[] => random.list(0, 4, () => random.pick(PEOPLE));

export function conversation(random: Random): Conversation {
  const id = random.pick(CHATS) as ConversationId;
  const c: Conversation = {
    id,
    kind: id.startsWith('group') ? 'group' : 'direct',
    title: random.pick(['T', 'Climbing Club']),
    memberIds: ids(random),
    adminIds: ids(random),
    expireTimerSec: random.pick([0, 30, 3600]),
    lastActivityAt: random.int(0, 99),
  };
  maybe(random, c, 'description', () => 'd');
  maybe(random, c, 'avatarUrl', () => 'blob:a');
  maybe(random, c, 'avatarVersion', () => 3);
  maybe(random, c, 'historyArchived', () => true);
  maybe(random, c, 'historyHasMessages', () => true);
  maybe(random, c, 'historyUnreadable', () => true);
  maybe(random, c, 'blocked', () => true, 0.2);
  maybe(random, c, 'left', () => true as const, 0.2);
  maybe(random, c, 'pendingMemberIds', () => ids(random));
  maybe(random, c, 'requestingMemberIds', () => ids(random));
  maybe(random, c, 'bannedIds', () => ids(random));
  const rule = () => random.pick(['every-member', 'only-admins'] as const);
  maybe(
    random,
    c,
    'permissions',
    () => ({ addMember: rule(), editDetails: rule(), sendMessages: rule() }),
    0.6,
  );
  maybe(random, c, 'inviteLink', () => 'https://signal.group/#made-up');
  maybe(random, c, 'memberLabels', () => ({ ana: { emoji: '⭐', label: 'a' }, bo: {} }));
  return c;
}

export function attachment(random: Random): Attachment {
  const a: Attachment = {
    id: random.pick(['', 'a1', 'a2', 'history:x:1', 'history:x:sticker:2', 'history:y:sticker:x']),
    contentType: random.pick([
      'image/png',
      'IMAGE/PNG',
      'image/jpeg; q=1',
      ' video/mp4 ',
      'video/quicktime',
      'audio/aac',
      'Audio/Mpeg',
      'audio/x-thing',
      'image/svg+xml',
      'application/pdf',
      '',
    ]),
  };
  maybe(random, a, 'fileName', () => random.pick(['', 'a.png', 'song.mp3']));
  maybe(random, a, 'size', () => random.int(0, 9));
  maybe(random, a, 'width', () => 10);
  maybe(random, a, 'height', () => 20);
  maybe(random, a, 'url', () => random.pick(['blob:u', 'data:image/svg+xml,x']));
  maybe(random, a, 'blurhash', () => 'h');
  maybe(random, a, 'voiceNote', () => true, 0.15);
  maybe(random, a, 'original', () => true, 0.1);
  maybe(random, a, 'clientUuid', () => 'u', 0.1);
  maybe(random, a, 'digest', () => 'd', 0.1);
  return a;
}

export function preview(random: Random): LinkPreview {
  const p: LinkPreview = {
    url: random.pick([
      'https://example.org/x',
      'HTTP://example.org',
      'httpſ://example.org',
      'ftp://example.org',
      ' https://example.org',
      'https:/example.org',
      'https://',
    ]),
  };
  maybe(random, p, 'title', () => 't');
  maybe(random, p, 'image', () => attachment(random), 0.5);
  return p;
}

export function range(random: Random): BodyRange {
  const at = { start: random.int(-1, 12), length: random.int(0, 6) };
  return random.chance(0.5)
    ? { ...at, mentionId: random.pick(PEOPLE) }
    : { ...at, style: random.pick(TEXT_STYLES) };
}

export function pollVote(random: Random): PollVote {
  return {
    voterId: random.pick(PEOPLE.slice(0, 3)),
    optionIndexes: random.list(0, 3, () => random.int(0, 3)),
    voteCount: random.int(1, 4),
    at: random.int(0, 5) * 10,
  };
}

export function poll(random: Random): PollContent {
  const p: PollContent = {
    question: random.pick(['Where?', 'q']),
    options: ['a', 'b', 'c'].slice(0, random.int(2, 3)),
    allowMultiple: random.chance(0.6),
    votes: [],
  };
  const seen = new Set<string>();
  for (const vote of random.list(0, 3, () => pollVote(random))) {
    if (seen.has(vote.voterId)) continue;
    seen.add(vote.voterId);
    p.votes.push(vote);
  }
  maybe(random, p, 'ended', () => true, 0.25);
  maybe(random, p, 'endedAt', () => random.int(0, 5) * 10, p.ended ? 0.7 : 0.05);
  return p;
}

export function reaction(random: Random) {
  return {
    emoji: random.pick(['👍', '❤️', '🎯']),
    authorId: random.pick(PEOPLE.slice(0, 4)),
    at: random.int(0, 5),
  };
}

export function receipts(random: Random): NonNullable<Message['receipts']> {
  return Object.fromEntries(
    random.list(0, 3, () => [
      random.pick(PEOPLE),
      { status: random.pick(['delivered', 'read'] as const), at: random.int(0, 9) },
    ]),
  );
}

/** Seqs are not all whole: placed history sits between two, and older backfill goes below zero. */
export function seqValue(random: Random): number {
  const whole = random.int(-3, 20);
  return random.pick([
    whole,
    whole,
    whole + 0.5,
    whole + 2 ** -20,
    whole - 2 ** -30,
    -whole - 0.25,
  ]);
}

export const DAY_MS = 86_400_000;
export const NOW = 100 * DAY_MS;

export function message(random: Random): Message {
  const authorId = random.pick(PEOPLE.slice(0, 3));
  const sentAt =
    NOW -
    random.pick([0, 1000, DAY_MS - 1, DAY_MS, DAY_MS + 1, 2 * DAY_MS, 2 * DAY_MS + 1, -DAY_MS - 1]);
  const m: Message = {
    id: (random.chance(0.15) ? 'pending:n' : `${authorId}:${sentAt}`) as MessageId,
    conversationId: random.pick(CHATS.slice(0, 4)) as ConversationId,
    authorId,
    sentAt,
    receivedAt: sentAt,
    body: random.pick(['', ' \n\ufeff', 'hi', 'hi ￼ there', '\u0085']),
    ranges: random.list(0, 2, () => range(random)),
    attachments: random.chance(0.4) ? random.list(1, 3, () => attachment(random)) : [],
    reactions: random.list(0, 3, () => reaction(random)),
    status: random.pick(STATUSES),
    kind: random.chance(0.1) ? 'system' : 'normal',
  };
  maybe(random, m, 'seq', () => seqValue(random), 0.6);
  maybe(random, m, 'quote', () => ({ authorId: 'ana', sentAt: 1, text: 'q' }), 0.2);
  maybe(random, m, 'previews', () => random.list(0, 2, () => preview(random)));
  maybe(random, m, 'customEmoji', () =>
    random.list(0, 2, () => ({ name: 'x', attachment: attachment(random) })),
  );
  maybe(random, m, 'unshownAttachmentIds', () =>
    random.list(0, 3, () => random.pick(['', 'a1', 'thumb'])),
  );
  maybe(random, m, 'sentEmoji', () => random.list(0, 1, () => ({ name: 'x', image: 'k' })));
  maybe(
    random,
    m,
    'sticker',
    () => {
      const s: NonNullable<Message['sticker']> = { packId: 'ab', stickerId: 1 };
      maybe(random, s, 'emoji', () => random.pick(['', '🐱']), 0.5);
      maybe(random, s, 'backupAttachment', () => attachment(random), 0.5);
      return s;
    },
    0.15,
  );
  maybe(random, m, 'poll', () => poll(random), 0.25);
  maybe(random, m, 'reactionRemovals', () =>
    random.list(0, 2, () => ({ authorId: random.pick(PEOPLE), at: random.int(0, 5) })),
  );
  maybe(random, m, 'phoneUnread', () => true as const, 0.1);
  maybe(random, m, 'edits', () => random.pick([0, 1, 9, 10, 11]));
  maybe(random, m, 'editedAt', () => random.int(0, 5));
  maybe(random, m, 'deleted', () => true, 0.12);
  maybe(random, m, 'deletedBy', () => 'ana', 0.1);
  maybe(random, m, 'expiresAt', () => 5, 0.2);
  maybe(random, m, 'expiresAfterReadMs', () => 7, 0.2);
  maybe(random, m, 'historyCursor', () =>
    random.pick(['arc1:1', 'arc1:2', 'arc2:1', 'a:b:3', 'bare', 'barf']),
  );
  maybe(random, m, 'systemText', () => 's', 0.1);
  maybe(random, m, 'pinned', () => random.chance(0.6), 0.2);
  maybe(random, m, 'previewless', () => true as const, 0.1);
  maybe(random, m, 'viewOnce', () => true as const, 0.1);
  maybe(random, m, 'failedRecipients', () => ['bo'], 0.1);
  maybe(random, m, 'failureReason', () => 'f', 0.1);
  maybe(random, m, 'sendUnconfirmed', () => true as const, 0.1);
  maybe(random, m, 'sendStarted', () => true as const, 0.1);
  maybe(random, m, 'blockedByIdentity', () => ['bo'], 0.1);
  maybe(random, m, 'receipts', () => receipts(random));
  maybe(random, m, 'nonce', () => random.pick(['n1', 'n2']));
  return m;
}
