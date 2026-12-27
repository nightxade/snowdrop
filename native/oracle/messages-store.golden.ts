import { test } from 'vitest';
import type { ConversationId, Message, MessageId } from '@/core/domain';
import { makeMessage } from '@/core/domain/testing';
import { createMessagesStore } from '@/core/stores/messages';
import { golden, Random } from './golden';

type Op =
  | { op: 'replace'; chat: string; messages: Message[]; before: boolean; after: boolean }
  | { op: 'prepend' | 'append'; chat: string; messages: Message[]; more: boolean }
  | { op: 'loading'; chat: string; loading: boolean }
  | { op: 'live'; message: Message }
  | { op: 'edit'; chat: string; id: string; body: string; seq?: number }
  | { op: 'remove'; chat: string; ids: string[] }
  | { op: 'close'; chat: string }
  | { op: 'reconcile'; chat: string; nonce: string; message: Message };

const CHATS = ['group:a', 'group:b'];

test('message windows', () => {
  const random = new Random(41);
  const chat = () => random.pick(CHATS);
  const message = (conversationId: string): Message => {
    const sentAt = random.int(0, 14);
    const nonce = random.pick(['n1', 'n2', 'n3']);
    const pending = random.chance(0.2);
    const m = makeMessage({
      conversationId: conversationId as ConversationId,
      authorId: 'a',
      sentAt,
      body: random.pick(['x', 'y']),
      ...(pending ? { id: `pending:${nonce}` as MessageId, nonce } : {}),
    });
    // Mostly in step with the send time, so the same message usually keeps its place.
    if (random.chance(0.15)) m.seq = random.int(-6, 28) / 2;
    if (random.chance(0.1)) delete m.seq;
    if (random.chance(0.2)) m.deleted = true;
    if (random.chance(0.2)) m.editedAt = random.int(20, 29);
    if (random.chance(0.2)) m.pinned = random.chance(0.5);
    return m;
  };
  const id = () => random.pick([`a:${random.int(0, 14)}`, 'pending:n1', 'pending:n2']);
  const page = (c: string) => random.list(0, 5, () => message(c));
  const make = (): Op => {
    const c = chat();
    const roll = random.next();
    if (roll < 0.1)
      return {
        op: 'replace',
        chat: c,
        messages: page(c),
        before: random.chance(0.5),
        after: random.chance(0.4),
      };
    if (roll < 0.3)
      return {
        op: random.pick(['prepend', 'append'] as const),
        chat: c,
        messages: page(c),
        more: random.chance(0.4),
      };
    if (roll < 0.38) return { op: 'loading', chat: c, loading: random.chance(0.5) };
    if (roll < 0.62) return { op: 'live', message: message(c) };
    if (roll < 0.74) {
      const edit: Op = { op: 'edit', chat: c, id: id(), body: random.pick(['x', 'y', 'z']) };
      return random.chance(0.3) ? { ...edit, seq: random.int(0, 14) } : edit;
    }
    if (roll < 0.86) return { op: 'remove', chat: c, ids: random.list(0, 3, id) };
    if (roll < 0.9) return { op: 'close', chat: c };
    return { op: 'reconcile', chat: c, nonce: random.pick(['n1', 'n2']), message: message(c) };
  };

  const runs = Array.from({ length: 300 }, () => ({
    cap: random.pick([3, 6, 400]),
    ops: random.list(3, 25, make),
  }));

  golden('core', 'message_windows', runs, ({ cap, ops }) => {
    const store = createMessagesStore(cap);
    return ops.map((o) => {
      const s = store.getState();
      const c = ('chat' in o ? o.chat : o.message.conversationId) as ConversationId;
      let answer: boolean | null = null;
      switch (o.op) {
        case 'replace':
          s.replaceWindow(c, o.messages, { hasMoreBefore: o.before, hasMoreAfter: o.after });
          break;
        case 'prepend':
          s.prependPage(c, o.messages, o.more);
          break;
        case 'append':
          s.appendPage(c, o.messages, o.more);
          break;
        case 'loading':
          s.setLoading(c, o.loading);
          break;
        case 'live':
          answer = s.appendLive(o.message);
          break;
        case 'edit':
          s.update(c, o.id as MessageId, (m) => ({
            ...m,
            body: o.body,
            ...(o.seq === undefined ? {} : { seq: o.seq }),
          }));
          break;
        case 'remove':
          s.removeMany(c, o.ids as MessageId[]);
          break;
        case 'close':
          s.closeWindow(c);
          break;
        case 'reconcile':
          s.reconcile(c, o.nonce, o.message);
          break;
      }
      const w = store.getState().windows[c];
      return {
        answer,
        window: w && {
          messages: w.ids.map((i) => {
            const m = w.byId[i] as Message;
            const more = [m.deleted ?? false, m.editedAt ?? null, m.pinned ?? null];
            return [m.id, m.seq ?? null, m.body, m.nonce ?? null, more];
          }),
          flags: [w.hasMoreBefore, w.hasMoreAfter, w.anchoredToPresent, w.loading, w.loaded],
        },
        gone: Object.keys(store.getState().gone),
      };
    });
  });
});
