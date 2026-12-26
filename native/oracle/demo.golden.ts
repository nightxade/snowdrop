/** The demo: its content, the worlds built from it, and what its backend answers and reports. */
import { createHash } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';
import { ManualScheduler } from '@/core/lib';
import { MockBackend } from '@/core/backend/mock';
import {
  CASUAL_LINES,
  CONVERSATIONS,
  DEFAULT_SPACES,
} from '@/core/backend/mock/content/conversations';
import { MOCK_EMOJI_PNG } from '@/core/backend/mock/content/customEmoji';
import { PEOPLE, SELF } from '@/core/backend/mock/content/people';
import { MOCK_STICKER_PACKS } from '@/core/backend/mock/content/stickers';
import { buildWorld, type MockWorld } from '@/core/backend/mock/world';
import { golden } from './golden';

const NOW = Date.UTC(2026, 8, 30, 15, 30);
const DAY = 86_400_000;

const sha = (text: string): string => createHash('sha256').update(text).digest('hex').slice(0, 16);

/** Sines differ in their last digits from one maths library to the next. */
const rounded = (url: string): string =>
  url.replaceAll(/\d+\.\d{7,}/gu, (n) => Number(n).toFixed(6));

/** With the keys of every object in order, and its long `data:` addresses as their digests. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value === 'string' && value.startsWith('data:')) return `sha:${sha(rounded(value))}`;
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(
    Object.entries(value)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([k, v]) => [k, plain(v)]),
  );
}

/** What stays the same however often the world is built, and the chats on their own. */
function parts(world: MockWorld) {
  return plain({
    me: world.self.id,
    contacts: [...world.contacts.values()],
    people: Object.fromEntries(world.personIds),
    keys: Object.fromEntries(world.conversationIds),
    lively: world.lively,
    spaces: world.defaultSpaces,
    pinned: world.defaultLocal.pinned,
    muted: world.defaultLocal.muted,
    changedKeys: [...world.untrustedIds],
    chats: [...world.conversations.values()].map((conversation) => ({
      conversation,
      history: world.histories.get(conversation.id),
      lines: world.pools.get(conversation.id)?.length,
      readUpTo: world.readUpTo.get(conversation.id),
    })),
  }) as { chats: unknown[] };
}

test('the content', () => {
  const file = fileURLToPath(new URL('../crates/demo/src/content.json', import.meta.url));
  const conversations = CONVERSATIONS.map((c) => ({
    ...c,
    scripted: (c.scripted ?? []).map(({ image, ...m }) => ({
      ...m,
      images: image === undefined ? [] : [image].flat(),
    })),
  }));
  const content = {
    me: SELF,
    people: PEOPLE,
    casualLines: CASUAL_LINES,
    conversations,
    spaces: DEFAULT_SPACES,
    stickerPacks: MOCK_STICKER_PACKS,
    customEmoji: MOCK_EMOJI_PNG,
  };
  writeFileSync(file, `${JSON.stringify(content, null, 2)}\n`);
});

test('a whole world', () => {
  golden('demo', 'world', [{ seed: 42, now: NOW }], (options) => parts(buildWorld(options)));
});

test('other worlds, as digests', () => {
  const cases: { seed: number; now: number; bulk?: number }[] = [
    ...Array.from({ length: 24 }, (_, i) => ({ seed: i * 7919, now: NOW + i * 7_654_321 })),
    { seed: 42, now: Date.UTC(2026, 8, 30, 1, 0) },
    { seed: 0xffffffff, now: Date.UTC(2027, 1, 28, 23, 59) },
    { seed: 42, now: NOW + 3 * DAY + 12_345 },
    { seed: 42, now: NOW, bulk: 200 },
  ];
  golden('demo', 'worlds', cases, ({ bulk, ...options }) => {
    const { chats, ...rest } = parts(
      buildWorld({ ...options, ...(bulk ? { bulk: { count: bulk } } : {}) }),
    );
    return { rest: sha(JSON.stringify(rest)), chats: chats.map((c) => sha(JSON.stringify(c))) };
  });
});

test('safety numbers', async () => {
  const backend = new MockBackend({ seed: 7, clock: { now: () => NOW } });
  await backend.connect();
  const rows: unknown[] = [];
  for (const [key, id] of backend.world.personIds) {
    const before = await backend.getSafetyNumber(id);
    if (id !== backend.world.self.id) backend.changeIdentity(id);
    rows.push([key, before?.digits, (await backend.getSafetyNumber(id))?.digits]);
  }
  golden('demo', 'safety_numbers', [{ seed: 7 }], () => rows);
});

const EVENTS = [
  'status',
  'message',
  'reaction',
  'receipt',
  'typing',
  'conversationUpdated',
  'contactUpdated',
  'caughtUp',
] as const;

test('a lively hour', async () => {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler });
  const { world } = backend;
  const seen: unknown[] = [];
  for (const event of EVENTS) {
    backend.on(event, (payload) => {
      seen.push(plain([scheduler.now() - NOW, event, payload ?? null]));
    });
  }
  const chat = (key: string) => world.conversationIds.get(key)!;
  const person = (key: string) => world.personIds.get(key)!;
  const say = async (key: string, body: string) => {
    const { sentAt } = await backend.send({ conversationId: chat(key), body, ranges: [] });
    return sentAt;
  };
  await backend.connect();
  backend.liveliness.start();
  scheduler.advance(600_000);
  await say('dm-lucia', 'climbing?');
  await say('orchard-eng', 'morning');
  scheduler.advance(30_000);
  await backend.updateConversation(chat('books'), { expireTimerSec: 3600 });
  await backend.updateGroup(chat('orchard-eng'), {
    title: 'Orchard',
    description: '',
    addMemberIds: [person('wren'), person('bram')],
    removeMemberIds: [person('dev'), person('sunniva')],
    addAdminIds: [person('oren'), person('felix')],
    link: 'on',
    resetLink: true,
    permissions: { sendMessages: 'only-admins' },
  });
  await backend.createGroup({ title: 'New one', memberIds: [person('nan'), world.self.id] });
  await backend.leaveGroup(chat('orchard-eng'), [person('ines')]);
  await backend.lookupRecipient({ kind: 'phone', e164: '+12025550190' });
  await backend.respondToMessageRequest(chat('request-dm'), 'accept');
  await backend.setBlocked(chat('request-group'), true);
  await backend.setBlocked(chat('request-group'), false);
  await backend.setBlocked(chat('dm-tavi'), true);
  await backend.setBlocked(chat('dm-tavi'), false);
  scheduler.advance(3_000_000);
  await backend.disconnect();
  scheduler.advance(600_000);
  expect(seen.length).toBeGreaterThan(500);
  golden('demo', 'lively', [{ seed: 7, now: NOW }], () => seen);
});
