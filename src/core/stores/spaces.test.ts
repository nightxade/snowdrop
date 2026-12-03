import { describe, expect, it } from 'vitest';
import { createMemoryStorage, loadVersioned, saveVersioned } from '@/core/persistence';
import { conversationIdFor } from '@/core/domain/testing';
import { withFrozenPrototype } from '@/test/frozenPrototype';
import {
  createSpacesStore,
  defaultSpacesData,
  mergeSpacesData,
  type SpacesData,
  selectSpacesData,
  spacesSchema,
  spacesSelectors,
  type SpacesStore,
} from './spaces';

const [c1, c2, c3, c4] = ['1', '2', '3', '4'].map(conversationIdFor) as [
  ReturnType<typeof conversationIdFor>,
  ReturnType<typeof conversationIdFor>,
  ReturnType<typeof conversationIdFor>,
  ReturnType<typeof conversationIdFor>,
];

function setup(): SpacesStore {
  let n = 0;
  return createSpacesStore(undefined, (prefix) => `${prefix}-${++n}`);
}

const idsIn = (store: SpacesStore, spaceId: string) =>
  store.getState().spaces[spaceId]?.categories.map((c) => c.conversationIds) ?? [];

describe('spacesStore', () => {
  it('creates spaces with a default category and appends them to the rail', () => {
    const store = setup();
    const work = store
      .getState()
      .createSpace({ name: ' Work ', emoji: '💼', conversationIds: [c1, c2, c1] });
    expect(store.getState().spaces[work]).toMatchObject({ name: 'Work', emoji: '💼' });
    expect(idsIn(store, work)).toEqual([[c1, c2]]);
    expect(spacesSelectors.orderedIds(store.getState())).toEqual([work]);
  });

  it('keeps a conversation in at most one space', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A', conversationIds: [c1] });
    const b = store.getState().createSpace({ name: 'B', conversationIds: [c1, c2] });
    expect(idsIn(store, a)).toEqual([[]]);
    expect(idsIn(store, b)).toEqual([[c1, c2]]);
    store.getState().assign(c2, a);
    expect(idsIn(store, a)).toEqual([[c2]]);
    expect(spacesSelectors.spaceOf(c2)(store.getState())).toBe(a);
    store.getState().unassign(c2);
    expect(spacesSelectors.spaceOf(c2)(store.getState())).toBeNull();
  });

  it('shows DMs in Home even when assigned, groups only when unassigned', () => {
    const store = setup();
    store.getState().createSpace({ name: 'A', conversationIds: [c1] });
    expect(spacesSelectors.isInHome(c1, 'group')(store.getState())).toBe(false);
    expect(spacesSelectors.isInHome(c1, 'direct')(store.getState())).toBe(true);
    expect(spacesSelectors.isInHome(c2, 'group')(store.getState())).toBe(true);
  });

  it('manages categories and moves conversations between them', () => {
    const store = setup();
    const s = store.getState().createSpace({ name: 'S', conversationIds: [c1, c2, c3] });
    const cat = store.getState().addCategory(s, 'Trips')!;
    store.getState().moveConversation(c3, cat, 0);
    store.getState().moveConversation(c1, cat, 5);
    expect(idsIn(store, s)).toEqual([[c2], [c3, c1]]);
    store.getState().moveConversation(c1, cat, 0);
    expect(idsIn(store, s)).toEqual([[c2], [c1, c3]]);
    store.getState().toggleCategory(s, cat);
    expect(store.getState().spaces[s]?.categories[1]?.collapsed).toBe(true);
    expect(store.getState().removeCategory(s, cat)).toBe(true);
    expect(idsIn(store, s)).toEqual([[c2, c1, c3]]);
    // The last category cannot be removed.
    const only = store.getState().spaces[s]!.categories[0]!.id;
    expect(store.getState().removeCategory(s, only)).toBe(false);
  });

  it('moves a conversation into another space’s category', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A', conversationIds: [c1] });
    const b = store.getState().createSpace({ name: 'B' });
    const bCat = store.getState().spaces[b]!.categories[0]!.id;
    store.getState().moveConversation(c1, bCat, 0);
    expect(idsIn(store, a)).toEqual([[]]);
    expect(idsIn(store, b)).toEqual([[c1]]);
  });

  it('reorders the rail and builds folders', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A' });
    const b = store.getState().createSpace({ name: 'B' });
    const c = store.getState().createSpace({ name: 'C' });
    store.getState().moveRailEntry(2, 0);
    expect(spacesSelectors.orderedIds(store.getState())).toEqual([c, a, b]);

    const folder = store.getState().createFolder(a, c)!;
    expect(store.getState().rail).toEqual([
      { type: 'folder', id: folder, name: 'Folder', collapsed: false, spaceIds: [a, c] },
      { type: 'space', id: b },
    ]);
    // Dropping onto a folder member joins the folder.
    expect(store.getState().createFolder(c, b)).toBe(folder);
    expect(spacesSelectors.orderedIds(store.getState())).toEqual([a, c, b]);

    store.getState().removeFromFolder(b);
    store.getState().removeFromFolder(c);
    // A folder of one dissolves back into a plain tile.
    expect(store.getState().rail).toEqual([
      { type: 'space', id: a },
      { type: 'space', id: c },
      { type: 'space', id: b },
    ]);
  });

  it('deletes a space, returning its conversations to Home', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A', conversationIds: [c4] });
    const b = store.getState().createSpace({ name: 'B' });
    store.getState().createFolder(a, b);
    store.getState().deleteSpace(a);
    expect(store.getState().rail).toEqual([{ type: 'space', id: b }]);
    expect(spacesSelectors.spaceOf(c4)(store.getState())).toBeNull();
  });

  it('seeds defaults exactly once', () => {
    const store = setup();
    const seeds = [
      {
        name: 'Work',
        emoji: '💼',
        categories: [
          { name: 'Teams', conversationIds: [c1] },
          { name: 'Social', conversationIds: [c2] },
        ],
      },
    ];
    store.getState().seedDefaults(seeds);
    store.getState().seedDefaults(seeds);
    const spaces = Object.values(store.getState().spaces);
    expect(spaces).toHaveLength(1);
    expect(spaces[0]?.categories.map((c) => [c.name, c.conversationIds])).toEqual([
      ['Teams', [c1]],
      ['Social', [c2]],
    ]);
  });

  it('round-trips through versioned storage and repairs bad data', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A', conversationIds: [c1] });
    const storage = createMemoryStorage();
    saveVersioned(storage, spacesSchema, selectSpacesData(store.getState()));
    expect(loadVersioned(storage, spacesSchema).spaces[a]?.name).toBe('A');

    const broken = createMemoryStorage({
      [spacesSchema.key]: JSON.stringify({
        v: 1,
        data: {
          spaces: {
            x: {
              id: 'x',
              name: 'X',
              categories: [{ id: 'k', name: 'K', conversationIds: [c1, 5] }],
            },
            bad: 1,
          },
          rail: [{ type: 'space', id: 'ghost' }],
        },
      }),
    });
    const repaired = loadVersioned(broken, spacesSchema);
    expect(Object.keys(repaired.spaces)).toEqual(['x']);
    expect(repaired.spaces.x?.categories[0]?.conversationIds).toEqual([c1]);
    // Orphaned spaces are re-added to the rail; ghosts dropped.
    expect(repaired.rail).toEqual([{ type: 'space', id: 'x' }]);
  });

  it('never prunes assignments; hides unknown conversations instead', () => {
    const store = setup();
    const a = store.getState().createSpace({ name: 'A', conversationIds: [c1, c2] });
    const category = store.getState().spaces[a]!.categories[0]!;
    expect(spacesSelectors.visibleConversationIds(category, { [c2]: {} })).toEqual([c2]);
    expect(idsIn(store, a)).toEqual([[c1, c2]]);
  });

  it('restores invariants when parsing duplicated data', () => {
    const cat = (id: string, conversationIds: string[]) => ({ id, name: id, conversationIds });
    const storage = createMemoryStorage({
      [spacesSchema.key]: JSON.stringify({
        v: 1,
        data: {
          spaces: {
            s1: { id: 's1', name: 'S1', categories: [cat('k1', [c1, c2, c1]), cat('k1', [c3])] },
            s2: { id: 's2', name: 'S2', categories: [cat('k2', [c2, c4])] },
          },
          rail: [
            { type: 'space', id: 's1' },
            { type: 'folder', id: 'f', name: 'F', spaceIds: ['s1', 's2'] },
            { type: 'space', id: 's2' },
          ],
        },
      }),
    });
    const data = loadVersioned(storage, spacesSchema);
    expect(data.spaces.s1?.categories.map((c) => c.conversationIds)).toEqual([[c1, c2]]);
    expect(data.spaces.s2?.categories.map((c) => c.conversationIds)).toEqual([[c4]]);
    // The folder lost s1 (already on the rail) and collapsed to a plain tile.
    expect(data.rail).toEqual([
      { type: 'space', id: 's1' },
      { type: 'space', id: 's2' },
    ]);
  });
});

describe('stored spaces', () => {
  it('parses a space id that Object.prototype already has, under a frozen prototype', () => {
    const raw = {
      v: 1,
      data: {
        spaces: {
          constructor: {
            id: 'constructor',
            name: 'Odd',
            categories: [{ id: 'cat', name: 'C', conversationIds: [c1] }],
          },
        },
        rail: [],
        seeded: true,
      },
    };
    const storage = createMemoryStorage({ [spacesSchema.key]: JSON.stringify(raw) });
    const loaded = withFrozenPrototype(() => loadVersioned(storage, spacesSchema));
    expect(Object.keys(loaded.spaces)).toEqual(['constructor']);
    expect(loaded.rail).toEqual([{ type: 'space', id: 'constructor' }]);
  });
});

describe('one placement per chat', () => {
  const placements = (data: { spaces: SpacesData['spaces'] }, id: string): number =>
    Object.values(data.spaces)
      .flatMap((s) => s.categories.flatMap((k) => k.conversationIds))
      .filter((x) => x === id).length;

  it('seedDefaults files a chat at most once, in the first seed that lists it', () => {
    let n = 0;
    const store = createSpacesStore(undefined, (p) => `${p}-${++n}`);
    store.getState().seedDefaults([
      { name: 'A', categories: [{ name: 'X', conversationIds: [c1, c1] }] },
      { name: 'B', categories: [{ name: 'Y', conversationIds: [c1, c2] }] },
    ]);
    expect(placements(store.getState(), c1)).toBe(1);
    expect(placements(store.getState(), c2)).toBe(1);
    const a = Object.values(store.getState().spaces).find((s) => s.name === 'A')!;
    expect(a.categories[0]!.conversationIds).toEqual([c1]);
  });

  it('mergeSpacesData keeps the existing placement when both sides file a chat', () => {
    const a = createSpacesStore(undefined, (p) => `${p}-a`);
    const b = createSpacesStore(undefined, (p) => `${p}-b`);
    const sa = a.getState().createSpace({ name: 'A', conversationIds: [c1] });
    const sb = b.getState().createSpace({ name: 'B', conversationIds: [c1, c2] });
    const merged = mergeSpacesData(
      { ...defaultSpacesData(), spaces: a.getState().spaces, rail: a.getState().rail },
      { ...defaultSpacesData(), spaces: b.getState().spaces, rail: b.getState().rail },
    );
    expect(placements(merged, c1)).toBe(1);
    expect(merged.spaces[sa]!.categories[0]!.conversationIds).toEqual([c1]);
    expect(merged.spaces[sb]!.categories[0]!.conversationIds).toEqual([c2]);
  });
});
