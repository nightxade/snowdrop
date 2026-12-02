/**
 * The local preview URLs of a send (the object URLs the composer makes): one owner, the send
 * service, and one release, and none of them ever reaches storage (P9, D3).
 */
import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import type { SendInput, SendResult } from '@/core/backend';
import { ManualScheduler } from '@/core/lib';
import {
  IdbMessageRepository,
  MemoryMessageRepository,
  type MessageRepository,
} from '@/core/persistence';
import { createStores, messagesSelectors } from '@/core/stores';
import { pendingMessageId, type ConversationId } from '@/core/domain';
import { HistoryService } from './HistoryService';
import { SendService } from './SendService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

async function setup(repository: MessageRepository = new MemoryMessageRepository()) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const stores = createStores();
  const onError = vi.fn();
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
  const make = () =>
    new SendService({
      backend,
      repository,
      stores,
      clock: scheduler,
      onError,
      newNonce: () => `nonce-${++n}`,
    });
  const history = new HistoryService({ backend, repository, stores, pageSize: 20, onError });
  const conv = (key: string) => backend.world.conversationIds.get(key)!;
  return { backend, repository, stores, send: make(), make, history, conv, onError };
}

const file = (name: string, previewUrl: string, size = 3) => ({
  fileName: name,
  contentType: 'audio/mpeg',
  data: new Blob([new Uint8Array(size)], { type: 'audio/mpeg' }),
  previewUrl,
});

const draft = (conversationId: ConversationId, attachments: ReturnType<typeof file>[]) => ({
  conversationId,
  text: '',
  mentionIds: [],
  attachments,
});

/** The transport answering with attachments that have no URL (everything but a thumbnailed image). */
function withoutUrls(backend: MockBackend): void {
  const send = backend.send.bind(backend);
  vi.spyOn(backend, 'send').mockImplementation(async (input: SendInput): Promise<SendResult> => {
    const result = await send(input);
    return {
      ...result,
      attachments: (result.attachments ?? []).map(({ url: _url, ...rest }) => rest),
    };
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('a send that does not go out releases its local previews', () => {
  it('releases them for a file refused as empty, once each', async () => {
    const { send, history, conv } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    await expect(
      send.send(draft(id, [file('a.mp3', 'blob:a', 0), file('b.mp3', 'blob:b')])),
    ).rejects.toMatchObject({ kind: 'user' });
    expect(revoke.mock.calls.map(([url]) => url).sort()).toEqual(['blob:a', 'blob:b']);
  });

  it('releases them for more files than a message may carry', async () => {
    const { send, history, conv } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    const many = Array.from({ length: 33 }, (_, i) => file(`f${i}.mp3`, `blob:f${i}`));
    await expect(send.send(draft(id, many))).rejects.toMatchObject({ kind: 'user' });
    expect(revoke).toHaveBeenCalledTimes(33);
  });

  it('releases them, and the link preview picture, when the send is refused for the chat', async () => {
    const { send, history, conv, backend, stores } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const peer = backend.world.conversations
      .get(id)!
      .memberIds.find((m) => m !== backend.world.self.id)!;
    stores.contacts.getState().upsert({ ...stores.contacts.getState().byId[peer]!, blocked: true });
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    await expect(
      send.send({
        ...draft(id, [file('a.mp3', 'blob:a')]),
        preview: {
          url: 'https://example.com',
          title: 't',
          image: { contentType: 'image/png', data: new Blob(['x']), previewUrl: 'blob:p' },
        },
      }),
    ).rejects.toMatchObject({ kind: 'user' });
    expect(revoke.mock.calls.map(([url]) => url).sort()).toEqual(['blob:a', 'blob:p']);
  });

  it('releases them when the message cannot be saved to send', async () => {
    const { send, history, conv, repository } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    vi.spyOn(repository, 'stageOutgoing').mockRejectedValue(new Error('disk'));
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    await expect(send.send(draft(id, [file('a.mp3', 'blob:a')]))).rejects.toThrow('disk');
    expect(revoke.mock.calls.map(([url]) => url)).toEqual(['blob:a']);
  });

  it('keeps them while a failed message waits for Retry, and releases them when it is discarded', async () => {
    const { send, history, conv, backend } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    backend.failNext();
    const nonce = await send.send(draft(id, [file('a.mp3', 'blob:a')]));
    expect(nonce).not.toBeNull();
    expect(revoke).not.toHaveBeenCalled();
    await send.discard(id, nonce!);
    expect(revoke.mock.calls.map(([url]) => url)).toEqual(['blob:a']);
  });

  it('releases them when a failed message is dropped with its chat', async () => {
    const { send, history, conv, backend } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    backend.failNext();
    await send.send(draft(id, [file('a.mp3', 'blob:a')]));
    send.forgetConversation(id);
    expect(revoke.mock.calls.map(([url]) => url)).toEqual(['blob:a']);
  });
});

describe('a sent message keeps no local URL in storage', () => {
  it('shows the local URL of an acknowledged file this session, but stores none', async () => {
    const { send, history, conv, backend, repository, stores } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    withoutUrls(backend);
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    await send.send(draft(id, [file('a.mp3', 'blob:a')]));
    const row = messagesSelectors.list(id)(stores.messages.getState()).at(-1);
    expect(row?.status).toBe('sent');
    expect(row?.attachments[0]?.url).toBe('blob:a');
    const stored = await repository.page(id, { limit: 5 });
    expect(stored.at(-1)?.attachments[0]?.url).toBeUndefined();
    expect(revoke).not.toHaveBeenCalled();
  });

  it('stores no local URL for a pending or failed row, and Retry after a restart sends the stored file', async () => {
    const first = await setup();
    const id = first.conv('dm-priya');
    await first.history.open(id);
    first.backend.failNext();
    const nonce = await first.send.send(draft(id, [file('a.mp3', 'blob:a')]));
    const pending = await first.repository.get(pendingMessageId(nonce!));
    expect(pending?.status).toBe('failed');
    expect(pending?.attachments[0]?.url).toBeUndefined();
    const [entry] = await first.repository.listOutbox();
    expect(JSON.stringify(entry?.input)).not.toContain('blob:');

    // A restart: a new service on the same storage.
    const again = first.make();
    expect(await again.restoreOutbox()).toBe(1);
    const sendSpy = vi.spyOn(first.backend, 'send');
    await again.retry(id, nonce!);
    expect(sendSpy).toHaveBeenCalledTimes(1);
    expect(sendSpy.mock.calls[0]?.[0].attachments?.[0]?.data.size).toBe(3);
    expect(await first.repository.get(pendingMessageId(nonce!))).toBeUndefined();
  });

  it('keeps the bytes of a sent voice note and file, so they are there after a restart', async () => {
    const name = 'snowdrop-sent-local-media';
    const first = await IdbMessageRepository.open(name);
    const { send, history, conv, backend } = await setup(first);
    const id = conv('dm-priya');
    await history.open(id);
    withoutUrls(backend);
    await send.send(draft(id, [file('voice.mp3', 'blob:v', 5)]));
    await send.send({
      ...draft(id, []),
      attachments: [
        {
          fileName: 'notes.txt',
          contentType: 'text/plain',
          data: new Blob(['hello']),
          previewUrl: 'blob:f',
        },
      ],
    });
    first.close();

    const again = await IdbMessageRepository.open(name);
    const rows = (await again.page(id, { limit: 5 })).filter((m) => m.attachments.length > 0);
    expect(rows).toHaveLength(2);
    const [voice, text] = rows.map((m) => m.attachments[0]!);
    for (const a of [voice!, text!]) {
      expect(a.url).toBeUndefined();
      expect(a.original).toBe(true);
    }
    expect((await again.readSentMedia(voice!.id, voice!.contentType))?.size).toBe(5);
    expect(await (await again.readSentMedia(text!.id, text!.contentType))?.text()).toBe('hello');
    again.close();
  });
});
