import { act, cleanup, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import type { Snowdrop } from '@/app/createSnowdrop';
import { conversationIdFor } from '@/core/domain/testing';
import { SpaceTile } from './SpaceTile';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

describe('the rail tile of a space', () => {
  it('counts only the chats the sidebar would show', async () => {
    snowdrop = await bootSnowdrop();
    const { stores } = snowdrop;
    // Filed in the space, but not a known conversation: the sidebar lists nothing for it.
    const orphan = conversationIdFor('orphan');
    const space = stores.spaces
      .getState()
      .createSpace({ name: 'Trips', conversationIds: [orphan] });
    act(() => {
      stores.conversations.getState().setUnread(orphan, { count: 2, mentions: 1 });
    });
    renderWithSnowdrop(snowdrop, <SpaceTile spaceId={space} />);
    await settle(snowdrop);
    const label = () => screen.getByRole('button', { name: /^Trips/ }).getAttribute('aria-label');
    expect(label()).toBe('Trips');
  });
});
