/**
 * Races and storage failures around sending: recording a failed send, a chat deleted or blocked
 * while a send is on its way, deleting for me, reactions, edits and deletes that overlap, and a
 * send cut off by a crash.
 */
import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import {
  isPendingMessageId,
  messageId,
  pendingMessageId,
  type ConversationId,
  type Message,
} from '@/core/domain';
import { AppError, ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores, messagesSelectors } from '@/core/stores';
import { HistoryService } from './HistoryService';
import { SendService } from './SendService';
import { SyncService } from './SyncService';
import type { OutgoingDraft } from './types';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const flush = () => new Promise<void>((r) => setTimeout(r, 0));

async function setup() {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const onIdentityBlocked = vi.fn();
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    onError,
  });
  await sync.start();
  let n = 0;
  const send = new SendService({
    backend,
    repository,
    stores,
    clock: scheduler,
    onError,
    onIdentityBlocked,
    newNonce: () => `nonce-${++n}`,
  });
  const history = new HistoryService({ backend, repository, stores, pageSize: 20, onError });
  const conv = (key: string) => backend.world.conversationIds.get(key)!;
  const selfId = backend.world.self.id;
  const peerOf = (id: ConversationId) =>
    backend.world.conversations.get(id)!.memberIds.find((m) => m !== selfId)!;
  const list = (id: ConversationId) => messagesSelectors.list(id)(stores.messages.getState());
  return {
    scheduler,
    backend,
    repository,
    stores,
    onError,
    onIdentityBlocked,
    send,
    history,
    conv,
    selfId,
    peerOf,
    list,
  };
}
type Setup = Awaited<ReturnType<typeof setup>>;

const draft = (conversationId: ConversationId, text: string): OutgoingDraft => ({
  conversationId,
  text,
  mentionIds: [],
  attachments: [],
});

/** A promise that settles when told to. */
function gate<T = void>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const untrusted = () =>
  Object.assign(new AppError('unreachable', 'untrusted', { outcome: 'not-sent' }), {
    recipientFailures: [{ recipientId: 'someone', reason: 'untrusted-identity' }],
  });

const outgoingCount = (s: Setup) =>
  (s.send as unknown as { outgoing: Map<string, unknown> }).outgoing.size;

describe('recording a failed send when storage fails', () => {
  it('retry still sends when the write that marks the row pending fails', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    s.backend.failNext();
    await s.send.send(draft(id, 'hi'));
    expect(s.list(id).at(-1)?.status).toBe('failed');
    vi.spyOn(s.repository, 'update').mockRejectedValueOnce(new Error('disk'));
    await s.send.retry(id, 'nonce-1');
    expect(s.list(id).at(-1)?.status).toBe('sent');
    expect(s.onError).toHaveBeenCalledWith(expect.any(Error), expect.any(String));
  });

  it('a failed retry whose pending write also failed shows the row failed, not pending', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    s.backend.failNext();
    await s.send.send(draft(id, 'hi'));
    vi.spyOn(s.repository, 'update').mockRejectedValue(new Error('disk'));
    s.backend.failNext();
    await s.send.retry(id, 'nonce-1');
    expect(s.list(id).at(-1)?.status).toBe('failed');
  });

  it('send() does not reject when the failed state cannot be stored', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    s.backend.failNext();
    vi.spyOn(s.repository, 'update').mockRejectedValue(new Error('disk'));
    await expect(s.send.send(draft(id, 'hi'))).resolves.toBe('nonce-1');
    expect(s.list(id).at(-1)?.status).toBe('failed');
  });

  it('opens the identity dialog even when the failed state cannot be stored', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    vi.spyOn(s.backend, 'send').mockRejectedValueOnce(untrusted());
    vi.spyOn(s.repository, 'update').mockRejectedValue(new Error('disk'));
    await s.send.send(draft(id, 'hi'));
    expect(s.onIdentityBlocked).toHaveBeenCalledTimes(1);
    expect(s.list(id).at(-1)).toMatchObject({ status: 'failed', blockedByIdentity: ['someone'] });
  });
});

describe('a chat deleted while its send is on its way', () => {
  it('an abandoned send that then fails reports nothing and is released', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const failing = gate<never>();
    vi.spyOn(s.backend, 'send').mockImplementationOnce(() => failing.promise);
    const sending = s.send.send(draft(id, 'hi'));
    await flush();
    s.send.forgetConversation(id);
    await s.repository.deleteConversation(id);
    failing.reject(untrusted());
    await sending;
    expect(s.onIdentityBlocked).not.toHaveBeenCalled();
    expect(outgoingCount(s)).toBe(0);
    expect(await s.repository.listOutbox()).toEqual([]);
    expect(await s.repository.page(id, { limit: 50 })).toEqual([]);
  });

  it('an abandoned send that fails with a rewritten edit does not bring the outbox back', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const failing = gate<never>();
    vi.spyOn(s.backend, 'send').mockImplementationOnce(() => failing.promise);
    const sending = s.send.send(draft(id, 'hi'));
    await flush();
    s.send.forgetConversation(id);
    await s.repository.deleteConversation(id);
    failing.reject(new AppError('unreachable', 'down', { outcome: 'not-sent' }));
    await sending;
    expect(await s.repository.listOutbox()).toEqual([]);
  });

  it('a delete that lands while the acknowledged send is committing leaves nothing stored', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const commit = s.repository.commitOutgoing.bind(s.repository);
    const hold = gate();
    vi.spyOn(s.repository, 'commitOutgoing').mockImplementation(async (...args) => {
      await hold.promise;
      return commit(...args);
    });
    const sending = s.send.send(draft(id, 'hi'));
    await flush();
    await flush();
    s.send.forgetConversation(id);
    await s.repository.deleteConversation(id);
    hold.resolve();
    await sending;
    expect(await s.repository.page(id, { limit: 50 })).toEqual([]);
    expect(await s.repository.listOutbox()).toEqual([]);
    expect(outgoingCount(s)).toBe(0);
  });

  it('a delete that lands after the commit, while the extras finish, leaves nothing stored', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const get = s.repository.get.bind(s.repository);
    const hold = gate();
    let held = false;
    vi.spyOn(s.repository, 'get').mockImplementation(async (...args) => {
      const row = await get(...args);
      if (!held && row?.status === 'sent' && row.body === 'hi') {
        held = true;
        await hold.promise;
      }
      return row;
    });
    const sending = s.send.send(draft(id, 'hi'));
    await flush();
    await flush();
    s.send.forgetConversation(id);
    await s.repository.deleteConversation(id);
    hold.resolve();
    await sending;
    expect(await s.repository.page(id, { limit: 50 })).toEqual([]);
    expect(s.list(id).some((m) => m.body === 'hi')).toBe(false);
  });
});

describe('a chat blocked while a send is being staged', () => {
  it('is not sent to, and the message stays failed', async () => {
    const s = await setup();
    const id = s.conv('dm-priya');
    await s.history.open(id);
    const sendSpy = vi.spyOn(s.backend, 'send');
    const allocate = s.repository.allocateSeq.bind(s.repository);
    const hold = gate();
    vi.spyOn(s.repository, 'allocateSeq').mockImplementation(async () => {
      await hold.promise;
      return allocate();
    });
    const sending = s.send.send(draft(id, 'hi'));
    await flush();
    const peer = s.peerOf(id);
    s.stores.contacts
      .getState()
      .upsert({ ...s.stores.contacts.getState().byId[peer]!, blocked: true });
    hold.resolve();
    await sending;
    expect(sendSpy).not.toHaveBeenCalled();
    expect(s.list(id).at(-1)).toMatchObject({ body: 'hi', status: 'failed' });
  });
});

describe('deleting a message for me when storage fails', () => {
  it('keeps the message, the preview and the row, and reports it', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const target = s.list(id).at(-1)!;
    vi.spyOn(s.repository, 'delete').mockRejectedValue(new Error('disk'));
    await expect(s.send.deleteForMe(id, target)).resolves.toBeUndefined();
    expect(s.list(id).some((m) => m.id === target.id)).toBe(true);
    expect(s.stores.conversations.getState().lastMessage[id]?.id).toBe(target.id);
    expect(await s.repository.get(target.id)).toBeDefined();
    expect(s.onError).toHaveBeenCalledTimes(1);
  });
});

describe('reactions to the same message', () => {
  it('go to the backend one after the other, in the order they were made', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const target = s.list(id).at(-1)!;
    const log: string[] = [];
    const slow = gate();
    vi.spyOn(s.backend, 'react').mockImplementation(async (r) => {
      const name = r.remove ? 'remove' : 'add';
      log.push(`${name}:start`);
      if (!r.remove) await slow.promise;
      log.push(`${name}:end`);
    });
    const first = s.send.react(id, target, '👍');
    await flush();
    const second = s.send.react(id, target, '👍', true);
    await flush();
    expect(log).toEqual(['add:start']);
    slow.resolve();
    await Promise.all([first, second]);
    expect(log).toEqual(['add:start', 'add:end', 'remove:start', 'remove:end']);
  });
});

describe('a send cut off by a crash', () => {
  it('comes back as "may have sent", not as a plain failure', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    vi.spyOn(s.backend, 'send').mockImplementation(() => new Promise(() => undefined));
    void s.send.send(draft(id, 'hi'));
    await flush();
    await flush();
    const restarted = new SendService({
      backend: s.backend,
      repository: s.repository,
      stores: createStores(),
      clock: s.scheduler,
      onError: vi.fn(),
    });
    await restarted.restoreOutbox();
    const row = await s.repository.get(pendingMessageId('nonce-1'));
    expect(row).toMatchObject({ status: 'failed', sendUnconfirmed: true });
    expect(row).not.toHaveProperty('sendStarted');
  });

  it('a send that never started comes back as a plain failure', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const row = {
      id: pendingMessageId('early'),
      conversationId: id,
      authorId: s.selfId,
      sentAt: NOW,
      receivedAt: NOW,
      seq: await s.repository.allocateSeq(),
      body: 'early',
      ranges: [],
      attachments: [],
      reactions: [],
      status: 'pending',
      kind: 'normal',
      nonce: 'early',
    } satisfies Message;
    await s.repository.stageOutgoing(row, {
      nonce: 'early',
      input: { conversationId: id, body: 'early', ranges: [] },
      createdAt: NOW,
    });
    await s.send.restoreOutbox();
    const restored = await s.repository.get(row.id);
    expect(restored?.status).toBe('failed');
    expect(restored?.sendUnconfirmed).toBeUndefined();
  });

  it('a send that failed on its own leaves no marker behind', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    s.backend.failNext();
    await s.send.send(draft(id, 'hi'));
    const row = await s.repository.get(pendingMessageId('nonce-1'));
    expect(row?.status).toBe('failed');
    expect(row).not.toHaveProperty('sendStarted');
    expect(row?.sendUnconfirmed).toBeUndefined();
  });
});

describe('overlapping edits and deletes of one message', () => {
  const own = async (s: Setup) => {
    const id = s.conv('books');
    await s.history.open(id);
    await s.send.send(draft(id, 'orig'));
    const mine = s
      .list(id)
      .filter((m) => m.authorId === s.selfId)
      .at(-1)!;
    return { id, mine };
  };
  const bodyOf = (s: Setup, id: ConversationId, mid: string) =>
    s.list(id).find((m) => m.id === mid)?.body;

  it('a failed earlier edit does not undo a later one that went through', async () => {
    const s = await setup();
    const { id, mine } = await own(s);
    const first = gate<never>();
    vi.spyOn(s.backend, 'edit').mockImplementationOnce(() => first.promise);
    const slow = s.send.edit(id, mine.id, 'one');
    await flush();
    s.scheduler.advance(10);
    expect(await s.send.edit(id, mine.id, 'two')).toBe(true);
    first.reject(new Error('rejected'));
    expect(await slow).toBe(false);
    expect(bodyOf(s, id, mine.id)).toBe('two');
    expect((await s.repository.get(mine.id))?.body).toBe('two');
  });

  it('a failed later edit goes back to the last confirmed text, not the unconfirmed one', async () => {
    const s = await setup();
    const { id, mine } = await own(s);
    const first = gate<never>();
    const second = gate<never>();
    vi.spyOn(s.backend, 'edit')
      .mockImplementationOnce(() => first.promise)
      .mockImplementationOnce(() => second.promise);
    const a = s.send.edit(id, mine.id, 'one');
    await flush();
    s.scheduler.advance(10);
    const b = s.send.edit(id, mine.id, 'two');
    await flush();
    first.reject(new Error('rejected'));
    await a;
    expect(bodyOf(s, id, mine.id)).toBe('two');
    second.reject(new Error('rejected'));
    await b;
    expect(bodyOf(s, id, mine.id)).toBe('orig');
  });

  it('a failed earlier delete does not undo a later one that went through', async () => {
    const s = await setup();
    const { id, mine } = await own(s);
    const first = gate<never>();
    vi.spyOn(s.backend, 'deleteForEveryone').mockImplementationOnce(() => first.promise);
    const slow = s.send.deleteForEveryone(id, mine);
    await flush();
    expect(await s.send.deleteForEveryone(id, mine)).toBe(true);
    first.reject(new Error('rejected'));
    expect(await slow).toBe(false);
    expect(s.list(id).find((m) => m.id === mine.id)?.deleted).toBe(true);
    expect((await s.repository.get(mine.id))?.deleted).toBe(true);
  });

  it('a failed delete still brings the message back', async () => {
    const s = await setup();
    const { id, mine } = await own(s);
    vi.spyOn(s.backend, 'deleteForEveryone').mockRejectedValueOnce(new Error('rejected'));
    expect(await s.send.deleteForEveryone(id, mine)).toBe(false);
    expect(s.list(id).find((m) => m.id === mine.id)).toMatchObject({ body: 'orig' });
    expect(s.list(id).find((m) => m.id === mine.id)?.deleted).toBeUndefined();
  });
});

describe('a send acknowledged but not recorded, finished after a restart', () => {
  it('the finished row no longer carries the send-started mark', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    vi.spyOn(s.backend, 'send').mockImplementation(() => new Promise(() => undefined));
    void s.send.send(draft(id, 'hi'));
    await flush();
    await flush();
    const restarted = new SendService({
      backend: s.backend,
      repository: s.repository,
      stores: s.stores,
      clock: s.scheduler,
      onError: vi.fn(),
      sentMarkers: {
        get: () => ({ sentAt: NOW + 5 }),
        set: () => undefined,
        clear: () => undefined,
      },
    } as unknown as ConstructorParameters<typeof SendService>[0]);
    await restarted.restoreOutbox();
    const row = await s.repository.get(messageId(s.selfId, NOW + 5));
    expect(row).toMatchObject({ status: 'sent' });
    expect(row).not.toHaveProperty('sendStarted');
  });
});

describe('changes made on a message that was still sending', () => {
  /** A send held at the backend until `release` is called; the message is pending until then. */
  const heldSend = async (s: Setup, text: string) => {
    const id = s.conv('books');
    await s.history.open(id);
    const hold = gate<never>();
    const realSend = s.backend.send.bind(s.backend);
    vi.spyOn(s.backend, 'send').mockImplementationOnce(async (i) => {
      await hold.promise.catch(() => undefined);
      return realSend(i);
    });
    void s.send.send(draft(id, text));
    await flush();
    const pending = s.list(id).at(-1)!;
    const release = async () => {
      hold.resolve(undefined as never);
      for (let i = 0; i < 20; i++) await flush();
      return s
        .list(id)
        .filter((m) => m.authorId === s.selfId && !isPendingMessageId(m.id))
        .at(-1)!;
    };
    return { id, pending, release };
  };

  it('a reaction queued on it and one made on the real id keep their order', async () => {
    const s = await setup();
    const { id, pending, release } = await heldSend(s, 'hi');
    const log: string[] = [];
    const slow = gate();
    vi.spyOn(s.backend, 'react').mockImplementation(async (r) => {
      log.push(`${r.emoji}:start`);
      if (r.emoji === 'A') await slow.promise;
      log.push(`${r.emoji}:end`);
    });
    const first = s.send.react(id, pending, 'A');
    await flush();
    const real = await release();
    const second = s.send.react(id, real, 'B');
    for (let i = 0; i < 5; i++) await flush();
    slow.resolve();
    await Promise.all([first, second]);
    expect(log).toEqual(['A:start', 'A:end', 'B:start', 'B:end']);
  });

  it('a failed edit queued on it does not undo a later edit made on the real id', async () => {
    const s = await setup();
    const { id, pending, release } = await heldSend(s, 'orig');
    const e1 = gate<never>();
    vi.spyOn(s.backend, 'edit').mockImplementationOnce(() => e1.promise);
    void s.send.edit(id, pending.id, 'one');
    await flush();
    const real = await release();
    s.scheduler.advance(10);
    expect(await s.send.edit(id, real.id, 'two')).toBe(true);
    e1.reject(new Error('rejected'));
    for (let i = 0; i < 10; i++) await flush();
    expect(s.list(id).find((m) => m.id === real.id)?.body).toBe('two');
    expect((await s.repository.get(real.id))?.body).toBe('two');
    expect((s.send as unknown as { sequences: Map<string, unknown> }).sequences.size).toBe(0);
  });
});

describe('reactions to one message during an outage', () => {
  it('the ones queued behind a call that got no answer fail at once', async () => {
    vi.useFakeTimers();
    try {
      const s = await setup();
      const id = s.conv('books');
      await s.history.open(id);
      const target = s.list(id).at(-1)!;
      const calls: string[] = [];
      const first = gate<never>();
      vi.spyOn(s.backend, 'react').mockImplementation((r) => {
        calls.push(r.emoji);
        return first.promise;
      });
      const a = s.send.react(id, target, 'A');
      const b = s.send.react(id, target, 'B');
      const c = s.send.react(id, target, 'C');
      await vi.advanceTimersByTimeAsync(1);
      first.reject(new AppError('timeout', 'no answer'));
      await vi.advanceTimersByTimeAsync(1);
      expect(await Promise.all([a, b, c])).toEqual([false, false, false]);
      expect(calls).toEqual(['A']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('a call that was answered with a refusal does not fail the ones behind it', async () => {
    const s = await setup();
    const id = s.conv('books');
    await s.history.open(id);
    const target = s.list(id).at(-1)!;
    const calls: string[] = [];
    vi.spyOn(s.backend, 'react').mockImplementation((r) => {
      calls.push(r.emoji);
      return r.emoji === 'A'
        ? Promise.reject(new AppError('protocol', 'refused', { outcome: 'not-sent' }))
        : Promise.resolve();
    });
    const a = s.send.react(id, target, 'A');
    const b = s.send.react(id, target, 'B');
    expect(await Promise.all([a, b])).toEqual([false, true]);
    expect(calls).toEqual(['A', 'B']);
  });
});
