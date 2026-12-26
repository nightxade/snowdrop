/** Made-up chats and spaces, and the changes that happen to them. */
import type { Contact, Conversation, ConversationId, Message } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import type { SpacesData, Stores } from '@/core/stores';
import type { Random } from './golden';

/** Mutes end around it; nothing here lets time pass. */
export const NOW = 1000;
export const PEOPLE = ['ana', 'bo', 'cass', 'dee'];
const DIRECT = PEOPLE.map((p) => `dm:${p}` as ConversationId);
const GROUPS = ['group:g1', 'group:g2', 'group:g3', 'group:g4'] as ConversationId[];
export const CHATS = [...DIRECT, ...GROUPS];
const TITLES = ['Alpha', 'beta', 'Émile', 'Zed', 'Weekend  trip', '10', '9'];
const NAMES = ['Ana Costa', 'Bo', 'Cass  Du Bois', 'dee', '李 小龙'];

export type Op = { op: string; [key: string]: unknown };
export function maker(random: Random) {
  const chat = () => random.pick(CHATS);
  const conversation = (id: ConversationId): Conversation =>
    makeConversation({
      id,
      kind: id.startsWith('dm:') ? 'direct' : 'group',
      title: random.pick(TITLES),
      lastActivityAt: random.int(1, 9),
      memberIds: id.startsWith('dm:')
        ? ['me', id.slice(3)]
        : ['me', ...random.list(0, 2, () => random.pick(PEOPLE))],
      ...(random.chance(0.1) ? { blocked: true } : {}),
    });
  const message = (id: ConversationId): Message =>
    makeMessage({
      conversationId: id,
      authorId: random.pick(['me', ...PEOPLE]),
      sentAt: random.int(1, 9),
      body: random.pick(['hi  there', 'see you\nthen', '']),
      ...(random.chance(0.1) ? { deleted: true } : {}),
      ...(random.chance(0.1) ? { kind: 'system' as const, systemText: 'Ana joined' } : {}),
    });
  const contact = (id: string): Contact => ({
    id,
    name: random.pick(NAMES),
    color: `var(--snowdrop-avatar-${random.int(1, 12)})`,
    ...(random.chance(0.6) ? { inContacts: true } : {}),
    ...(random.chance(0.1) ? { blocked: true } : {}),
  });
  const spaces = (): SpacesData => {
    const free = [...GROUPS, ...DIRECT].filter(() => random.chance(0.4));
    const ids = ['s1', 's2', 's3'].filter(() => random.chance(0.6));
    const taken = () => free.splice(0, random.int(0, 3));
    const rail: SpacesData['rail'] = [];
    const folder = ids.length > 1 && random.chance(0.5);
    if (folder)
      rail.push({
        type: 'folder',
        id: 'f1',
        name: 'Work',
        collapsed: random.chance(0.5),
        spaceIds: ids.slice(0, 2),
        ...(random.chance(0.5) ? { hue: 4 } : {}),
      });
    for (const id of folder ? ids.slice(2) : ids) rail.push({ type: 'space', id });
    return {
      spaces: Object.fromEntries(
        ids.map((id, at) => [
          id,
          {
            id,
            name: random.pick(['Trips', 'Book club', 'work']),
            hue: at + 1,
            muted: random.chance(0.3),
            ...(random.chance(0.3) ? { emoji: '🌿' } : {}),
            categories: [
              {
                id: `${id}-a`,
                name: 'Chats',
                collapsed: random.chance(0.4),
                conversationIds: taken(),
              },
              ...(random.chance(0.5)
                ? [{ id: `${id}-b`, name: 'More', collapsed: false, conversationIds: taken() }]
                : []),
            ],
          },
        ]),
      ),
      rail,
      homeCollapsed: {
        conversations: random.chance(0.4),
        direct: random.chance(0.3),
        groups: random.chance(0.3),
      },
      seeded: true,
    };
  };
  const makers: (() => Op)[] = [
    () => ({ op: 'chats', chats: random.list(1, 3, () => conversation(chat())) }),
    () => ({ op: 'chats', chats: random.list(1, 3, () => conversation(chat())) }),
    () => ({ op: 'remove', chat: chat() }),
    () => ({ op: 'bump', chat: chat(), at: random.int(5, 20) }),
    () => ({ op: 'bump', chat: chat(), at: random.int(5, 20) }),
    () => ({ op: 'unread', chat: chat(), count: random.int(0, 3), mentions: random.int(0, 1) }),
    () => ({ op: 'unread', chat: chat(), count: random.int(0, 3), mentions: 0 }),
    () => ({ op: 'unread', chat: chat(), count: 0, mentions: 0 }),
    () => ({ op: 'latest', message: message(chat()) }),
    () => ({ op: 'latest', message: message(chat()) }),
    () => ({ op: 'pinned', chat: chat(), on: random.chance(0.6) }),
    () => ({ op: 'archived', chat: chat(), on: random.chance(0.5) }),
    () => ({ op: 'unarchive', chat: chat() }),
    () => ({ op: 'marked', chat: chat(), on: random.chance(0.7) }),
    () => ({ op: 'mute', chat: chat(), on: random.chance(0.7) }),
    () => ({ op: 'timed', chat: chat(), until: random.pick([NOW - 1, NOW, NOW + 1]) }),
    () => ({ op: 'accept', chat: chat() }),
    () => ({ op: 'contacts', contacts: random.list(1, 2, () => contact(random.pick(PEOPLE))) }),
    () => ({
      op: 'typing',
      chat: chat(),
      who: random.pick(['me', ...PEOPLE]),
      on: random.chance(0.8),
    }),
    () => ({ op: 'select', chat: chat() }),
    () => ({ op: 'catchingUp', on: true }),
    () => ({ op: 'catchingUp', on: true }),
    () => ({ op: 'catchingUp', on: false }),
    () => ({ op: 'released', chat: chat() }),
    () => ({ op: 'link', link: random.pick(['online', 'connecting', 'offline', 'error']) }),
    () => ({ op: 'import', percent: random.int(0, 100), on: random.chance(0.6) }),
    () => ({ op: 'spaceMuted', space: random.pick(['s1', 's2']), on: random.chance(0.6) }),
  ];
  return { conversation, contact, spaces, step: () => random.pick(makers)() };
}

export function apply(stores: Stores, o: Op): void {
  const chat = o.chat as ConversationId;
  const on = o.on as boolean;
  const conversations = stores.conversations.getState();
  const local = stores.local.getState();
  const session = stores.session.getState();
  switch (o.op) {
    case 'chats':
      conversations.upsertMany(o.chats as Conversation[]);
      break;
    case 'remove':
      conversations.removeMany([chat]);
      break;
    case 'bump':
      conversations.bumpActivity(chat, o.at as number);
      break;
    case 'unread':
      conversations.setUnread(chat, { count: o.count as number, mentions: o.mentions as number });
      break;
    case 'latest':
      conversations.noteLatest(o.message as Message);
      break;
    case 'pinned':
      local.setPinned(chat, on);
      break;
    case 'archived':
      local.setArchived(chat, on);
      break;
    case 'unarchive':
      local.unarchive(chat);
      break;
    case 'marked':
      local.setMarkedUnread(chat, on);
      break;
    case 'mute':
      local.setMuted(chat, on);
      break;
    case 'timed':
      local.setMuted(chat, { until: o.until as number });
      break;
    case 'accept':
      local.markAccepted(chat, 1);
      break;
    case 'contacts':
      stores.contacts.getState().upsertMany(o.contacts as Contact[]);
      break;
    case 'typing':
      stores.typing.getState().setTyping(chat, o.who as string, on, NOW);
      break;
    case 'select':
      stores.ui.getState().selectConversation(chat);
      break;
    case 'place':
      stores.ui.getState().selectSpace(o.space as string);
      break;
    case 'catchingUp':
      session.setCatchingUp(on);
      break;
    case 'released':
      session.releaseHeld([chat]);
      break;
    case 'synced':
      session.markSynced();
      break;
    case 'link':
      session.setLink(o.link as 'online');
      break;
    case 'import':
      session.setHistoryImport({
        status: on ? 'importing' : 'idle',
        percent: o.percent as number,
      });
      break;
    case 'spaceMuted':
      stores.spaces.getState().updateSpace(o.space as string, { muted: on });
      break;
  }
}
