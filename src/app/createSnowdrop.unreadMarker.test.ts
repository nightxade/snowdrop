/**
 * The "new messages" divider's marker must be this visit's read cursor from the moment a chat is
 * selected: the message list picks where to open (the divider or the end) in the render that
 * selects the chat, before the history open (an effect) would refresh it. With the previous visit's
 * marker, a chat read to its end was opened again at an old divider position, short of its end.
 */
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { ConversationId } from '@/core/domain';
import { bootSnowdrop } from '@/test/renderWithSnowdrop';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  for (const s of snowdrops.splice(0)) await s.dispose();
});

describe('the unread marker on selecting a chat', () => {
  it('is the read cursor as it is now, set before anything renders', async () => {
    const snowdrop = await bootSnowdrop();
    snowdrops.push(snowdrop);
    const { ui, conversations } = snowdrop.stores;
    const [a, b] = Object.keys(conversations.getState().byId) as ConversationId[];
    conversations.getState().setReadCursors({ [a!]: 10 });
    ui.getState().selectConversation(a!);
    expect(ui.getState().unreadMarkers[a!]).toBe(10);

    ui.getState().selectConversation(b!);
    // Read further while away (another device, or read on arrival): the next visit starts from there.
    conversations.getState().setReadCursors({ [a!]: 42 });
    ui.getState().selectConversation(a!);
    expect(ui.getState().unreadMarkers[a!]).toBe(42);
  });
});
