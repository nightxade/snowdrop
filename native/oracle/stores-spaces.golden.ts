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

type Actions = ReturnType<SpacesStore['getState']>;

/** Spaces, categories and folders go by their place among those there are. */
type Op =
  | {
      op: 'create';
      name: string;
      emoji: string | null;
      hue: number | null;
      chats: ConversationId[];
    }
  | { op: 'update'; space: number; patch: Parameters<Actions['updateSpace']>[1] }
  | { op: 'delete' | 'unfolder'; space: number }
  | { op: 'assign'; chat: ConversationId; space: number; category: number | null }
  | { op: 'unassign'; chat: ConversationId }
  | { op: 'move'; chat: ConversationId; category: number; index: number }
  | { op: 'addCategory'; space: number; name: string }
  | { op: 'renameCategory'; space: number; category: number; name: string }
  | { op: 'removeCategory' | 'toggleCategory'; space: number; category: number }
  | { op: 'moveRail'; from: number; to: number }
  | { op: 'folder'; target: number; dragged: number; name: string | null }
  | { op: 'toggleFolder' | 'dissolve'; folder: number }
  | { op: 'renameFolder'; folder: number; name: string }
  | { op: 'folderHue'; folder: number; hue: number | null }
  | { op: 'moveCategory'; space: number; category: number; index: number }
  | { op: 'toggleHome'; section: HomeSection }
  | { op: 'seed'; seeds: Parameters<Actions['seedDefaults']>[0] };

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

function apply(store: SpacesStore, o: Op): string | boolean | null {
  const s = store.getState();
  const space = 'space' in o ? spaceAt(store, o.space) : 'none';
  switch (o.op) {
    case 'create':
      return s.createSpace({
        name: o.name,
        conversationIds: o.chats,
        ...(o.emoji === null ? {} : { emoji: o.emoji }),
        ...(o.hue === null ? {} : { hue: o.hue }),
      });
    case 'update':
      s.updateSpace(space, o.patch);
      break;
    case 'delete':
      s.deleteSpace(space);
      break;
    case 'assign':
      s.assign(
        o.chat,
        space,
        o.category === null ? undefined : ownCategory(store, space, o.category),
      );
      break;
    case 'unassign':
      s.unassign(o.chat);
      break;
    case 'move':
      s.moveConversation(o.chat, categoryAt(store, o.category), o.index);
      break;
    case 'addCategory':
      return s.addCategory(space, o.name);
    case 'renameCategory':
      s.renameCategory(space, ownCategory(store, space, o.category), o.name);
      break;
    case 'removeCategory':
      return s.removeCategory(space, ownCategory(store, space, o.category));
    case 'toggleCategory':
      s.toggleCategory(space, ownCategory(store, space, o.category));
      break;
    case 'moveRail':
      s.moveRailEntry(o.from, o.to);
      break;
    case 'folder':
      return s.createFolder(
        spaceAt(store, o.target),
        spaceAt(store, o.dragged),
        o.name ?? undefined,
      );
    case 'unfolder':
      s.removeFromFolder(space);
      break;
    case 'toggleFolder':
      s.toggleFolder(folderAt(store, o.folder));
      break;
    case 'renameFolder':
      s.renameFolder(folderAt(store, o.folder), o.name);
      break;
    case 'folderHue':
      s.setFolderHue(folderAt(store, o.folder), o.hue);
      break;
    case 'dissolve':
      s.dissolveFolder(folderAt(store, o.folder));
      break;
    case 'moveCategory':
      s.moveCategory(space, ownCategory(store, space, o.category), o.index);
      break;
    case 'toggleHome':
      s.toggleHomeSection(o.section);
      break;
    case 'seed':
      s.seedDefaults(o.seeds);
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
