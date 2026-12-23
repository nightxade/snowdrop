/**
 * A chat dragged from the sidebar onto the rail moves. The journeys play only the drops that
 * change nothing (onto the space the chat is already in); these are the ones that do.
 */
import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { conversationIdFor } from '@/core/domain/testing';
import { spacesSelectors, type SpaceId } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { CONVERSATION_MIME } from '@/ui/hooks/useConversationDrop';
import { Rail } from './Rail';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const chat = conversationIdFor('dragged');
const carrying = (id: string, type: string = CONVERSATION_MIME) => ({
  dataTransfer: { types: [type], getData: () => id, dropEffect: 'none' },
});

async function boot() {
  snowdrop = await bootSnowdrop();
  const { stores } = snowdrop;
  let space = '' as SpaceId;
  act(() => {
    space = stores.spaces.getState().createSpace({ name: 'Sailing', conversationIds: [] });
  });
  renderWithSnowdrop(snowdrop, <Rail />);
  return {
    stores,
    space,
    spaceOfChat: () => spacesSelectors.spaceOf(chat)(stores.spaces.getState()),
    toasts: () => stores.ui.getState().toasts.map((t) => t.message),
  };
}

const tile = (name: string) => screen.getByRole('button', { name: new RegExp(`^${name}`, 'u') });

describe('dropping a chat on the rail', () => {
  it('onto a space’s tile moves it there, and says so', async () => {
    const t = await boot();
    fireEvent.dragEnter(tile('Sailing'), carrying(chat));
    expect(tile('Sailing').closest('[data-drop]')).not.toBeNull();
    fireEvent.drop(tile('Sailing'), carrying(chat));
    expect(t.spaceOfChat()).toBe(t.space);
    expect(t.toasts()).toContain('Moved to Sailing');
    expect(tile('Sailing').closest('[data-drop]')).toBeNull();
  });

  it('onto Home takes it out of its space, and says so', async () => {
    const t = await boot();
    act(() => {
      t.stores.spaces.getState().assign(chat, t.space);
    });
    fireEvent.drop(tile('Home'), carrying(chat));
    expect(t.spaceOfChat()).toBeNull();
    expect(t.toasts()).toContain('Moved back to Home');
  });

  it('does nothing for a drag that is not a chat', async () => {
    const t = await boot();
    fireEvent.dragEnter(tile('Sailing'), carrying(chat, 'text/plain'));
    fireEvent.drop(tile('Sailing'), carrying(chat, 'text/plain'));
    expect(t.spaceOfChat()).toBeNull();
    expect(t.toasts()).toEqual([]);
  });
});
