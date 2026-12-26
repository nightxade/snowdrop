import { test } from 'vitest';
import {
  advanceStatus,
  applyDelete,
  applyEdit,
  applyPollTerminate,
  applyPollVote,
  applyReaction,
  applyRecipientReceipt,
  attachmentIdsOf,
  attachmentKind,
  attachmentProblem,
  attachmentProblemMessage,
  hasLegacyHistorySticker,
  isDeletableAttachmentId,
  isValidPollVote,
  isVoiceNote,
  MAX_ATTACHMENT_BYTES,
  MAX_REACTIONS_PER_MESSAGE,
  mergeDuplicate,
  mergeOutgoingCommit,
  mergePolls,
  mergeReceipts,
  nextPollVoteCount,
  pollEndedText,
  pollVoteOf,
  reactTo,
  rejectedFilesMessage,
  reopenPoll,
  restorePollVote,
  summarizeReactions,
  tallyPoll,
  upgradeHistorySticker,
  type AttachmentProblem,
  type Message,
  type Reaction,
} from '@/core/domain';
import {
  attachment,
  maybe,
  message,
  poll,
  pollVote,
  preview,
  reaction,
  receipts,
  STATUSES,
} from './fixtures';
import { golden, Random } from './golden';

const many = <T>(n: number, make: () => T): T[] => Array.from({ length: n }, make);

/** A second copy of `m` as another delivery or archive would bring it. */
function copyOf(random: Random, m: Message): Message {
  const other = message(random);
  if (random.chance(0.3)) return other;
  const copy: Message = { ...structuredClone(m) };
  const keys = Object.keys(other) as (keyof Message)[];
  for (const key of keys) if (random.chance(0.35)) Object.assign(copy, { [key]: other[key] });
  for (const key of Object.keys(copy) as (keyof Message)[])
    if (!(key in other) && random.chance(0.2)) delete copy[key];
  return copy;
}

test('reactions and receipts', () => {
  const random = new Random(30);
  const cases = many(1200, () => ({
    reactions: random.list(0, 5, () => reaction(random)),
    reaction: reaction(random),
    remove: random.chance(0.45),
  }));
  golden('domain', 'apply_reaction', cases, (it) =>
    applyReaction(it.reactions, it.reaction, it.remove),
  );
  golden(
    'domain',
    'react_to',
    many(400, () => ({
      message: message(random),
      reaction: reaction(random),
      remove: random.chance(0.6),
    })),
    (it) => reactTo(it.message, it.reaction, it.remove),
  );
  // The bound on how many are kept, described rather than written out.
  const bound = [-1, 0, 1].flatMap((over) =>
    ['newcomer', 'm5'].flatMap((author) =>
      [false, true].map((remove) => ({ size: MAX_REACTIONS_PER_MESSAGE + over, author, remove })),
    ),
  );
  golden('domain', 'reaction_bound', bound, ({ size, author, remove }) => {
    const full = Array.from({ length: size }, (_, i): Reaction => ({
      emoji: '👍',
      authorId: `m${i}`,
      at: 1,
    }));
    const out = applyReaction(full, { emoji: '👍', authorId: author, at: 2 }, remove);
    const gone = full.map((r) => ({ ...r, emoji: 'x' }));
    const m = message(new Random(1));
    m.reactions = full;
    m.reactionRemovals = gone.map((r) => ({ authorId: `old${r.authorId}`, at: 0 }));
    const reacted = reactTo(m, { emoji: '👍', authorId: author, at: 2 }, remove);
    return {
      length: out.length,
      last: out[out.length - 1],
      removals: reacted.reactionRemovals?.length,
      firstRemoval: reacted.reactionRemovals?.[0]?.authorId,
    };
  });
  golden(
    'domain',
    'summarize_reactions',
    many(800, () => random.list(0, 8, () => reaction(random))),
    summarizeReactions,
  );
  golden(
    'domain',
    'advance_status',
    STATUSES.flatMap((a) => STATUSES.map((b) => [a, b] as const)),
    ([a, b]) => advanceStatus(a, b),
  );
  const maybeReceipts = () => (random.chance(0.2) ? null : receipts(random));
  golden(
    'domain',
    'apply_receipt',
    many(600, () => ({
      receipts: maybeReceipts(),
      recipient: random.pick(['ana', 'bo']),
      status: random.pick(['delivered', 'read'] as const),
      at: random.int(0, 9),
    })),
    (it) => applyRecipientReceipt(it.receipts ?? undefined, it.recipient, it.status, it.at),
  );
  golden(
    'domain',
    'merge_receipts',
    many(800, () => ({ existing: maybeReceipts(), incoming: maybeReceipts() })),
    (it) => mergeReceipts(it.existing ?? undefined, it.incoming ?? undefined),
  );
});

test('transitions', { timeout: 60_000 }, () => {
  const random = new Random(31);
  golden(
    'domain',
    'apply_edit',
    many(400, () => {
      const edit: Parameters<typeof applyEdit>[1] = {
        body: random.pick(['', 'new']),
        ranges: [],
        editedAt: random.int(0, 8),
      };
      maybe(random, edit, 'previews', () => random.list(0, 2, () => preview(random)), 0.5);
      maybe(random, edit, 'sentEmoji', () => random.list(0, 1, () => ({ name: 'y', image: 'j' })));
      return { message: message(random), edit };
    }),
    (it) => applyEdit(it.message, it.edit),
  );
  golden(
    'domain',
    'apply_delete',
    many(300, () => ({ message: message(random), by: random.pick([null, 'ana', 'me', 'bo']) })),
    (it) => applyDelete(it.message, it.by ?? undefined),
  );
  const pairs = many(1100, () => {
    const existing = message(random);
    return { existing, incoming: copyOf(random, existing) };
  });
  // Another archive's reaction just before, at and after the time one was taken back.
  for (const at of [9, 10, 11]) {
    const existing = message(random);
    delete existing.deleted;
    existing.historyCursor = 'arc1:1';
    existing.reactions = [];
    existing.reactionRemovals = [{ authorId: 'ana', at: 10 }];
    const incoming: Message = { ...existing, historyCursor: 'arc2:1' };
    incoming.reactions = [{ authorId: 'ana', emoji: '👍', at }];
    pairs.unshift({ existing, incoming });
  }
  golden('domain', 'merge_duplicate', pairs, (it) => mergeDuplicate(it.existing, it.incoming));
  golden('domain', 'merge_outgoing', pairs.slice(0, 600), (it) =>
    mergeOutgoingCommit(it.existing, it.incoming),
  );
  const old = () => {
    const m = message(random);
    m.historyCursor = 'arc1:1';
    if (random.chance(0.2)) delete m.historyCursor;
    if (random.chance(0.8)) delete m.sticker;
    m.attachments = random.list(0, 3, () => ({
      id: random.pick([
        'history:a:sticker:1',
        'history:a:b:sticker:22',
        'history::sticker:1',
        'history:a:sticker:',
        'history:a:sticker:x',
        'xhistory:a:sticker:1',
        'history:a\n:sticker:1',
        'history:a\u2028:sticker:1',
        'history:a:sticker:١',
        'plain',
      ]),
      contentType: 'image/webp',
    }));
    return m;
  };
  golden('domain', 'legacy_sticker', many(500, old), hasLegacyHistorySticker);
  golden(
    'domain',
    'upgrade_sticker',
    many(500, () => {
      const remapped = message(random);
      if (random.chance(0.8)) remapped.sticker = { packId: 'cd', stickerId: 2 };
      return { existing: old(), remapped };
    }),
    (it) => upgradeHistorySticker(it.existing, it.remapped),
  );
});

test('polls', () => {
  const random = new Random(32);
  const polled = () => {
    const m = message(random);
    if (random.chance(0.9)) m.poll = poll(random);
    if (random.chance(0.85)) delete m.deleted;
    return m;
  };
  golden(
    'domain',
    'valid_vote',
    many(800, () => ({ poll: poll(random), indexes: random.list(0, 3, () => random.int(0, 4)) })),
    (it) => isValidPollVote(it.poll, it.indexes),
  );
  golden(
    'domain',
    'apply_vote',
    many(600, () => ({ message: polled(), vote: pollVote(random) })),
    (it) => applyPollVote(it.message, it.vote),
  );
  golden(
    'domain',
    'restore_vote',
    many(400, () => {
      const m = polled();
      const current = m.poll?.votes[0];
      const voter = random.chance(0.8) && current ? current.voterId : 'bo';
      const expected = pollVote(random);
      if (current && random.chance(0.6)) expected.voteCount = current.voteCount;
      return {
        message: m,
        voter,
        previous: random.chance(0.5) ? { ...pollVote(random), voterId: voter } : null,
        expected,
      };
    }),
    (it) => restorePollVote(it.message, it.voter, it.previous ?? undefined, it.expected),
  );
  golden(
    'domain',
    'terminate',
    many(250, () => ({ message: polled(), at: random.chance(0.6) ? random.int(0, 50) : null })),
    (it) => applyPollTerminate(it.message, it.at ?? undefined),
  );
  golden('domain', 'reopen', many(200, polled), reopenPoll);
  golden(
    'domain',
    'merge_polls',
    many(600, () => ({ existing: poll(random), incoming: poll(random) })),
    (it) => mergePolls(it.existing, it.incoming),
  );
  golden(
    'domain',
    'tally',
    many(600, () => ({ poll: poll(random), voter: random.pick(['me', 'ana', 'x']) })),
    (it) => ({
      tally: tallyPoll(it.poll),
      vote: pollVoteOf(it.poll, it.voter) ?? null,
      next: nextPollVoteCount(it.poll, it.voter),
    }),
  );
  golden('domain', 'poll_ended', [['Mira', 'Where?']], ([a, q]) => pollEndedText(a!, q!));
});

test('attachments', () => {
  const random = new Random(33);
  golden(
    'domain',
    'attachment_ids',
    many(400, () => message(random)),
    attachmentIdsOf,
  );
  const ids = [
    ...['', 'a.png', 'k.ex t', 'Dr. House notes', 'x:y', '.hidden', 'ünï.png', 'a/b', 'a\\b', '..'],
    ...['a..b', 'a\u0000b', 'a\nb', 'a\u001fb', 'a b', 'a~', 'a\u007fb', 'a\u0085b', 'a\u009fb'],
    ...[
      'a\u00a0b',
      'a'.repeat(512),
      'a'.repeat(513),
      'é'.repeat(256),
      'é'.repeat(257),
      '😀'.repeat(128),
    ],
    '😀'.repeat(129),
  ];
  golden('domain', 'deletable_id', ids, isDeletableAttachmentId);
  const files = many(800, () => attachment(random));
  golden('domain', 'attachment_kind', files, (a) => ({
    kind: attachmentKind(a),
    voice: isVoiceNote(a),
  }));
  const size = () =>
    random.pick([
      0,
      1,
      5,
      MAX_ATTACHMENT_BYTES - 1,
      MAX_ATTACHMENT_BYTES,
      MAX_ATTACHMENT_BYTES + 1,
    ]);
  golden('domain', 'attachment_problem', many(60, size), (s) => attachmentProblem({ size: s }));
  const problem = () => random.pick<AttachmentProblem>(['too-large', 'empty', 'too-many']);
  const name = () => random.pick(['', 'a', 'b.mov', 'c d', '“q”']);
  golden(
    'domain',
    'problem_message',
    many(60, () => ({ name: random.chance(0.2) ? null : name(), problem: problem() })),
    (it) => attachmentProblemMessage(it.name ?? undefined, it.problem),
  );
  golden(
    'domain',
    'rejected_files',
    many(800, () => random.list(0, 9, () => ({ name: name(), problem: problem() }))),
    rejectedFilesMessage,
  );
});
