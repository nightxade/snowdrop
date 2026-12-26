import { test, vi } from 'vitest';
import type { ConversationId } from '@/core/domain';
import { createMemoryStorage, loadVersioned, writeVersioned } from '@/core/persistence/keyValue';
import {
  createSpacesStore,
  mergeSpacesData,
  selectSpacesData,
  spacesSchema,
  spacesSelectors,
  type HomeSection,
  type RailEntry,
  type Space,
  type SpacesData,
  type SpacesStore,
} from '@/core/stores/spaces';
import { golden, Random } from './golden';

const CHATS = ['group:a', 'group:b', 'group:c', 'dm:d'] as ConversationId[];
const NAMES = [
  'Work',
  ' Work ',
  '',
  '   ',
  'A very long folder name that goes past forty characters 🎉',
];

/** The record as written, with the fields of each object in the order a load gives them. */
function written(data: SpacesData): string {
  const spaces = Object.fromEntries(
    Object.entries(data.spaces).map(([key, s]): [string, Space] => [
      key,
      {
        id: s.id,
        name: s.name,
        hue: s.hue,
        muted: s.muted,
        categories: s.categories,
        ...(s.emoji === undefined ? {} : { emoji: s.emoji }),
      },
    ]),
  );
  const storage = createMemoryStorage();
  writeVersioned(storage, spacesSchema, { ...data, spaces });
  return storage.getItem(spacesSchema.key) as string;
}

type Op = { op: string; [key: string]: unknown };

function maker(random: Random): () => Op {
  const chat = () => random.pick(CHATS);
  const nth = () => random.int(0, 5);
  const name = () => random.pick(NAMES);
  const hue = () => random.pick([0, 1, 5, 12, 13, 2.5]);
  const emoji = () => random.pick(['💼', '']);
  const makers: (() => Op)[] = [
    () => ({
      op: 'create',
      name: name(),
      emoji: random.chance(0.4) ? emoji() : null,
      hue: random.chance(0.3) ? hue() : null,
      chats: random.list(0, 3, chat),
    }),
    () => ({
      op: 'update',
      space: nth(),
      patch: {
        ...(random.chance(0.4) ? { name: name() } : {}),
        ...(random.chance(0.4) ? { emoji: emoji() } : {}),
        ...(random.chance(0.3) ? { hue: hue() } : {}),
        ...(random.chance(0.3) ? { muted: random.chance(0.5) } : {}),
      },
    }),
    () => ({ op: 'delete', space: nth() }),
    () => ({
      op: 'assign',
      chat: chat(),
      space: nth(),
      category: random.chance(0.5) ? nth() : null,
    }),
    () => ({ op: 'unassign', chat: chat() }),
    () => ({ op: 'move', chat: chat(), category: nth(), index: random.int(0, 4) }),
    () => ({ op: 'addCategory', space: nth(), name: name() }),
    () => ({ op: 'renameCategory', space: nth(), category: nth(), name: name() }),
    () => ({ op: 'removeCategory', space: nth(), category: nth() }),
    () => ({ op: 'toggleCategory', space: nth(), category: nth() }),
    () => ({ op: 'moveRail', from: nth(), to: nth() }),
    () => ({ op: 'folder', target: nth(), dragged: nth(), name: random.chance(0.2) ? 'F' : null }),
    () => ({ op: 'folder', target: nth(), dragged: nth(), name: null }),
    () => ({ op: 'unfolder', space: nth() }),
    () => ({ op: 'toggleFolder', folder: nth() }),
    () => ({ op: 'renameFolder', folder: nth(), name: name() }),
    () => ({ op: 'folderHue', folder: nth(), hue: random.chance(0.3) ? null : hue() }),
    () => ({ op: 'dissolve', folder: nth() }),
    () => ({
      op: 'place',
      entry: { folder: random.chance(0.3), n: nth() },
      target: { folder: random.chance(0.3), n: nth() },
      after: random.chance(0.5),
    }),
    () => ({ op: 'moveCategory', space: nth(), category: nth(), index: random.int(0, 4) }),
    () => ({ op: 'toggleHome', section: random.pick(['conversations', 'direct', 'groups']) }),
  ];
  const seed = (): Op => ({
    op: 'seed',
    seeds: random.list(0, 3, () => ({
      name: name(),
      emoji: random.pick(['💼', '']),
      categories: random.list(0, 3, () => ({
        name: random.pick(['X', 'Y', '']),
        conversationIds: random.list(0, 3, chat),
      })),
    })),
  });
  return () => (random.chance(0.05) ? seed() : random.pick(makers)());
}

const spaceAt = (store: SpacesStore, n: number) => {
  const keys = Object.keys(store.getState().spaces);
  return keys[n % Math.max(1, keys.length)] ?? 'none';
};
const categoryAt = (store: SpacesStore, n: number) => {
  const ids = Object.values(store.getState().spaces).flatMap((s) => s.categories.map((c) => c.id));
  return ids[n % Math.max(1, ids.length)] ?? 'none';
};
/** A category of the space, so that one usually hits. */
const ownCategory = (store: SpacesStore, space: string, n: number) => {
  const ids = store.getState().spaces[space]?.categories.map((c) => c.id) ?? [];
  return ids[n % Math.max(1, ids.length)] ?? 'none';
};
const folderAt = (store: SpacesStore, n: number) => {
  const ids = store.getState().rail.filter((e: RailEntry) => e.type === 'folder');
  return ids[n % Math.max(1, ids.length)]?.id ?? 'none';
};

/** What the operations carry; each uses its own. */
interface Fields {
  space: number;
  category: number | null;
  folder: number;
  chat: ConversationId;
  chats: ConversationId[];
  name: string | null;
  emoji: string | null;
  hue: number | null;
  patch: Parameters<ReturnType<SpacesStore['getState']>['updateSpace']>[1];
  index: number;
  from: number;
  to: number;
  /** A space to put in a folder, or a rail entry to place beside. */
  target: number & { folder: boolean; n: number };
  dragged: number;
  entry: { folder: boolean; n: number };
  after: boolean;
  section: HomeSection;
  seeds: Parameters<ReturnType<SpacesStore['getState']>['seedDefaults']>[0];
}

function apply(store: SpacesStore, o: Op): string | boolean | null {
  const s = store.getState();
  const v = o as unknown as Fields;
  const space = () => spaceAt(store, v.space);
  switch (o.op) {
    case 'create':
      return s.createSpace({
        name: v.name,
        conversationIds: v.chats,
        ...(v.emoji === null ? {} : { emoji: v.emoji }),
        ...(v.hue === null ? {} : { hue: v.hue }),
      });
    case 'update':
      s.updateSpace(space(), v.patch);
      break;
    case 'delete':
      s.deleteSpace(space());
      break;
    case 'assign':
      s.assign(
        v.chat,
        space(),
        v.category === null ? undefined : ownCategory(store, space(), v.category),
      );
      break;
    case 'unassign':
      s.unassign(v.chat);
      break;
    case 'move':
      s.moveConversation(v.chat, categoryAt(store, v.category), v.index);
      break;
    case 'addCategory':
      return s.addCategory(space(), v.name);
    case 'renameCategory':
      s.renameCategory(space(), ownCategory(store, space(), v.category), v.name);
      break;
    case 'removeCategory':
      return s.removeCategory(space(), ownCategory(store, space(), v.category));
    case 'toggleCategory':
      s.toggleCategory(space(), ownCategory(store, space(), v.category));
      break;
    case 'moveRail':
      s.moveRailEntry(v.from, v.to);
      break;
    case 'folder':
      return s.createFolder(
        spaceAt(store, v.target),
        spaceAt(store, v.dragged),
        v.name ?? undefined,
      );
    case 'unfolder':
      s.removeFromFolder(space());
      break;
    case 'toggleFolder':
      s.toggleFolder(folderAt(store, v.folder));
      break;
    case 'renameFolder':
      s.renameFolder(folderAt(store, v.folder), v.name);
      break;
    case 'folderHue':
      s.setFolderHue(folderAt(store, v.folder), v.hue);
      break;
    case 'dissolve':
      s.dissolveFolder(folderAt(store, v.folder));
      break;
    case 'place': {
      const ref = (r: { folder: boolean; n: number }) =>
        r.folder ? folderAt(store, r.n) : spaceAt(store, r.n);
      s.placeRailEntry(ref(v.entry), ref(v.target), v.after ? 'after' : 'before');
      break;
    }
    case 'moveCategory':
      s.moveCategory(space(), ownCategory(store, space(), v.category), v.index);
      break;
    case 'toggleHome':
      s.toggleHomeSection(v.section);
      break;
    case 'seed':
      s.seedDefaults(v.seeds);
      break;
  }
  return null;
}

const counted = (suffix = '') => {
  let n = 0;
  return createSpacesStore(undefined, (prefix) => `${prefix}-${++n}${suffix}`);
};

test('space operations', () => {
  const random = new Random(51);
  const make = maker(random);
  const runs = Array.from({ length: 180 }, () => random.list(3, 30, make));
  golden('core', 'stores_spaces', runs, (run) => {
    const store = counted();
    return run.map((o) => {
      const answer = apply(store, o);
      const s = store.getState();
      return {
        answer,
        written: written(selectSpacesData(s)),
        order: spacesSelectors.orderedIds(s),
        chats: CHATS.map((c) => [
          spacesSelectors.spaceOf(c)(s),
          spacesSelectors.inMutedSpace(c)(s),
          spacesSelectors.isInHome(c, 'group')(s),
        ]),
      };
    });
  });

  const data = (suffix: string): SpacesData => {
    const store = counted(suffix);
    for (const o of random.list(0, 15, make)) apply(store, o);
    return selectSpacesData(store.getState());
  };
  // Often the same ids on both sides, sometimes not.
  const pairs = Array.from({ length: 200 }, () => [
    written(data('')),
    written(data(random.pick(['', 'b']))),
  ]);
  golden('core', 'stores_spaces_merge', pairs, (pair) => {
    const [a, b] = pair.map((raw) =>
      loadVersioned(createMemoryStorage({ [spacesSchema.key]: raw }), spacesSchema),
    ) as [SpacesData, SpacesData];
    return written(mergeSpacesData(a, b));
  });
});

test('space records', () => {
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  const random = new Random(52);
  const junk = (): unknown => random.pick<unknown>([null, true, 1, 'x', '', [], {}]);
  const maybe = (value: () => unknown) => (random.chance(0.12) ? junk() : value());
  const some = (value: () => unknown) => maybe(() => random.list(0, 4, value));
  const sid = () => random.pick(['s1', 's2', 's3', 'constructor']);
  const chat = () => random.pick<unknown>([...CHATS, 'group:e', 'anything', 5]);
  const category = () =>
    maybe(() => ({
      id: maybe(() => random.pick(['k1', 'k2', 'k3', 'k4'])),
      name: maybe(() => 'K'),
      collapsed: junk(),
      conversationIds: some(chat),
      unknown: 1,
    }));
  const space = () =>
    maybe(() => ({
      id: maybe(sid),
      name: maybe(() => 'S'),
      hue: random.pick<unknown>([1, 12, 13, 0, 2.5, 'x', undefined]),
      muted: junk(),
      emoji: random.pick<unknown>(['🎉', '', 3, undefined]),
      categories: some(category),
    }));
  const entry = () =>
    maybe(() =>
      random.chance(0.5)
        ? { type: 'space', id: maybe(sid) }
        : {
            type: 'folder',
            id: maybe(() => random.pick(['f1', 'f2'])),
            name: random.pick<unknown>(['F', 3, undefined]),
            collapsed: junk(),
            spaceIds: some(sid),
            hue: random.pick<unknown>([3, 99, 'x', undefined]),
          },
    );
  const inputs = Array.from({ length: 500 }, () => {
    const data = maybe(() => ({
      spaces: maybe(() => Object.fromEntries(random.list(0, 3, () => [sid(), space()] as const))),
      rail: some(entry),
      homeCollapsed: maybe(() => ({
        conversations: junk(),
        direct: junk(),
        groups: true,
        pinned: true,
      })),
      seeded: junk(),
      other: 1,
    }));
    return JSON.stringify({ v: random.pick([0, 1, 1, 1, 2]), data });
  });
  golden('core', 'stores_spaces_load', inputs, (raw) =>
    written(loadVersioned(createMemoryStorage({ [spacesSchema.key]: raw }), spacesSchema)),
  );
});
