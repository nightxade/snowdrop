/**
 * An inline edit open in a chat is sent into it like a message: when the chat is blocked (on the
 * phone, say) the editor goes with the composer, and does not come back with an unblock (M1, M15).
 * Focus in a popover opened from the composer goes on with it, never to the page.
 */
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from './ChatController';
import { ConversationArea } from './ConversationArea';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

it('closes the inline editor of a chat that is blocked meanwhile, for good', async () => {
  snowdrop = await bootSnowdrop();
  const app = snowdrop;
  const mock = (await app.backendReady) as MockBackend;
  const dm = mock.world.conversationIds.get('dm-priya')!;
  const other = mock.world.conversationIds.get('dm-ines')!;
  renderWithSnowdrop(
    app,
    <ChatControllerProvider value={new ChatController()}>
      <ConversationArea conversationId={dm} />
    </ChatControllerProvider>,
  );
  await settle(app);
  const ui = app.stores.ui.getState();
  ui.setEditing({ conversationId: dm, messageId: 'x:1' as never });
  expect(app.stores.ui.getState().editing).not.toBeNull();
  await act(async () => {
    await app.requests.applySynced({ conversationId: dm, answer: 'block', at: 4_000_000_000_000 });
  });
  await settle(app);
  expect(app.stores.ui.getState().editing).toBeNull();
  await act(async () => {
    await app.requests.applySynced({
      conversationId: dm,
      answer: 'unblockAndAccept',
      at: 4_000_000_001_000,
    });
  });
  await settle(app);
  expect(app.stores.ui.getState().editing).toBeNull();
  // An edit parked for another chat is that chat's own business.
  act(() => {
    app.stores.ui.getState().setEditing({ conversationId: other, messageId: 'x:2' as never });
  });
  await settle(app);
  expect(app.stores.ui.getState().editing).toMatchObject({ conversationId: other });
});

it('hands focus on, not to the page, when the chat is blocked under an open sticker picker', async () => {
  snowdrop = await bootSnowdrop();
  const app = snowdrop;
  const mock = (await app.backendReady) as MockBackend;
  const dm = mock.world.conversationIds.get('dm-priya')!;
  renderWithSnowdrop(
    app,
    <ChatControllerProvider value={new ChatController()}>
      <div data-message-scroller tabIndex={-1} />
      <ConversationArea conversationId={dm} />
    </ChatControllerProvider>,
  );
  await settle(app);
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Stickers' }));
    await Promise.resolve();
  });
  await waitFor(() => {
    expect(document.activeElement?.closest('[data-snowdrop="sticker-picker"]')).not.toBeNull();
  });
  await act(async () => {
    await app.requests.applySynced({ conversationId: dm, answer: 'block', at: 4_000_000_000_000 });
  });
  await settle(app);
  expect(screen.queryByRole('button', { name: 'Stickers' })).toBeNull();
  expect(document.activeElement).not.toBe(document.body);
  expect(document.activeElement).toBe(document.querySelector('[data-message-scroller]'));
});
