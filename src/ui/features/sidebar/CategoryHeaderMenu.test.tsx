import { act, cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { conversationIdFor } from '@/core/domain/testing';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import type { MenuEntry } from '@/ui/primitives';
import { useCategoryMenu } from './CategoryHeaderMenu';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

describe('the category menu', () => {
  it('counts only real conversations in the delete toast', async () => {
    snowdrop = await bootSnowdrop();
    const mock = (await snowdrop.backendReady) as MockBackend;
    const known = mock.world.conversationIds.get('dm-ines')!;
    const { stores } = snowdrop;
    const space = stores.spaces.getState().createSpace({ name: 'S' });
    const extra = stores.spaces.getState().addCategory(space, 'Extra')!;
    // One known chat and two ids the list never showed.
    stores.spaces.getState().assign(known, space, extra);
    stores.spaces.getState().assign(conversationIdFor('gone1'), space, extra);
    stores.spaces.getState().assign(conversationIdFor('gone2'), space, extra);
    let entries: MenuEntry[] = [];
    function Probe() {
      entries = useCategoryMenu(space, extra)();
      return null;
    }
    renderWithSnowdrop(snowdrop, <Probe />);
    const del = entries.find((e) => e.kind === 'item' && e.id === 'delete');
    act(() => {
      if (del?.kind === 'item') del.onSelect();
    });
    const toasts = stores.ui.getState().toasts;
    expect(toasts.at(-1)?.message).toMatch(/its 1 conversation moved/u);
  });
});
