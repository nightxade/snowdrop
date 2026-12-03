import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { SignalCliError } from '@/core/backend/signal-cli/errors';
import { messageId, type Attachment, type ConversationId, type Message } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { createMemoryStorage, MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { AttachmentCleanup } from './AttachmentCleanup';
import { DeletedMessages } from './deletedMessages';
import { ExpiryService } from './ExpiryService';
import { ReceiptBuffer } from './ReceiptBuffer';
import { SendService } from './SendService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

const att = (id: string, extra: Partial<Attachment> = {}): Attachment => ({
  id,
  contentType: 'image/jpeg',
  ...extra,
});

const message = (
  conversationId: ConversationId,
  authorId: string,
  sentAt: number,
  extra: Partial<Message> = {},
): Message => ({
  id: messageId(authorId, sentAt),
  conversationId,
  authorId,
  sentAt,
  receivedAt: NOW,
  body: 'hello',
  ranges: [],
  attachments: [],
  reactions: [],
  status: 'read',
  kind: 'normal',
  ...extra,
});

async function setup(options: { feature?: boolean } = {}) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  backend.capabilities.setFeature('deleteSync', true);
  backend.capabilities.setFeature('attachmentDelete', options.feature ?? true);
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const cleanup = new AttachmentCleanup({ backend, repository, onError });
  const releaseAttachments = (messages: readonly Message[]) => {
    cleanup.release(messages);
  };
  const deleted = new DeletedMessages(createMemoryStorage(), () => 'test');
  const receipts = new ReceiptBuffer();
  const expiry = new ExpiryService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    releaseAttachments,
    onError,
  });
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    receipts,
    expiry,
    deleted,
    releaseAttachments,
    onError,
  });
  await sync.start();
  const send = new SendService({
    backend,
    repository,
    stores,
    clock: scheduler,
    receipts,
    releaseAttachments,
    onError,
  });
  const conv = backend.world.conversationIds.get('crux')!;
  const selfId = backend.world.self.id;
  const peer = backend.world.conversations.get(conv)!.memberIds.find((m) => m !== selfId)!;
  for (const m of await repository.page(conv, { limit: 5_000 })) await repository.delete(m.id);
  const arrive = async (m: Message) => {
    if (!stores.messages.getState().windows[conv]?.loaded)
      stores.messages
        .getState()
        .replaceWindow(conv, [], { hasMoreBefore: false, hasMoreAfter: false });
    backend.deliver(m);
    await sync.idle();
  };
  const attachmentDeleted = async (sentAt: number, named: Record<string, string>) => {
    backend.deliverDeleteForMe({
      messages: [],
      conversations: [],
      attachments: [{ conversationId: conv, authorId: peer, sentAt, ...named }],
    });
    await sync.idle();
    await cleanup.idle();
  };
  return {
    backend,
    repository,
    stores,
    sync,
    send,
    cleanup,
    deleted,
    onError,
    conv,
    peer,
    arrive,
    attachmentDeleted,
  };
}

describe('a synced single-attachment delete', () => {
  it('removes the attachment named by its client uuid and keeps the message', async () => {
    const t = await setup();
    await t.arrive(
      message(t.conv, t.peer, NOW + 1, {
        attachments: [att('a.jpg', { clientUuid: 'AAA=' }), att('b.jpg', { clientUuid: 'BBB=' })],
      }),
    );

    await t.attachmentDeleted(NOW + 1, { clientUuid: 'AAA=' });

    const stored = await t.repository.get(messageId(t.peer, NOW + 1));
    expect(stored?.attachments.map((a) => a.id)).toEqual(['b.jpg']);
    const window = t.stores.messages.getState().windows[t.conv]!;
    expect(window.byId[messageId(t.peer, NOW + 1)]?.attachments.map((a) => a.id)).toEqual([
      'b.jpg',
    ]);
    // Only the removed one is dropped from signal-cli; the partial delete leaves no tombstone.
    expect(t.backend.attachmentDeletes).toEqual([['a.jpg']]);
    expect(
      t.deleted.isDeleted({
        id: messageId(t.peer, NOW + 1),
        conversationId: t.conv,
        sentAt: NOW + 1,
      }),
    ).toBe(false);
    expect(t.onError).not.toHaveBeenCalled();
  });

  it('falls back to the digest when no client uuid matches', async () => {
    const t = await setup();
    await t.arrive(
      message(t.conv, t.peer, NOW + 1, {
        attachments: [att('a.jpg', { digest: 'DIG1' }), att('b.jpg', { digest: 'DIG2' })],
      }),
    );

    await t.attachmentDeleted(NOW + 1, { clientUuid: 'nope', digest: 'DIG2' });

    const stored = await t.repository.get(messageId(t.peer, NOW + 1));
    expect(stored?.attachments.map((a) => a.id)).toEqual(['a.jpg']);
  });

  it('changes nothing when it names no attachment of the message', async () => {
    const t = await setup();
    await t.arrive(
      message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg', { clientUuid: 'AAA=' })] }),
    );

    await t.attachmentDeleted(NOW + 1, { clientUuid: 'other' });
    await t.attachmentDeleted(NOW + 1, { plaintextHash: 'only-a-plaintext-hash' });
    await t.attachmentDeleted(NOW + 99, { clientUuid: 'AAA=' });

    const stored = await t.repository.get(messageId(t.peer, NOW + 1));
    expect(stored?.attachments).toHaveLength(1);
    expect(t.backend.attachmentDeletes).toEqual([]);
  });

  it('removes a message left with nothing to show, and remembers it for the archive', async () => {
    const t = await setup();
    await t.arrive(
      message(t.conv, t.peer, NOW + 1, {
        body: '',
        attachments: [att('a.jpg', { clientUuid: 'AAA=' })],
      }),
    );

    await t.attachmentDeleted(NOW + 1, { clientUuid: 'AAA=' });

    expect(await t.repository.get(messageId(t.peer, NOW + 1))).toBeUndefined();
    expect(
      t.deleted.isDeleted({
        id: messageId(t.peer, NOW + 1),
        conversationId: t.conv,
        sentAt: NOW + 1,
      }),
    ).toBe(true);
    expect(t.backend.attachmentDeletes).toEqual([['a.jpg']]);
  });

  it('keeps a message that still has text', async () => {
    const t = await setup();
    await t.arrive(
      message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg', { clientUuid: 'AAA=' })] }),
    );

    await t.attachmentDeleted(NOW + 1, { clientUuid: 'AAA=' });

    const stored = await t.repository.get(messageId(t.peer, NOW + 1));
    expect(stored?.body).toBe('hello');
    expect(stored?.attachments).toEqual([]);
  });
});

describe('what signal-cli keeps of a message that left for good', () => {
  it('is dropped when the user deletes the message for themselves', async () => {
    const t = await setup();
    const m = message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg'), att('b.jpg')] });
    await t.arrive(m);

    await t.send.deleteForMe(t.conv, m);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['a.jpg', 'b.jpg']]);
  });

  it('is dropped when a message is deleted for everyone', async () => {
    const t = await setup();
    await t.arrive(message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg')] }));

    t.backend.deliverMessageDeleted({
      conversationId: t.conv,
      authorId: t.peer,
      targetSentAt: NOW + 1,
    });
    await t.sync.idle();
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['a.jpg']]);
  });

  it('is left alone for an attachment another stored message still shows', async () => {
    const t = await setup();
    const gone = message(t.conv, t.peer, NOW + 1, {
      attachments: [att('shared.jpg'), att('own.jpg')],
    });
    await t.arrive(gone);
    await t.arrive(message(t.conv, t.peer, NOW + 2, { attachments: [att('shared.jpg')] }));

    await t.send.deleteForMe(t.conv, gone);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['own.jpg']]);
  });

  it('does nothing against a backend without the feature', async () => {
    const t = await setup({ feature: false });
    const m = message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg')] });
    await t.arrive(m);

    await t.send.deleteForMe(t.conv, m);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([]);
    expect(t.onError).not.toHaveBeenCalled();
  });

  it('reports a failure without undoing the delete', async () => {
    const t = await setup();
    const m = message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg')] });
    await t.arrive(m);
    t.backend.attachmentDeleteFailures.push(new Error('daemon gone'));

    await t.send.deleteForMe(t.conv, m);
    await t.cleanup.idle();

    expect(t.onError).toHaveBeenCalledTimes(1);
    expect(await t.repository.get(m.id)).toBeUndefined();
  });

  it('runs one scan for messages released in a burst', async () => {
    const t = await setup();
    const scan = vi.spyOn(t.repository, 'attachmentsInUse');

    t.cleanup.release([message(t.conv, t.peer, NOW + 1, { attachments: [att('a.jpg')] })]);
    t.cleanup.release([message(t.conv, t.peer, NOW + 2, { attachments: [att('b.jpg')] })]);
    t.cleanup.release([message(t.conv, t.peer, NOW + 3, { attachments: [att('c.jpg')] })]);
    await t.cleanup.idle();

    expect(scan).toHaveBeenCalledTimes(1);
    expect(t.backend.attachmentDeletes).toEqual([['a.jpg', 'b.jpg', 'c.jpg']]);
  });

  it('counts a message with no attachments as nothing to clean up', async () => {
    const t = await setup();
    const m = message(t.conv, t.peer, NOW + 1);
    await t.arrive(m);

    await t.send.deleteForMe(t.conv, m);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([]);
  });
});

describe('files nothing shows (quote thumbnails, contact avatars)', () => {
  it('are dropped with the message that named them', async () => {
    const t = await setup();
    const m = message(t.conv, t.peer, NOW + 1, {
      attachments: [att('a.jpg')],
      unshownAttachmentIds: ['thumb.jpg', 'avatar.jpg'],
    });
    await t.arrive(m);

    await t.send.deleteForMe(t.conv, m);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['a.jpg', 'thumb.jpg', 'avatar.jpg']]);
  });

  it('are left alone while another stored message still names them', async () => {
    const t = await setup();
    const gone = message(t.conv, t.peer, NOW + 1, { unshownAttachmentIds: ['thumb.jpg', 'x.jpg'] });
    await t.arrive(gone);
    await t.arrive(message(t.conv, t.peer, NOW + 2, { unshownAttachmentIds: ['thumb.jpg'] }));
    await t.arrive(message(t.conv, t.peer, NOW + 3, { attachments: [att('x.jpg')] }));

    await t.send.deleteForMe(t.conv, gone);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([]);
  });

  it('are dropped when the sender deletes the message for everyone', async () => {
    const t = await setup();
    await t.arrive(message(t.conv, t.peer, NOW + 1, { unshownAttachmentIds: ['thumb.jpg'] }));

    t.backend.deliverMessageDeleted({
      conversationId: t.conv,
      authorId: t.peer,
      targetSentAt: NOW + 1,
    });
    await t.sync.idle();
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['thumb.jpg']]);
  });
});

describe('a cleanup that meets a bad id or a failing call', () => {
  const ids = (n: number, prefix = 'f') => Array.from({ length: n }, (_, i) => `${prefix}${i}.jpg`);
  const holding = (t: Awaited<ReturnType<typeof setup>>, sentAt: number, list: string[]) =>
    message(t.conv, t.peer, sentAt, { attachments: list.map((id) => att(id)) });

  it('never sends an id the desktop shell would refuse, and sends the rest', async () => {
    const t = await setup();

    t.cleanup.release([
      holding(t, NOW + 1, [
        'ok.jpg',
        'a/b.jpg',
        'x..y.jpg',
        'ctl\u0001.jpg',
        'k.ex t',
        'z'.repeat(600),
      ]),
    ]);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([['ok.jpg', 'k.ex t']]);
    expect(t.onError).toHaveBeenCalledTimes(1);
    const [error, context] = t.onError.mock.calls[0] as [Error, string];
    expect(`${error.message} ${context}`).not.toMatch(/a\/b|x\.\.y|ctl|zzzz|ok\.jpg/u);
  });

  it('goes on with the next batch after one fails, and tries the failed ids again on the next release', async () => {
    const t = await setup();
    const many = ids(450);
    t.backend.attachmentDeleteFailures.push(new Error('daemon busy'));

    t.cleanup.release([holding(t, NOW + 1, many)]);
    await t.cleanup.idle();

    // The first batch of 200 failed; the other two went through.
    expect(t.backend.attachmentDeletes).toEqual([many.slice(200, 400), many.slice(400)]);
    expect(t.onError).toHaveBeenCalledTimes(1);

    t.cleanup.release([holding(t, NOW + 2, ['next.jpg'])]);
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes.slice(2)).toEqual([many.slice(0, 200), ['next.jpg']]);
  });

  it('tries the failed ids again on connect, and nothing when none failed', async () => {
    const t = await setup();
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([]);

    t.backend.attachmentDeleteFailures.push(new Error('daemon busy'));
    t.cleanup.release([holding(t, NOW + 1, ['a.jpg'])]);
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([]);

    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([['a.jpg']]);
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([['a.jpg']]);
  });

  it('gives up on an id after a few failed tries, and says so', async () => {
    const t = await setup();
    for (let i = 0; i < 3; i++) t.backend.attachmentDeleteFailures.push(new Error('no'));

    t.cleanup.release([holding(t, NOW + 1, ['a.jpg'])]);
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();

    expect(t.backend.attachmentDeletes).toEqual([]);
    // Three failures and the report that the id was given up on.
    expect(t.onError).toHaveBeenCalledTimes(4);
  });

  it('does not spend an attempt while signal-cli cannot be reached', async () => {
    const t = await setup();
    const down = () => new SignalCliError('unreachable', 'Cannot reach signal-cli');
    t.backend.attachmentDeleteFailures.push(down(), down(), down(), down());

    t.cleanup.release([holding(t, NOW + 1, ['first.jpg'])]);
    await t.cleanup.idle();
    t.cleanup.release([holding(t, NOW + 2, ['second.jpg'])]);
    await t.cleanup.idle();
    t.cleanup.release([holding(t, NOW + 3, ['third.jpg'])]);
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([]);

    // Back up: connect retries all of them, nothing was given up on.
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes.flat().sort()).toEqual([
      'first.jpg',
      'second.jpg',
      'third.jpg',
    ]);
  });

  it('spends an attempt only for an error signal-cli answered with', async () => {
    const t = await setup();
    const refused = () => new SignalCliError('internal', 'refused', { code: -32603 });
    t.backend.attachmentDeleteFailures.push(refused(), refused(), refused());

    t.cleanup.release([holding(t, NOW + 1, ['a.jpg'])]);
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();
    t.cleanup.retry();
    await t.cleanup.idle();
    // Three answered failures: given up on, and said so.
    expect(t.onError).toHaveBeenCalledTimes(4);
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([]);
  });

  it('keeps only a bounded number of failed ids', async () => {
    const t = await setup();
    t.backend.attachmentDeleteFailures.push(...Array.from({ length: 11 }, () => new Error('no')));

    t.cleanup.release([holding(t, NOW + 1, ids(2_100))]);
    await t.cleanup.idle();
    t.backend.attachmentDeleteFailures.length = 0;
    t.cleanup.retry();
    await t.cleanup.idle();

    const retried = t.backend.attachmentDeletes.flat();
    expect(retried).toHaveLength(2_000);
  });

  it('retries nothing against a backend without the feature', async () => {
    const t = await setup({ feature: false });
    t.cleanup.retry();
    await t.cleanup.idle();
    expect(t.backend.attachmentDeletes).toEqual([]);
  });
});
