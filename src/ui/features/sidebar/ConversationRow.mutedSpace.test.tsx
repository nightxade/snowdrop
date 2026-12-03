import { act, cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ConversationList } from './ConversationList';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const label = (id: string) =>
  document
    .querySelector<HTMLElement>(`button[data-conversation-id="${id}"]`)!
    .getAttribute('aria-label')!;

describe('a sidebar row in a muted space', () => {
  it('looks muted like the chat the space mute folds into, with no unread badge', async () => {
    snowdrop = await bootSnowdrop();
    const mock = (await snowdrop.backendReady) as MockBackend;
    const ines = mock.world.conversationIds.get('dm-ines')!;
    const { stores } = snowdrop;
    const space = stores.spaces.getState().createSpace({ name: 'Quiet', conversationIds: [ines] });
    act(() => {
      stores.conversations.getState().setUnread(ines, { count: 3, mentions: 0 });
    });
    renderWithSnowdrop(snowdrop, <ConversationList />);
    await settle(snowdrop);
    expect(label(ines)).toMatch(/unread/u);
    expect(label(ines)).not.toMatch(/muted/u);

    act(() => {
      stores.spaces.getState().updateSpace(space, { muted: true });
    });
    await settle(snowdrop);
    expect(label(ines)).toMatch(/muted/u);
    expect(label(ines)).not.toMatch(/unread/u);

    // Mentions still count in a muted space.
    act(() => {
      stores.conversations.getState().setUnread(ines, { count: 3, mentions: 1 });
    });
    await settle(snowdrop);
    expect(label(ines)).toMatch(/1 mention/u);
  });
});
