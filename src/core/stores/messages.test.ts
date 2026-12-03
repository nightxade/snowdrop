import { describe, expect, it } from 'vitest';
import { isPendingMessageId, messageId, pendingMessageId, type Message } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { createMessagesStore, createRenderItemsSelector, messagesSelectors } from './messages';

const conv = conversationIdFor('c');
const m = (authorId: string, seq: number, extra = {}) =>
  makeMessage({ conversationId: conv, authorId, sentAt: seq * 1000, seq, ...extra });
const seqs = (store: ReturnType<typeof createMessagesStore>) =>
  messagesSelectors
    .list(conv)(store.getState())
    .map((x) => x.seq);

describe('messagesStore windows', () => {
  it('remembers removed ids as gone, but not ids that were only evicted or closed', () => {
    const store = createMessagesStore(2);
    const [a, b, c, d] = [m('a', 10), m('a', 20), m('a', 30), m('a', 40)] as [
      Message,
      Message,
      Message,
      Message,
    ];
    store.getState().replaceWindow(conv, [a, b], { hasMoreBefore: false, hasMoreAfter: false });
    expect(store.getState().appendLive(c)).toBe(true); // evicts a
    expect(store.getState().gone).toEqual({});
    store.getState().remove(conv, b.id);
    expect(store.getState().gone).toEqual({ [b.id]: true });
    store.getState().removeMany(conv, [c.id, d.id]);
    // d was never in the window: it is still a removed message (see the next test).
    expect(Object.keys(store.getState().gone).sort()).toEqual([b.id, c.id, d.id].sort());
    store.getState().closeWindow(conv);
    expect(Object.keys(store.getState().gone)).toHaveLength(3);
  });

  it('remembers an id removed outside every loaded window as gone, leaving windows alone', () => {
    const store = createMessagesStore();
    const [a, b, c] = [m('a', 10), m('a', 20), m('a', 30)] as [Message, Message, Message];
    store.getState().replaceWindow(conv, [], { hasMoreBefore: true, hasMoreAfter: false });
    const before = store.getState().windows;
    store.getState().remove(conv, a.id);
    store.getState().removeMany(conv, [b.id, c.id]);
    expect(Object.keys(store.getState().gone).sort()).toEqual([a.id, b.id, c.id].sort());
    expect(store.getState().windows).toBe(before);
    // A conversation with no window at all is left alone: nothing there changes for any reader.
    store.getState().remove(conversationIdFor('never-opened'), m('z', 1).id);
    expect(Object.keys(store.getState().gone)).toHaveLength(3);
  });

  it('orders by seq across pages and live appends', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 30), m('b', 40)], { hasMoreBefore: true, hasMoreAfter: false });
    store.getState().prependPage(conv, [m('a', 10), m('b', 20)], false);
    expect(store.getState().appendLive(m('b', 50))).toBe(true);
    expect(seqs(store)).toEqual([10, 20, 30, 40, 50]);
    expect(store.getState().windows[conv]).toMatchObject({
      loaded: true,
      hasMoreBefore: false,
      anchoredToPresent: true,
    });
  });

  it("puts a backfilled page below everything stored, whatever the senders' clocks say", () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 3), m('b', 4)], { hasMoreBefore: true, hasMoreAfter: false });
    // Backfilled history takes seqs below the stored minimum (even negative ones), though its
    // senders' clocks are newer than the stored messages'.
    const backfilled = [-2, -1, 0].map((seq) =>
      m('a', seq, { sentAt: 1_000_000 + seq, receivedAt: 1_000_000 + seq }),
    );
    store.getState().prependPage(conv, backfilled, false);
    expect(seqs(store)).toEqual([-2, -1, 0, 3, 4]);
    expect(store.getState().appendLive(m('b', 5))).toBe(true);
    expect(seqs(store)).toEqual([-2, -1, 0, 3, 4, 5]);
  });

  it('only appends live messages to loaded windows anchored to the present', () => {
    const store = createMessagesStore();
    expect(store.getState().appendLive(m('a', 1))).toBe(false);
    expect(store.getState().windows[conv]).toBeUndefined();

    store.getState().replaceWindow(conv, [m('a', 5)], { hasMoreBefore: true, hasMoreAfter: true });
    expect(store.getState().windows[conv]?.anchoredToPresent).toBe(false);
    expect(store.getState().appendLive(m('a', 99))).toBe(false);
    // …but updates to a message that *is* loaded still apply.
    expect(store.getState().appendLive(m('a', 5, { body: 'edited' }))).toBe(true);
    expect(messagesSelectors.list(conv)(store.getState())[0]?.body).toBe('edited');
  });

  it('keeps the ids array identity for in-place updates (cheap re-renders)', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 1), m('a', 2)], { hasMoreBefore: false, hasMoreAfter: false });
    const ids = messagesSelectors.ids(conv)(store.getState());
    store.getState().update(conv, messageId('a', 1000), (x) => ({
      ...x,
      reactions: [{ emoji: '👍', authorId: 'b', at: 1 }],
    }));
    store.getState().appendLive(m('a', 2, { status: 'delivered' }));
    expect(messagesSelectors.ids(conv)(store.getState())).toBe(ids);
    store.getState().appendLive(m('a', 3));
    expect(messagesSelectors.ids(conv)(store.getState())).not.toBe(ids);
  });

  it('evicts the far side beyond the cap', () => {
    const store = createMessagesStore(4);
    store.getState().replaceWindow(conv, [m('a', 5), m('a', 6), m('a', 7)], {
      hasMoreBefore: true,
      hasMoreAfter: false,
    });
    store.getState().prependPage(conv, [m('a', 3), m('a', 4)], true);
    // Scrolling back drops the newest: the window detaches from the present.
    expect(seqs(store)).toEqual([3, 4, 5, 6]);
    expect(store.getState().windows[conv]).toMatchObject({
      hasMoreAfter: true,
      anchoredToPresent: false,
    });
    store.getState().appendPage(conv, [m('a', 7), m('a', 8)], false);
    expect(seqs(store)).toEqual([5, 6, 7, 8]);
    expect(store.getState().windows[conv]).toMatchObject({
      hasMoreBefore: true,
      anchoredToPresent: true,
    });
    // Live appends beyond the cap drop the oldest.
    store.getState().appendLive(m('a', 9));
    expect(seqs(store)).toEqual([6, 7, 8, 9]);
  });

  it('updates and removes', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 1), m('a', 2)], { hasMoreBefore: false, hasMoreAfter: false });
    store.getState().update(conv, messageId('a', 1000), (x) => ({ ...x, body: 'edited' }));
    store.getState().remove(conv, messageId('a', 2000));
    expect(
      messagesSelectors
        .list(conv)(store.getState())
        .map((x) => x.body),
    ).toEqual(['edited']);
    const before = store.getState().windows;
    store.getState().update(conv, messageId('zz', 9), (x) => x);
    expect(store.getState().windows).toBe(before);
  });

  it('reconciles optimistic messages in place, keeping the nonce as a stable key', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 1)], { hasMoreBefore: false, hasMoreAfter: false });
    const pending = m('me', 2, { id: pendingMessageId('n1'), nonce: 'n1', status: 'pending' });
    store.getState().appendLive(pending);
    store.getState().appendLive(m('b', 3));
    expect(store.getState().findByNonce(conv, 'n1')?.id).toBe(pending.id);

    store
      .getState()
      .reconcile(
        conv,
        'n1',
        m('me', 2, { sentAt: 2500, id: messageId('me', 2500), status: 'sent' }),
      );
    const list = messagesSelectors.list(conv)(store.getState());
    // Same timeline position (seq), new identity.
    expect(list.map((x) => x.id)).toEqual([
      messageId('a', 1000),
      messageId('me', 2500),
      messageId('b', 3000),
    ]);
    expect(list[1]).toMatchObject({ status: 'sent', nonce: 'n1' });
  });

  it('merges when the acknowledged message already arrived via sync', () => {
    const store = createMessagesStore();
    store.getState().replaceWindow(conv, [], { hasMoreBefore: false, hasMoreAfter: false });
    store
      .getState()
      .appendLive(m('me', 1, { id: pendingMessageId('n1'), nonce: 'n1', status: 'pending' }));
    store.getState().appendLive(m('me', 2, { id: messageId('me', 105), status: 'delivered' }));
    store
      .getState()
      .reconcile(conv, 'n1', m('me', 2, { id: messageId('me', 105), status: 'delivered' }));
    const list = messagesSelectors.list(conv)(store.getState());
    expect(list).toHaveLength(1);
    expect(list[0]?.nonce).toBe('n1');
  });

  it('finds the newest message the predicate takes, skipping the ones it refuses', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(
        conv,
        [
          m('me', 1, { body: 'mine' }),
          m('me', 2, { deleted: true }),
          m('a', 3),
          m('me', 4, { status: 'failed' }),
          m('me', 5, { id: pendingMessageId('n'), nonce: 'n', status: 'pending' }),
        ],
        { hasMoreBefore: false, hasMoreAfter: false },
      );
    const mine = (x: Message) => x.authorId === 'me' && !x.deleted && x.status !== 'failed';
    expect(
      messagesSelectors.newestWhere(
        conv,
        (x) => mine(x) && !isPendingMessageId(x.id),
      )(store.getState())?.body,
    ).toBe('mine');
    expect(messagesSelectors.newestWhere(conv, () => false)(store.getState())).toBeUndefined();
  });
});

describe('messagesStore after a window closed', () => {
  it('leaves no stub window behind once the load that was in flight ends', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 10)], { hasMoreBefore: false, hasMoreAfter: false });
    store.getState().closeWindow(conv);
    store.getState().setLoading(conv, true);
    // A first load shows its spinner from the window it starts.
    expect(messagesSelectors.window(conv)(store.getState()).loading).toBe(true);
    store.getState().setLoading(conv, false);
    expect(store.getState().windows[conv]).toBeUndefined();
  });

  it('keeps a loaded window when loading ends', () => {
    const store = createMessagesStore();
    store.getState().setLoading(conv, true);
    store
      .getState()
      .replaceWindow(conv, [m('a', 10)], { hasMoreBefore: false, hasMoreAfter: false });
    store.getState().setLoading(conv, false);
    expect(seqs(store)).toEqual([10]);
  });
});

describe('createRenderItemsSelector', () => {
  it('recomputes only when layout inputs change', () => {
    const store = createMessagesStore();
    store
      .getState()
      .replaceWindow(conv, [m('a', 1), m('a', 2)], { hasMoreBefore: false, hasMoreAfter: false });
    const select = createRenderItemsSelector(conv);
    const first = select(store.getState(), undefined, 'me');
    expect(first.map((i) => i.type)).toEqual(['day-divider', 'message', 'message']);
    store.getState().update(conv, messageId('a', 1000), (x) => ({ ...x, body: 'edited' }));
    expect(select(store.getState(), undefined, 'me')).toBe(first);
    expect(select(store.getState(), 1, 'me')).not.toBe(first);
  });

  it('moves the divider when the message it sits above is deleted, and drops it when none is left', () => {
    const store = createMessagesStore();
    store.getState().replaceWindow(conv, [m('a', 1), m('a', 2), m('a', 3)], {
      hasMoreBefore: false,
      hasMoreAfter: false,
    });
    const select = createRenderItemsSelector(conv);
    const types = () => select(store.getState(), 1, 'me').map((i) => i.type);
    expect(types()).toEqual(['day-divider', 'message', 'new-divider', 'message', 'message']);
    store.getState().update(conv, messageId('a', 2000), (x) => ({ ...x, deleted: true }));
    expect(types()).toEqual(['day-divider', 'message', 'message', 'new-divider', 'message']);
    store.getState().update(conv, messageId('a', 3000), (x) => ({ ...x, deleted: true }));
    expect(types()).toEqual(['day-divider', 'message', 'message', 'message']);
  });
});
