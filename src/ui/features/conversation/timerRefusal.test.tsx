/**
 * The disappearing-messages timer is a message to everyone in the chat (M1): where nothing can be
 * sent (a blocked chat) the control is disabled and a change is refused with the refusal's own words.
 */
import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '@/core/backend/mock';
import type { ConversationId } from '@/core/domain';
import { bootDemo, disposeAll, setViewport } from '@/test/bootDemo';
import { updateConversation } from './actions';

beforeEach(() => {
  setViewport(1440);
});
afterEach(async () => {
  vi.restoreAllMocks();
  cleanup();
  await disposeAll();
});

async function boot() {
  const snowdrop = await bootDemo();
  const mock = (await snowdrop.backendReady) as MockBackend;
  const dm = mock.world.conversationIds.get('dm-ines')!;
  const block = (id: ConversationId) => {
    const peer = mock.world.conversations.get(id)!.memberIds.find((m) => m !== mock.world.self.id)!;
    const contact = snowdrop.stores.contacts.getState().byId[peer]!;
    act(() => {
      snowdrop.stores.contacts.getState().upsert({ ...contact, blocked: true });
    });
  };
  return { snowdrop, mock, dm, block };
}

const rowButton = (id: string) =>
  document.querySelector<HTMLElement>(`button[data-conversation-id="${id}"]`)!;

describe('the disappearing-messages timer in a chat that cannot be sent to', () => {
  it('is disabled in the menu of a blocked chat, and enabled otherwise', async () => {
    const { dm, block } = await boot();
    act(() => {
      fireEvent.contextMenu(rowButton(dm));
    });
    const open = await screen.findByRole('menuitem', { name: 'Disappearing messages' });
    expect(
      open.hasAttribute('data-disabled') || open.getAttribute('aria-disabled') === 'true',
    ).toBe(false);
    act(() => {
      fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    });
    block(dm);
    act(() => {
      fireEvent.contextMenu(rowButton(dm));
    });
    const item = await screen.findByRole('menuitem', { name: 'Disappearing messages' });
    expect(
      item.hasAttribute('data-disabled') || item.getAttribute('aria-disabled') === 'true',
    ).toBe(true);
  });

  it('a change is refused with the refusal’s own wording, not the connection toast', async () => {
    const { snowdrop, mock, dm, block } = await boot();
    const update = vi.spyOn(mock, 'updateConversation');
    block(dm);
    expect(await updateConversation(snowdrop, dm, { expireTimerSec: 3600 })).toBe(false);
    expect(update).not.toHaveBeenCalled();
    const toasts = snowdrop.stores.ui.getState().toasts.map((t) => t.message);
    expect(toasts).toContain('This chat is blocked. Unblock it to send anything here.');
    expect(toasts.join(' ')).not.toContain('Check the connection');
  });
});
