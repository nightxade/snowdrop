import { test } from 'vitest';
import {
  applyDelete,
  mergeDuplicate,
  mergeOutgoingCommit,
  pendingMessageId,
  type ConversationId,
  type GalleryKind,
  type Message,
  type MessageId,
} from '@/core/domain';
import { MemoryMessageRepository } from '@/core/persistence/MemoryMessageRepository';
import { latestPreviewMessage, latestRealMessage } from '@/core/persistence/MessageRepository';
import { message as anyMessage, PEOPLE } from './fixtures';
import { golden, Random } from './golden';

type Edit =
  | { kind: 'body'; body: string }
  | { kind: 'delete' | 'strip' }
  | { kind: 'pin'; pinned: boolean }
  | { kind: 'expire'; at: number }
  | { kind: 'move'; chat: string };

type From = 'newest' | 'oldest' | 'before' | 'after';

type Op =
  | { op: 'upsert'; message: Message }
  | { op: 'many'; messages: Message[]; batch: 'newer' | 'older' | 'placed' }
  | { op: 'update'; id: string; edit: Edit }
  | { op: 'delete' | 'get'; id: string }
  | { op: 'allocate' | 'timers' | 'nextExpiry' | 'listOutbox' | 'cursors' | 'clear' }
  | { op: 'page'; chat: string; from: From; seq: number; limit: number }
  | { op: 'listAfter'; chat: string; seq: number }
  | { op: 'latest' | 'latestReal' | 'latestPreview' | 'count' | 'deleteChat'; chat: string }
  | { op: 'mentions'; contact: string; before: number | null; limit: number }
  | { op: 'pinned'; chat: string; limit: number }
  | { op: 'expired'; now: number; limit: number }
  | { op: 'search'; text: string; chat: string | null; limit: number; named: boolean }
  | { op: 'media'; chat: string; kind: GalleryKind; before: number | null; limit: number }
  | { op: 'inUse'; ids: string[] }
  | { op: 'stage'; nonce: string; message: Message; createdAt: number }
  | { op: 'commit'; nonce: string; message: Message; media: { id: string; size: number }[] }
  | { op: 'discard' | 'deleteOutbox'; nonce: string }
  | { op: 'putOutbox'; nonce: string; chat: string; createdAt: number }
  | { op: 'cursor'; chat: string; seq: number }
  | { op: 'readMedia'; id: string }
  | { op: 'usage'; olderThan: number | null }
  | { op: 'drop'; olderThan: number };

const CHATS = ['group:a', 'group:b', 'dm:ana'];
const WORDS = ['café', 'CAFE\u0301', 'lunch', 'Noon', 'needle', 'résumé', 'hi ￼ there', ''];
const QUERIES = ['cafe', 'LUNCH', 'needle', 'lunch noon', 'resume', '@n ana', 'there', ' ', 'zzz'];
const KINDS: GalleryKind[] = ['media', 'audio', 'files', 'links'];
const NONCES = ['n1', 'n2', 'n3'];
const FILES = ['', 'a1', 'a2', 'history:x:1', 'history:x:sticker:2'];

function makeRun(random: Random): Op[] {
  // Expiry times never tie: the two stores may break a tie differently.
  let expiries = 0;
  const expiry = () => (++expiries * 389) % 1009;
  let queued = 0;
  const chat = () => random.pick(CHATS);
  const message = (): Message => {
    const m = anyMessage(random);
    delete m.seq;
    m.sentAt = random.int(1, 40);
    // One chat per message identity, as on the wire: the stores only differ on where they file a
    // kept original when two chats claim one id (memory: the sent copy's chat; on disk: the row's).
    m.conversationId = CHATS[m.sentAt % CHATS.length] as ConversationId;
    m.receivedAt = m.sentAt;
    m.id = (random.chance(0.05) ? 'pending:n1' : `${m.authorId}:${m.sentAt}`) as MessageId;
    m.body = random.pick(WORDS);
    if (m.expiresAt !== undefined) m.expiresAt = expiry();
    if (random.chance(0.2)) m.pinned = true;
    if (random.chance(0.15)) {
      m.historyCursor = 'arc:1';
      m.expiresAfterReadMs = 5;
    }
    for (const a of m.attachments) if (random.chance(0.3)) a.original = true;
    return m;
  };
  const id = () =>
    random.chance(0.1)
      ? pendingMessageId(random.pick(NONCES))
      : `${random.pick(PEOPLE.slice(0, 3))}:${random.int(1, 40)}`;
  const seq = () => random.int(-30, 40) + random.pick([0, 0, 0.5]);
  const bound = () => (random.chance(0.6) ? null : seq());
  const limit = () => random.pick([0, 1, 3, 50]);
  const edit = (): Edit =>
    random.pick<() => Edit>([
      () => ({ kind: 'body', body: random.pick(WORDS) }),
      () => ({ kind: 'delete' }),
      () => ({ kind: 'strip' }),
      () => ({ kind: 'pin', pinned: random.chance(0.6) }),
      () => ({ kind: 'expire', at: expiry() }),
      () => ({ kind: 'move', chat: chat() }),
    ])();
  const olderThan = () => random.pick([0, 10, 25, 1000]);

  const writes: (() => Op)[] = [
    () => ({ op: 'upsert', message: message() }),
    () => ({
      op: 'many',
      messages: random.list(1, 6, message),
      batch: random.pick(['newer', 'older', 'placed', 'placed']),
    }),
    () => ({ op: 'update', id: id(), edit: edit() }),
    () => ({ op: 'delete', id: id() }),
    () => ({ op: 'stage', nonce: random.pick(NONCES), message: message(), createdAt: ++queued }),
    () => {
      const m = message();
      m.authorId = 'ana';
      // What is sent is never already deleted; the stored copy may be.
      delete m.deleted;
      m.id = `ana:${m.sentAt}` as MessageId;
      m.attachments = random.list(0, 2, () => ({
        id: random.pick(FILES),
        contentType: random.pick(['image/png', 'image/jpeg; q=1', 'audio/aac', 'image/svg+xml']),
        original: true,
      }));
      const media = m.attachments.map((a) => ({ id: a.id, size: random.int(1, 40) }));
      return { op: 'commit', nonce: random.pick(NONCES), message: m, media };
    },
  ];
  const rare: (() => Op)[] = [
    () => ({ op: 'allocate' }),
    () => ({ op: 'discard', nonce: random.pick(NONCES) }),
    () => ({ op: 'deleteChat', chat: chat() }),
    () => ({ op: 'putOutbox', nonce: random.pick(NONCES), chat: chat(), createdAt: ++queued }),
    () => ({ op: 'deleteOutbox', nonce: random.pick(NONCES) }),
    () => ({ op: 'cursor', chat: chat(), seq: seq() }),
    () => ({ op: 'drop', olderThan: olderThan() }),
    () => (random.chance(0.3) ? { op: 'clear' } : { op: 'listOutbox' }),
  ];
  const reads: (() => Op)[] = [
    () => ({ op: 'get', id: id() }),
    () => ({
      op: 'page',
      chat: chat(),
      from: random.pick(['newest', 'oldest', 'before', 'after']),
      seq: seq(),
      limit: limit(),
    }),
    () => ({ op: 'listAfter', chat: chat(), seq: seq() }),
    () => ({ op: random.pick(['latest', 'latestReal', 'latestPreview', 'count']), chat: chat() }),
    () => ({ op: 'mentions', contact: random.pick(PEOPLE), before: bound(), limit: limit() }),
    () => ({ op: 'pinned', chat: chat(), limit: limit() }),
    () => ({ op: 'timers' }),
    () => ({ op: 'expired', now: random.int(0, 1100), limit: limit() }),
    () => ({ op: 'nextExpiry' }),
    () => ({
      op: 'search',
      text: random.pick(QUERIES),
      chat: random.chance(0.5) ? chat() : null,
      limit: limit(),
      named: random.chance(0.6),
    }),
    () => ({
      op: 'media',
      chat: chat(),
      kind: random.pick(KINDS),
      before: bound(),
      limit: limit(),
    }),
    () => ({ op: 'inUse', ids: random.list(0, 4, () => random.pick(FILES)) }),
    () => ({ op: 'listOutbox' }),
    () => ({ op: 'cursors' }),
    () => ({ op: 'readMedia', id: random.pick(FILES) }),
    () => ({ op: 'usage', olderThan: random.chance(0.5) ? null : olderThan() }),
  ];
  return random.list(20, 60, () => {
    const roll = random.next();
    return random.pick(roll < 0.45 ? writes : roll < 0.55 ? rare : reads)();
  });
}

/** Runs one run; messages in the answers are `{ $m: index }` into `pool`. */
async function play(ops: readonly Op[]) {
  const repo = new MemoryMessageRepository();
  const pool: string[] = [];
  const places = new Map<string, number>();
  const ref = (m: Message | undefined) => {
    if (!m) return null;
    const text = JSON.stringify(m);
    let at = places.get(text);
    if (at === undefined) {
      at = pool.push(text) - 1;
      places.set(text, at);
    }
    return { $m: at };
  };
  const refs = (list: readonly Message[]) => list.map(ref);
  const reserved = new Map<string, number>();
  const answers: unknown[] = [];

  for (const o of ops) {
    let answer: unknown = null;
    switch (o.op) {
      case 'upsert': {
        const r = await repo.upsert(o.message, mergeDuplicate);
        answer = [ref(r.message), r.created];
        break;
      }
      case 'many': {
        const placed: Message[] = [];
        const out = await repo.upsertMany(o.messages, {
          backfill: o.batch !== 'newer',
          merge: mergeDuplicate,
          ...(o.batch === 'placed' ? { place: (p: readonly Message[]) => placed.push(...p) } : {}),
        });
        answer = [refs(out), refs(placed)];
        break;
      }
      case 'update':
        answer = ref(
          await repo.update(o.id as MessageId, (m) => {
            const e = o.edit;
            switch (e.kind) {
              case 'body':
                return { ...m, body: e.body };
              case 'delete':
                return applyDelete(m);
              case 'strip':
                return { ...m, attachments: [] };
              case 'pin':
                return { ...m, pinned: e.pinned };
              case 'expire':
                return { ...m, expiresAt: e.at };
              case 'move':
                return { ...m, conversationId: e.chat as ConversationId };
            }
          }),
        );
        break;
      case 'delete':
        await repo.delete(o.id as MessageId);
        break;
      case 'get':
        answer = ref(await repo.get(o.id as MessageId));
        break;
      case 'allocate':
        answer = await repo.allocateSeq();
        break;
      case 'timers':
        answer = refs(await repo.pendingHistoryTimers());
        break;
      case 'nextExpiry':
        answer = (await repo.nextExpiry()) ?? null;
        break;
      case 'page':
        answer = refs(
          await repo.page(o.chat as ConversationId, {
            limit: o.limit,
            ...(o.from === 'before' ? { before: o.seq } : {}),
            ...(o.from === 'after' ? { after: o.seq } : {}),
            ...(o.from === 'oldest' ? { after: -Infinity } : {}),
          }),
        );
        break;
      case 'listAfter':
        answer = refs(await repo.listAfter(o.chat as ConversationId, o.seq));
        break;
      case 'latest':
        answer = ref(await repo.latest(o.chat as ConversationId));
        break;
      case 'latestReal':
        answer = ref(await latestRealMessage(repo, o.chat as ConversationId));
        break;
      case 'latestPreview':
        answer = ref(await latestPreviewMessage(repo, o.chat as ConversationId));
        break;
      case 'count':
        answer = await repo.count(o.chat as ConversationId);
        break;
      case 'deleteChat':
        await repo.deleteConversation(o.chat as ConversationId);
        break;
      case 'mentions':
        answer = refs(
          await repo.mentions(o.contact, {
            limit: o.limit,
            ...(o.before === null ? {} : { before: o.before }),
          }),
        );
        break;
      case 'pinned':
        answer = refs(await repo.pinned(o.chat as ConversationId, o.limit));
        break;
      case 'expired':
        answer = refs(await repo.expired(o.now, o.limit));
        break;
      case 'search':
        answer = refs(
          await repo.search(o.text, {
            limit: o.limit,
            ...(o.chat === null ? {} : { conversationId: o.chat as ConversationId }),
            ...(o.named ? { nameFor: (id: string) => `N ${id}` } : {}),
          }),
        );
        break;
      case 'media':
        answer = refs(
          await repo.media(o.chat as ConversationId, o.kind, {
            limit: o.limit,
            ...(o.before === null ? {} : { before: o.before }),
          }),
        );
        break;
      case 'inUse':
        answer = [...(await repo.attachmentsInUse(new Set(o.ids)))].sort();
        break;
      case 'stage': {
        const seq = await repo.allocateSeq();
        reserved.set(o.nonce, seq);
        const pending: Message = {
          ...o.message,
          id: pendingMessageId(o.nonce),
          nonce: o.nonce,
          seq,
          status: 'pending',
        };
        const conversationId = pending.conversationId;
        await repo.stageOutgoing(pending, {
          nonce: o.nonce,
          input: { conversationId, body: '', ranges: [] },
          createdAt: o.createdAt,
        });
        answer = seq;
        break;
      }
      case 'commit': {
        const seq = reserved.get(o.nonce);
        reserved.delete(o.nonce);
        const r = await repo.commitOutgoing(
          o.nonce,
          { ...o.message, nonce: o.nonce, ...(seq === undefined ? {} : { seq }) },
          mergeOutgoingCommit,
          o.media.map((m) => ({ id: m.id, data: new Blob([new Uint8Array(m.size)]) })),
        );
        answer = [ref(r.message), r.created];
        break;
      }
      case 'discard':
        await repo.discardOutgoing(o.nonce);
        break;
      case 'putOutbox':
        await repo.putOutbox({
          nonce: o.nonce,
          input: { conversationId: o.chat as ConversationId, body: '', ranges: [] },
          createdAt: o.createdAt,
        });
        break;
      case 'deleteOutbox':
        await repo.deleteOutbox(o.nonce);
        break;
      case 'listOutbox':
        answer = (await repo.listOutbox()).map((e) => [
          e.nonce,
          e.input.conversationId,
          e.createdAt,
        ]);
        break;
      case 'cursor':
        await repo.setReadCursor(o.chat as ConversationId, o.seq);
        break;
      case 'cursors':
        answer = [...(await repo.getReadCursors())].sort(([a], [b]) => (a < b ? -1 : 1));
        break;
      case 'readMedia':
        answer = (await repo.readSentMedia(o.id, 'image/png'))?.size ?? null;
        break;
      case 'usage': {
        const u = await repo.sentOriginalsUsage(
          o.olderThan === null ? undefined : { olderThan: o.olderThan },
        );
        answer = [u.photos, u.bytes];
        break;
      }
      case 'drop': {
        const d = await repo.dropSentOriginals({ olderThan: o.olderThan });
        answer = [d.photos, d.bytes, d.attachmentIds.sort()];
        break;
      }
      case 'clear':
        await repo.clear();
        reserved.clear();
        break;
    }
    answers.push(answer);
  }
  return { pool: pool.map((text) => JSON.parse(text) as unknown), answers };
}

test('message history', async () => {
  const random = new Random(73);
  const runs = Array.from({ length: 150 }, () => ({ ops: makeRun(random) }));
  const outputs = new Map<{ ops: Op[] }, unknown>();
  for (const run of runs) outputs.set(run, await play(run.ops));
  golden('history', 'history', runs, (run) => outputs.get(run));
});
