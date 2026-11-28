/**
 * A message that goes (its time is up, deleted for me, removed in any other way) while focus is in
 * a menu opened from its row hands focus on to the neighbour row, never to the page (M15): focus
 * in a surface portalled out of a row is that row's.
 */
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { VirtuosoMockContext } from 'react-virtuoso';
import { afterEach, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { messageId, type Message } from '@/core/domain';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { trackFocusHistory } from '@/ui/primitives/openerFocus';
import { MessagePane } from '../MessagePane';

const snowdrops: Snowdrop[] = [];
const disposers: (() => void)[] = [];
afterEach(async () => {
  cleanup();
  for (const d of disposers.splice(0)) d();
  for (const h of snowdrops.splice(0)) await h.dispose();
});

async function withMenuOpen(expiresAt?: number) {
  const snowdrop = await bootSnowdrop();
  // Somewhere else that had focus before (the sidebar row, in the app): not where focus goes.
  const outside = document.createElement('button');
  document.body.appendChild(outside);
  const stopTracking = trackFocusHistory();
  outside.focus();
  disposers.push(() => {
    stopTracking();
    outside.remove();
  });
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  const author = conv.memberIds[0]!;
  const make = (at: number): Message => ({
    id: messageId(author, at),
    conversationId: conv.id,
    authorId: author,
    sentAt: at,
    receivedAt: at,
    body: `message ${at}`,
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'read',
    kind: 'normal',
  });
  const first = make(5_000_000);
  const second = { ...make(5_001_000), ...(expiresAt === undefined ? {} : { expiresAt }) };
  const third = make(5_002_000);
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id);
    await snowdrop.history.open(conv.id);
  });
  const stored = await snowdrop.repository.upsertMany([first, second, third], {
    backfill: false,
    merge: (existing) => existing,
  });
  act(() => {
    snowdrop.stores.messages
      .getState()
      .replaceWindow(conv.id, stored, { hasMoreBefore: false, hasMoreAfter: false });
  });
  renderWithSnowdrop(
    snowdrop,
    <VirtuosoMockContext.Provider value={{ viewportHeight: 800, itemHeight: 48 }}>
      <ChatControllerProvider value={new ChatController()}>
        <MessagePane conversationId={conv.id} />
      </ChatControllerProvider>
    </VirtuosoMockContext.Provider>,
  );
  await settle(snowdrop);
  const rowOf = (m: Message) =>
    document.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(m.id)}"]`);
  // Virtuoso only renders rows here once its scroller sees a scroll event.
  const scroller = document.querySelector<HTMLElement>('[data-message-scroller]')!;
  await waitFor(
    () => {
      act(() => {
        scroller.dispatchEvent(new Event('scroll'));
      });
      expect(rowOf(second)).not.toBeNull();
    },
    { timeout: 3000 },
  );
  const target = rowOf(second)!;
  act(() => {
    target.focus();
  });
  fireEvent.contextMenu(target);
  const item = await screen.findAllByRole('menuitem');
  act(() => {
    item[0]!.focus();
  });
  expect(document.activeElement?.closest('[role="menu"]')).not.toBeNull();
  return { snowdrop, conv, first, second, third, rowOf };
}

const onTheNeighbour = (id: string) => () => {
  const at = document.activeElement;
  expect(at).not.toBe(document.body);
  expect(at?.closest('[data-message-id]')?.getAttribute('data-message-id')).toBe(id);
};

it('hands focus on to the next row when the message expires under its open menu', async () => {
  const { snowdrop, second, third } = await withMenuOpen(Date.now() + 3_600_000);
  await act(async () => {
    await snowdrop.repository.update(second.id, (m) => ({ ...m, expiresAt: 1 }));
    await snowdrop.sync.purgeExpired();
  });
  await waitFor(onTheNeighbour(third.id));
});

it('hands focus on to the next row when the message is deleted for me under its open menu', async () => {
  const { snowdrop, conv, second, third } = await withMenuOpen();
  await act(async () => {
    await snowdrop.send.deleteForMe(conv.id, second);
  });
  await waitFor(onTheNeighbour(third.id));
});

it('hands focus on to the next row, not to what had it before, when the message goes under its open details', async () => {
  const { snowdrop, conv, second, third } = await withMenuOpen();
  fireEvent.click(await screen.findByRole('menuitem', { name: /details/i }));
  await screen.findByRole('dialog');
  await act(async () => {
    await snowdrop.send.deleteForMe(conv.id, second);
  });
  await waitFor(() => {
    expect(screen.queryByRole('dialog')).toBeNull();
  });
  await waitFor(onTheNeighbour(third.id));
});
