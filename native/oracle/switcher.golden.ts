/** What the quick switcher and the search over all chats find by name. */
import { test } from 'vitest';
import type { ConversationId, ConversationView } from '@/core/domain';
import {
  searchConversations,
  searchSwitcher,
  type SwitcherInput,
  type SwitcherItem,
} from '@/ui/features/switcher/model';
import { golden, Random } from './golden';

const TITLES = [
  ...['Climbing Club', 'Cool Library', 'Ana Lima', 'Cleo Bright', 'Clubhouse archive', 'Garden'],
  ...['Gardening club', 'Open settings', '#general', 'Zoë Åberg', 'Cabin', 'cabin', 'x', ''],
  ...['🎉 Crew night', 'Crew·Night', 'a-b_c', 'openSettings', '山田', 'Cool lime inbox brainstorm'],
];
const QUERIES = [
  ...['', ' ', 'c', 'cl', 'clc', 'cabin', 'garden', 'open', 'night', 'zoe', 'crux', '山', 'zzz'],
  ...['cool l', 'gen', '#gen', '>gen', 'climbing', 'set', 'a b', '🎉'],
];
const COMMANDS = [
  ['core.openSettings', 'Open settings', 'App'],
  ['core.toggleMemberList', 'Toggle member list', 'View'],
  ['core.theme.dusk', 'Theme: Dusk, dark', 'Theme'],
  ['core.newMessage', 'New message', 'Navigation'],
  ['core.about', 'About', 'App'],
  ['own.night', 'Night, please', null],
  ['own.club', 'clean the clubhouse', null],
] as const;

interface Chat {
  id: string;
  title: string;
  at: number;
  archived: boolean;
  marked: boolean;
  muted: boolean;
  count: number;
  mentions: number;
}

interface Case {
  query: string;
  /** Only chats, and of this kind. */
  only: 'direct' | 'group' | null;
  chats: Chat[];
  spaces: { id: string; name: string; emoji: string | null; hue: number; chats: string[] }[];
  commands: (readonly [id: string, title: string, category: string | null])[];
  open: string | null;
}

function item(i: SwitcherItem) {
  const { title, indices } = i;
  switch (i.kind) {
    case 'conversation':
      return {
        chat: i.id,
        title,
        marks: indices,
        space: i.spaceId,
        spaceName: i.spaceName,
        mentions: i.mentions,
        unread: i.attention,
        muted: i.muted,
        archived: i.archived,
      };
    case 'space':
      return {
        space: i.id,
        title,
        marks: indices,
        emoji: i.emoji,
        hue: i.hue,
        unread: i.unread,
        mentions: i.mentions,
      };
    case 'command':
      return { command: i.id, title, marks: indices, category: i.category };
  }
}

test('switcher', () => {
  const random = new Random(41);
  const cases: Case[] = Array.from({ length: 500 }, () => {
    const many = random.chance(0.1);
    const chats = Array.from({ length: random.int(0, many ? 45 : 9) }, (_, n) => ({
      id: `${random.chance(0.5) ? 'dm' : 'group'}:${n}`,
      title: random.pick(TITLES),
      at: random.int(0, 6),
      archived: random.chance(0.2),
      marked: random.chance(0.15),
      muted: random.chance(0.25),
      count: random.chance(0.4) ? random.int(1, 9) : 0,
      mentions: random.chance(0.15) ? random.int(1, 3) : 0,
    }));
    const filed = chats.map((c) => c.id);
    return {
      query: random.pick(['', '', '>', '@', '#', '*', ' @ ', '> ']) + random.pick(QUERIES),
      only: random.chance(0.25) ? random.pick(['direct', 'group'] as const) : null,
      chats,
      spaces: Array.from({ length: random.int(0, 3) }, (_, n) => ({
        id: `space-${n}`,
        name: random.pick([...TITLES, 'Crux']),
        emoji: random.chance(0.4) ? '🧗' : null,
        hue: random.int(1, 12),
        chats: [
          ...filed.splice(0, random.int(0, 4)),
          ...(random.chance(0.1) ? ['group:gone'] : []),
        ],
      })),
      commands: COMMANDS.filter(() => random.chance(0.6)),
      open: random.chance(0.5) && chats.length > 0 ? random.pick(chats).id : null,
    };
  });
  golden('view', 'switcher', cases, (it) => {
    const id = (chat: string) => chat as ConversationId;
    const input: SwitcherInput = {
      views: it.chats.map((c): ConversationView => ({
        id: id(c.id),
        kind: c.id.startsWith('dm:') ? 'direct' : 'group',
        title: c.title,
        memberIds: [],
        adminIds: [],
        expireTimerSec: 0,
        lastActivityAt: c.at,
        pinned: false,
        muted: c.muted,
        archived: c.archived,
        markedUnread: c.marked,
      })),
      unread: Object.fromEntries(
        it.chats.map((c) => [c.id, { count: c.count, mentions: c.mentions }]),
      ),
      spaces: it.spaces.map(({ emoji, chats, ...space }) => ({
        ...space,
        ...(emoji ? { emoji } : {}),
        conversationIds: chats.map(id),
      })),
      commands: it.commands.map(([command, title, category]) => ({
        id: command,
        title,
        ...(category ? { category } : {}),
      })),
      isMuted: (view) => view.muted === true,
      current: it.open === null ? null : id(it.open),
    };
    if (it.only) return searchConversations(it.query, it.only, input).map(item);
    return searchSwitcher(it.query, input).map((s) => [s.heading, s.items.map(item)]);
  });
});
