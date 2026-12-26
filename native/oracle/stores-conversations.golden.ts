import { test } from 'vitest';
import type { Contact, Conversation, ConversationId, Message, MessageId } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { createContactsStore } from '@/core/stores/contacts';
import { computeUnread, createConversationsStore } from '@/core/stores/conversations';
import { createIdentitiesStore } from '@/core/stores/identities';
import { createLocalStore } from '@/core/stores/local';
import { acceptForOutgoing, selectMessageRequestState } from '@/core/stores/messageRequests';
import { createRemovalsStore } from '@/core/stores/removals';
import {
  attentionOf,
  needsAttention,
  nextMuteEnd,
  selectConversationViews,
  totalUnread,
  unreadConversationIds,
} from '@/core/stores/views';
import type { Stores } from '@/core/stores';
import { golden, Random } from './golden';

const CHATS = ['group:a', 'group:b', 'dm:c'] as ConversationId[];
const TITLES = ['alpha', 'Alpha', 'beta', 'Émile', 'emile', 'Zed', '10', '9'];

function things(random: Random) {
  const chat = () => random.pick(CHATS);
  const message = (conversationId: ConversationId = chat()): Message => {
    const sentAt = random.int(1, 8);
    const nonce = random.pick(['n1', 'n2']);
    const m = makeMessage({
      conversationId,
      authorId: random.pick(['me', 'a', 'a', 'b']),
      sentAt,
      body: random.pick(['x', 'y']),
      ...(random.chance(0.2) ? { id: `pending:${nonce}` as MessageId, nonce } : {}),
      ...(random.chance(0.3) ? { ranges: [{ start: 0, length: 1, mentionId: 'me' }] } : {}),
      ...(random.chance(0.1) ? { kind: 'system' as const } : {}),
      ...(random.chance(0.1) ? { deleted: true } : {}),
      ...(random.chance(0.05) ? { previewless: true } : {}),
    });
    if (random.chance(0.2)) m.seq = random.int(1, 16) / 2;
    if (random.chance(0.08)) delete m.seq;
    return m;
  };
  const conversation = (id: ConversationId = chat()): Conversation =>
    makeConversation({
      id,
      kind: id.startsWith('dm:') ? 'direct' : 'group',
      title: random.pick(TITLES),
      lastActivityAt: random.int(0, 5),
      memberIds: random.list(0, 3, () => random.pick(['me', 'a', 'b'])),
      ...(random.chance(0.15) ? { blocked: true } : {}),
    });
  const badge = () => ({ count: random.int(0, 3), mentions: random.int(0, 2) });
  return { chat, message, conversation, badge };
}

type Op = { op: string; [key: string]: unknown };

test('conversations', () => {
  const random = new Random(31);
  const { chat, message, conversation, badge } = things(random);
  const id = () =>
    random.pick([`a:${random.int(1, 8)}`, `b:${random.int(1, 8)}`, 'pending:n1', 'pending:n2']);
  const makers: (() => Op)[] = [
    () => ({ op: 'upsert', conversations: random.list(0, 3, () => conversation()) }),
    () => ({ op: 'remove', chats: random.list(0, 2, chat) }),
    () => ({ op: 'drop', chats: random.list(0, 2, chat) }),
    () => ({ op: 'bump', chat: chat(), at: random.int(0, 9) }),
    () => ({ op: 'cursors', chat: chat(), seq: random.int(0, 8) }),
    () => ({ op: 'unread', chat: chat(), unread: badge() }),
    () => ({ op: 'incoming', message: message() }),
    () => ({ op: 'incoming', message: message() }),
    () => ({ op: 'incoming', message: message() }),
    () => ({ op: 'removal', message: message() }),
    () => ({
      op: 'markRead',
      chat: chat(),
      upTo: random.int(0, 8),
      read: random.chance(0.4) ? badge() : null,
    }),
    () => ({ op: 'latest', message: message() }),
    () => ({ op: 'latest', message: message() }),
    () => ({
      op: 'replaceLatest',
      chat: chat(),
      removed: id(),
      next: random.chance(0.5) ? message() : null,
    }),
  ];
  const runs = Array.from({ length: 300 }, () => random.list(3, 40, () => random.pick(makers)()));
  golden('core', 'stores_conversations', runs, (run) => {
    const store = createConversationsStore();
    return run.map((o) => {
      const s = store.getState();
      const v = o as unknown as {
        conversations: Conversation[];
        chats: ConversationId[];
        chat: ConversationId;
        at: number;
        seq: number;
        unread: { count: number; mentions: number };
        message: Message;
        upTo: number;
        read: { count: number; mentions: number } | null;
        removed: MessageId;
        next: Message | null;
      };
      let answer: boolean | null = null;
      switch (o.op) {
        case 'upsert':
          s.upsertMany(v.conversations);
          break;
        case 'remove':
          s.removeMany(v.chats);
          break;
        case 'drop':
          s.dropPlaceholders(v.chats);
          break;
        case 'bump':
          s.bumpActivity(v.chat, v.at);
          break;
        case 'cursors':
          s.setReadCursors({ [o.chat as string]: v.seq });
          break;
        case 'unread':
          s.setUnread(v.chat, v.unread);
          break;
        case 'incoming':
          s.applyIncoming(v.message, 'me');
          break;
        case 'removal':
          s.applyRemoval(v.message, 'me');
          break;
        case 'markRead':
          answer = s.markRead(v.chat, v.upTo, v.read ?? undefined);
          break;
        case 'latest':
          s.noteLatest(v.message);
          break;
        case 'replaceLatest':
          s.replaceLatest(v.chat, v.removed, v.next ?? undefined);
          break;
      }
      const after = store.getState();
      return {
        answer,
        rows: Object.values(after.byId).map((c) => [c.id, c.title, c.lastActivityAt]),
        chats: CHATS.map((c) => {
          const last = after.lastMessage[c];
          return {
            count: after.unread[c]?.count ?? 0,
            mentions: after.unread[c]?.mentions ?? 0,
            cursor: after.readCursors[c] ?? null,
            last: last ? [last.id, last.body, last.seq ?? null] : null,
          };
        }),
      };
    });
  });

  const recounts = Array.from({ length: 200 }, () => ({
    messages: random.list(0, 8, () => message('group:a' as ConversationId)),
    cursor: random.chance(0.3) ? null : random.int(0, 8),
  }));
  golden('core', 'stores_recount', recounts, ({ messages, cursor }) =>
    computeUnread(messages, 'me', cursor ?? undefined),
  );
});

test('views', () => {
  const random = new Random(32);
  const { chat, conversation, badge } = things(random);
  const states = Array.from({ length: 300 }, () => ({
    conversations: random.list(0, 5, () =>
      conversation(random.pick([...CHATS, 'group:d', 'group:e'] as ConversationId[])),
    ),
    local: random.list(0, 10, () => ({
      op: random.pick(['pinned', 'mute', 'timed', 'archived', 'marked', 'draft']),
      chat: chat(),
      on: random.chance(0.6),
      until: random.int(1, 9),
    })),
    unread: random.list(0, 3, () => ({ chat: chat(), ...badge() })),
    ids: random.list(0, 4, chat),
    now: random.int(0, 9),
  }));
  golden('core', 'stores_views', states, ({ conversations, local, unread, ids, now }) => {
    const c = createConversationsStore();
    c.getState().upsertMany(conversations);
    for (const u of unread)
      c.getState().setUnread(u.chat, { count: u.count, mentions: u.mentions });
    const l = createLocalStore();
    for (const o of local) {
      const s = l.getState();
      if (o.op === 'pinned') s.setPinned(o.chat, o.on);
      else if (o.op === 'mute') s.setMuted(o.chat, o.on);
      else if (o.op === 'timed') s.setMuted(o.chat, { until: o.until });
      else if (o.op === 'archived') s.setArchived(o.chat, o.on);
      else if (o.op === 'marked') s.setMarkedUnread(o.chat, o.on);
      else s.setDraft(o.chat, o.on ? 'x' : '');
    }
    const badges = c.getState().unread;
    const entries = l.getState().conversations;
    return {
      views: selectConversationViews(c.getState().byId, entries).map((v) => [
        v.id,
        v.pinned,
        v.muted,
        v.archived,
        v.markedUnread ?? false,
      ]),
      attention: CHATS.flatMap((id) =>
        [false, true].flatMap((muted) =>
          [false, true].map((marked) => {
            const a = attentionOf(badges[id], muted, marked);
            return [a.count, a.mentions, a.hasUnread, needsAttention(a)];
          }),
        ),
      ),
      total: totalUnread(badges, entries, ids, now),
      unreadIds: unreadConversationIds(badges, entries, ids),
      all: unreadConversationIds(badges, entries, ids, { includeArchived: true }),
      muteEnd: nextMuteEnd(entries, now),
    };
  });
});

test('message requests', () => {
  const random = new Random(33);
  const { message, conversation, chat } = things(random);
  const contact = (): Contact => ({
    id: random.pick(['me', 'a', 'b', 'c']),
    name: 'Alex',
    color: '#000000',
    ...(random.chance(0.15) ? { isSelf: true } : {}),
    ...(random.chance(0.2) ? { blocked: true } : {}),
    ...(random.chance(0.2) ? { profileSharing: true } : {}),
    ...(random.chance(0.2) ? { inContacts: true } : {}),
  });
  const cases = Array.from({ length: 500 }, () => ({
    self: random.chance(0.8) ? 'me' : null,
    conversations: random.list(0, 3, () => conversation()),
    contacts: random.list(0, 4, contact),
    accepted: random.list(0, 1, chat),
    messages: random.list(0, 5, () => message()),
    ask: chat(),
  }));
  golden('core', 'stores_requests', cases, (c) => {
    const contacts = createContactsStore();
    contacts.getState().upsertMany(c.contacts);
    const conversations = createConversationsStore();
    conversations.getState().upsertMany(c.conversations);
    const local = createLocalStore();
    for (const id of c.accepted) local.getState().markAccepted(id, 1);
    const stores = {
      contacts,
      conversations,
      local,
      session: { getState: () => ({ self: c.self ? { id: c.self } : null }) },
    } as unknown as Stores;
    const before = selectMessageRequestState(stores, c.ask);
    acceptForOutgoing(stores, c.messages);
    return {
      before,
      after: selectMessageRequestState(stores, c.ask),
      accepted: local.getState().acceptedChats,
    };
  });
});

test('contacts, identities and removals', () => {
  const random = new Random(34);
  const contact = () => ({
    id: random.pick(['a', 'b', 'c']),
    name: random.pick(['Alex', 'Sam', 'Jo']),
    color: '#000000',
  });
  const runs = Array.from({ length: 100 }, () =>
    random.list(1, 15, () => ({
      contacts: random.list(0, 2, contact),
      one: contact(),
      who: random.pick(['a', 'b', 'c']),
      trust: random.pick(['verified', 'default', 'untrusted', null]),
      removed: random.list(0, 3, () => `a:${random.int(1, 9)}` as MessageId),
    })),
  );
  golden('core', 'stores_small', runs, (run) => {
    const contacts = createContactsStore();
    const identities = createIdentitiesStore();
    const removals = createRemovalsStore();
    return run.map((o) => {
      contacts.getState().upsertMany(o.contacts);
      contacts.getState().upsert(o.one);
      identities.getState().setTrust(o.who, o.trust as never);
      removals.getState().note(o.removed);
      return {
        contacts: Object.values(contacts.getState().byId).map((c) => [c.id, c.name]),
        trust: identities.getState().trustById,
        removed: Object.keys(removals.getState().ids),
      };
    });
  });
});
