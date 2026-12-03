import { act, cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { SpaceId } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import type { MenuEntry } from '@/ui/primitives';
import { conversationIdFor } from '@/core/domain/testing';
import { deleteSpace, unreadInSpace, useSpaceMenu } from './useSpaceMenu';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

async function boot() {
  snowdrop = await bootSnowdrop();
  const { stores } = snowdrop;
  let ids: SpaceId[] = [];
  act(() => {
    ids = ['First', 'Second', 'Third'].map((name) =>
      stores.spaces.getState().createSpace({ name, conversationIds: [] }),
    );
  });
  return { stores, ids };
}

/** The menu a space's tile would open, read fresh like the menu does on open. */
function menuOf(spaceId: SpaceId): MenuEntry[] {
  let entries: MenuEntry[] = [];
  function Probe() {
    entries = useSpaceMenu(spaceId)();
    return null;
  }
  renderWithSnowdrop(snowdrop!, <Probe />);
  return entries;
}

const item = (entries: MenuEntry[], id: string) =>
  entries.find((e): e is Extract<MenuEntry, { kind: 'item' }> => e.kind === 'item' && e.id === id);

/** Every rail entry's id in order, folders included: the menu moves by position on the whole rail. */
const railSpaces = (stores: Snowdrop['stores']) => stores.spaces.getState().rail.map((e) => e.id);

describe('the space menu: Move up and Move down (keyboard reordering)', () => {
  it('moves a space one place along the rail, and the first cannot move up nor the last down', async () => {
    const { stores, ids } = await boot();
    const [first, second, third] = ids as [SpaceId, SpaceId, SpaceId];
    const before = railSpaces(stores);
    const at = (id: SpaceId) => before.indexOf(id);
    expect(at(first)).toBeLessThan(at(second));

    // The first space on the rail has nowhere up to go.
    const top = before[0] as SpaceId;
    expect(item(menuOf(top), 'move-up')?.disabled).toBe(true);
    expect(item(menuOf(top), 'move-down')?.disabled).toBe(false);
    const bottom = before[before.length - 1] as SpaceId;
    expect(item(menuOf(bottom), 'move-down')?.disabled).toBe(true);
    expect(item(menuOf(bottom), 'move-up')?.disabled).toBe(false);

    const up = item(menuOf(second), 'move-up');
    expect(up).toBeDefined();
    act(() => {
      up?.onSelect();
    });
    const afterUp = railSpaces(stores);
    expect(afterUp.indexOf(second)).toBe(at(second) - 1);
    expect(afterUp.indexOf(first)).toBe(at(first) + 1);

    const down = item(menuOf(second), 'move-down');
    expect(down).toBeDefined();
    act(() => {
      down?.onSelect();
    });
    expect(railSpaces(stores)).toEqual(before);
    expect(railSpaces(stores).indexOf(third)).toBe(at(third));
  });

  it('offers no move entries for a space that is not on the rail', async () => {
    await boot();
    const entries = menuOf('not-a-space');
    expect(entries).toEqual([]);
  });
});

describe('the chats a space counts', () => {
  it('leaves out an id whose conversation is not known', async () => {
    const { stores } = await boot();
    const orphan = conversationIdFor('orphan');
    const space = stores.spaces.getState().createSpace({ name: 'Odd', conversationIds: [orphan] });
    act(() => {
      stores.conversations.getState().setUnread(orphan, { count: 2, mentions: 0 });
    });
    expect(unreadInSpace(snowdrop!, space)).toEqual([]);
  });
});

describe('deleting a space', () => {
  it('forgets the chat that was open there and an archive view held open in it', async () => {
    const { stores, ids } = await boot();
    const [first, second] = ids as [SpaceId, SpaceId];
    const chat = conversationIdFor('1');
    act(() => {
      stores.ui.getState().selectConversation(chat, first);
      stores.ui.getState().rememberConversation(chat, second);
      stores.ui.getState().setArchiveOpenIn(first);
    });
    act(() => {
      deleteSpace(snowdrop!, first);
    });
    const ui = stores.ui.getState();
    expect(Object.keys(ui.selectedConversationBySpace)).not.toContain(first);
    expect(ui.selectedConversationBySpace[second]).toBe(chat);
    expect(ui.archiveOpenIn).toBeNull();
    // Another space's archive view stays.
    act(() => {
      stores.ui.getState().setArchiveOpenIn(second);
      deleteSpace(snowdrop!, first);
    });
    expect(stores.ui.getState().archiveOpenIn).toBe(second);
  });
});
