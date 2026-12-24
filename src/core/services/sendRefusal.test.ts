/**
 * Nothing is sent into a conversation that cannot be sent to (M1): blocked, a group left, or an
 * announcement group the user may not write in. Each path that sends asks at the moment of
 * sending, from the stores as they are then (a chat can be blocked on the phone after an editor,
 * a Retry or a question was already on screen). A message request is not refused: writing to one
 * accepts it.
 */
import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { AppError, ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores, messagesSelectors } from '@/core/stores';
import { MAX_BODY_BYTES, type ConversationId, type Message } from '@/core/domain';
import { HistoryService } from './HistoryService';
import { MESSAGE_TOO_LONG, SendService } from './SendService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

async function setup(latencyMs = 0) {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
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
  if (latencyMs) Object.assign(backend, { latencyMs });
  let n = 0;
  const send = new SendService({
    backend,
    repository,
    stores,
    clock: scheduler,
    onError,
    newNonce: () => `nonce-${++n}`,
  });
  const history = new HistoryService({ backend, repository, stores, pageSize: 20, onError });
  const selfId = backend.world.self.id;
  const conv = (key: string) => backend.world.conversationIds.get(key)!;
  const peerOf = (id: ConversationId) =>
    backend.world.conversations.get(id)!.memberIds.find((m) => m !== selfId)!;
  const list = (id: ConversationId) => messagesSelectors.list(id)(stores.messages.getState());
  const setBlocked = (id: ConversationId, blocked: boolean) => {
    const peer = peerOf(id);
    const { blocked: _old, ...contact } = stores.contacts.getState().byId[peer]!;
    stores.contacts.getState().upsert(blocked ? { ...contact, blocked: true } : contact);
  };
  const draft = (conversationId: ConversationId, text: string) => ({
    conversationId,
    text,
    mentionIds: [],
    attachments: [],
  });
  return {
    scheduler,
    backend,
    stores,
    send,
    history,
    selfId,
    conv,
    list,
    setBlocked,
    draft,
    onError,
  };
}

const refusal = { name: 'AppError', kind: 'user' };

describe('SendService: a chat that cannot be sent to', () => {
  it('refuses a message, a sticker and a poll in a blocked chat, staging nothing', async () => {
    const { backend, send, history, conv, list, setBlocked, draft } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    setBlocked(id, true);
    const sent = vi.spyOn(backend, 'send');
    const before = list(id).length;
    const error = await send.send(draft(id, 'hello')).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(AppError);
    expect(error).toMatchObject(refusal);
    await expect(
      send.sendSticker({ conversationId: id, sticker: { packId: 'p', stickerId: 1 } }),
    ).rejects.toMatchObject(refusal);
    await expect(
      send.sendPoll({
        conversationId: id,
        poll: { question: 'q?', options: ['a', 'b'], allowMultiple: false },
      }),
    ).rejects.toMatchObject(refusal);
    expect(sent).not.toHaveBeenCalled();
    expect(list(id)).toHaveLength(before);
  });

  it('refuses a message in a group that was left and in an announcement group, sends to one that allows it', async () => {
    const { backend, stores, send, history, selfId, conv, draft } = await setup();
    const id = conv('allotment');
    await history.open(id);
    const group = stores.conversations.getState().byId[id]!;
    const sent = vi.spyOn(backend, 'send');
    stores.conversations.getState().upsert({ ...group, left: true });
    await expect(send.send(draft(id, 'hi'))).rejects.toMatchObject(refusal);
    stores.conversations.getState().upsert({
      ...group,
      adminIds: group.adminIds.filter((a) => a !== selfId),
      permissions: {
        addMember: 'every-member',
        editDetails: 'every-member',
        sendMessages: 'only-admins',
      },
    });
    await expect(send.send(draft(id, 'hi'))).rejects.toMatchObject(refusal);
    expect(sent).not.toHaveBeenCalled();
    stores.conversations.getState().upsert(group);
    expect(await send.send(draft(id, 'hi'))).not.toBeNull();
    expect(sent).toHaveBeenCalledTimes(1);
  });

  it('still sends to a message request: writing to it accepts it', async () => {
    const { send, history, stores, conv, draft } = await setup();
    const id = conv('request-dm');
    await history.open(id);
    expect(await send.send(draft(id, 'hello'))).not.toBeNull();
    expect(stores.local.getState().acceptedChats[id]).toBeDefined();
  });

  it('refuses a disappearing-messages change in a blocked chat and in a group that was left', async () => {
    const { backend, stores, send, history, conv, setBlocked } = await setup();
    const dm = conv('dm-priya');
    await history.open(dm);
    const update = vi.spyOn(backend, 'updateConversation');
    setBlocked(dm, true);
    expect(await send.updateConversation(dm, { expireTimerSec: 3600 })).toBe(false);
    setBlocked(dm, false);
    const group = stores.conversations.getState().byId[conv('allotment')]!;
    stores.conversations.getState().upsert({ ...group, left: true });
    expect(await send.updateConversation(group.id, { expireTimerSec: 3600 })).toBe(false);
    expect(update).not.toHaveBeenCalled();
    expect(await send.updateConversation(dm, { expireTimerSec: 3600 })).toBe(true);
    expect(update).toHaveBeenCalledTimes(1);
  });

  it('lets a member change the details of an announcement group whose details every member may edit', async () => {
    const { backend, stores, send, history, selfId, conv } = await setup();
    const id = conv('allotment');
    await history.open(id);
    const group = stores.conversations.getState().byId[id]!;
    stores.conversations.getState().upsert({
      ...group,
      adminIds: group.adminIds.filter((a) => a !== selfId),
      permissions: {
        addMember: 'every-member',
        editDetails: 'every-member',
        sendMessages: 'only-admins',
      },
    });
    const update = vi.spyOn(backend, 'updateConversation');
    expect(await send.updateConversation(id, { expireTimerSec: 3600 })).toBe(true);
    expect(update).toHaveBeenCalledTimes(1);
  });

  it('a failed message is not retried into a chat blocked since; unblocking lets Retry send it', async () => {
    const { backend, send, history, conv, list, setBlocked, draft } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    backend.failNext();
    await send.send(draft(id, 'flaky'));
    expect(list(id).at(-1)?.status).toBe('failed');
    setBlocked(id, true);
    const sent = vi.spyOn(backend, 'send');
    await expect(send.retry(id, 'nonce-1')).rejects.toMatchObject(refusal);
    expect(sent).not.toHaveBeenCalled();
    expect(list(id).at(-1)?.status).toBe('failed');
    setBlocked(id, false);
    await send.retry(id, 'nonce-1');
    expect(sent).toHaveBeenCalledTimes(1);
    expect(list(id).at(-1)?.status).toBe('sent');
  });

  it('refuses an edit, a reaction, a pin and a delete for everyone in a blocked chat, changing nothing', async () => {
    const { backend, send, history, conv, list, setBlocked, draft } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    await send.send(draft(id, 'mine'));
    const mine = (): Message => list(id).at(-1)!;
    const before = mine();
    setBlocked(id, true);
    const edit = vi.spyOn(backend, 'edit');
    const react = vi.spyOn(backend, 'react');
    const pin = vi.spyOn(backend, 'pinMessage');
    const remove = vi.spyOn(backend, 'deleteForEveryone');
    expect(await send.edit(id, before.id, 'changed')).toBe(false);
    expect(await send.react(id, before, '👍')).toBe(false);
    expect(await send.toggleReaction(id, before, '👍')).toBe(false);
    expect(await send.pin(id, before, true)).toBe(false);
    expect(await send.deleteForEveryone(id, before)).toBe(false);
    expect(edit).not.toHaveBeenCalled();
    expect(react).not.toHaveBeenCalled();
    expect(pin).not.toHaveBeenCalled();
    expect(remove).not.toHaveBeenCalled();
    expect(mine()).toEqual(before);
    // Unblocked, the same calls go through.
    setBlocked(id, false);
    expect(await send.react(id, before, '👍')).toBe(true);
    expect(react).toHaveBeenCalledTimes(1);
  });

  it('refuses a vote and the end of a poll in a blocked chat, and an admin delete', async () => {
    const { backend, stores, send, history, selfId, conv, list, draft } = await setup();
    const id = conv('allotment');
    await history.open(id);
    const group = stores.conversations.getState().byId[id]!;
    stores.conversations.getState().upsert({ ...group, adminIds: [selfId] });
    await send.sendPoll({
      conversationId: id,
      poll: { question: 'q?', options: ['a', 'b'], allowMultiple: false },
    });
    await send.send(draft(id, 'x'));
    const poll = list(id).find((m) => m.poll !== undefined)!;
    const other = list(id).find((m) => m.authorId !== selfId && m.kind === 'normal')!;
    stores.conversations.getState().upsert({ ...group, adminIds: [selfId], blocked: true });
    const vote = vi.spyOn(backend, 'votePoll');
    const terminate = vi.spyOn(backend, 'terminatePoll');
    const adminDelete = vi.spyOn(backend, 'adminDelete');
    expect(await send.votePoll(id, poll, [0])).toBe('failed');
    expect(await send.endPoll(id, poll)).toBe('failed');
    expect(await send.adminDelete(id, other)).toBe(false);
    expect(vote).not.toHaveBeenCalled();
    expect(terminate).not.toHaveBeenCalled();
    expect(adminDelete).not.toHaveBeenCalled();
    expect(list(id).find((m) => m.id === poll.id)?.poll?.ended).not.toBe(true);
  });

  it('a change queued on a message still sending is dropped when the chat was blocked before the answer', async () => {
    const { scheduler, backend, send, history, conv, list, setBlocked, draft } = await setup(100);
    const id = conv('dm-priya');
    await history.open(id);
    const react = vi.spyOn(backend, 'react');
    const sending = send.send(draft(id, 'on its way'));
    await new Promise<void>((r) => setTimeout(r, 0));
    expect(list(id).at(-1)?.status).toBe('pending');
    expect(await send.react(id, list(id).at(-1)!, '👍')).toBe(true);
    setBlocked(id, true);
    for (let i = 0; i < 4; i++) {
      scheduler.advance(100);
      await new Promise<void>((r) => setTimeout(r, 0));
    }
    await sending;
    await send.settled();
    expect(react).not.toHaveBeenCalled();
    expect(list(id).at(-1)?.reactions).toEqual([]);
  });
});

describe('SendService: a text over 64 KiB', () => {
  const fits = 'é'.repeat(MAX_BODY_BYTES / 2);
  const tooLong = `${fits}a`;
  const refused = { kind: 'user', message: MESSAGE_TOO_LONG };

  it('is refused on send and on saving an edit, counted as what would go out', async () => {
    const { backend, send, history, conv, list, draft } = await setup();
    const id = conv('dm-priya');
    await history.open(id);
    const sent = vi.spyOn(backend, 'send');
    const before = list(id).length;
    await expect(send.send(draft(id, tooLong))).rejects.toMatchObject(refused);
    expect(sent).not.toHaveBeenCalled();
    expect(list(id)).toHaveLength(before);
    // Markdown markers don't go out, so they don't count.
    await send.send({ ...draft(id, `**${fits}**`), format: 'markdown' as const });
    expect(list(id)).toHaveLength(before + 1);
    const own = list(id).at(-1)!;
    const edited = vi.spyOn(backend, 'edit');
    await expect(send.edit(id, own.id, tooLong)).rejects.toMatchObject(refused);
    expect(edited).not.toHaveBeenCalled();
  });
});
