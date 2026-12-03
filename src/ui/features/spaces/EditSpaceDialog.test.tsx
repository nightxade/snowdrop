import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { spacesSelectors } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { EditSpaceDialog } from './EditSpaceDialog';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

describe('the edit space dialog', () => {
  it('does not pull a chat back out of the space it was filed in meanwhile', async () => {
    snowdrop = await bootSnowdrop();
    const mock = (await snowdrop.backendReady) as MockBackend;
    const ines = mock.world.conversationIds.get('dm-ines')!;
    const { stores } = snowdrop;
    const mine = stores.spaces.getState().createSpace({ name: 'Mine', conversationIds: [ines] });
    const other = stores.spaces.getState().createSpace({ name: 'Other' });
    renderWithSnowdrop(snowdrop, <EditSpaceDialog spaceId={mine} onClose={() => undefined} />);
    await settle(snowdrop);
    // Filed elsewhere while the dialog is open, then unticked here.
    act(() => {
      stores.spaces.getState().assign(ines, other);
    });
    fireEvent.click(await screen.findByRole('button', { name: /^Remove Ines/u }));
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle(snowdrop);
    expect(spacesSelectors.spaceOf(ines)(stores.spaces.getState())).toBe(other);
  });
});
