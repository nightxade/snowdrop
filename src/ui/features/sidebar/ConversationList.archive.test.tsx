import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { axe } from 'vitest-axe';
import type { MockBackend } from '@/core/backend/mock';
import { bootDemo, disposeAll, settle, setViewport } from '@/test/bootDemo';
import { currentNavigationOrder } from './useSidebarModel';

beforeEach(() => {
  setViewport(1440);
});
afterEach(async () => {
  cleanup();
  await disposeAll();
});

async function boot() {
  const snowdrop = await bootDemo();
  const mock = (await snowdrop.backendReady) as MockBackend;
  return { snowdrop, mock };
}
const click = async (el: HTMLElement) => {
  await act(async () => {
    fireEvent.click(el);
    await new Promise((r) => setTimeout(r, 0));
  });
  await settle();
};
const row = (id: string) =>
  document.querySelector<HTMLElement>(`button[data-conversation-id="${id}"]`);
const entry = () => screen.queryByRole('button', { name: /^Archived chats/u });
const list = () => document.querySelector<HTMLElement>('[data-snowdrop="conversation-list"]')!;

describe('archived chats in the sidebar', () => {
  it('lists the phone-archived chat under an entry at the bottom, not among the chats', async () => {
    const { snowdrop, mock } = await boot();
    const tavi = mock.world.conversationIds.get('dm-tavi')!;
    expect(snowdrop.stores.local.getState().conversations[tavi]?.archived).toBe(true);
    expect(row(tavi)).toBeNull();
    const button = entry()!;
    expect(button.textContent).toContain('1');
    // Last thing in the list.
    const nav = list().querySelector('nav')!;
    expect(nav.lastElementChild).toBe(button);
  });

  it('opens an Archived chats view with a way back, and the entry takes focus again on return', async () => {
    const { mock } = await boot();
    const tavi = mock.world.conversationIds.get('dm-tavi')!;
    await click(entry()!);
    const nav = screen.getByRole('navigation', { name: 'Archived chats' });
    expect(within(nav).getByRole('heading', { name: 'Archived chats' })).toBeTruthy();
    expect(within(nav).getByText(/will only appear in the list if new messages/u)).toBeTruthy();
    expect(row(tavi)).not.toBeNull();
    const back = within(nav).getByRole('button', { name: 'Back to conversations' });
    expect(document.activeElement).toBe(back);
    expect((await axe(nav, { rules: { region: { enabled: false } } })).violations).toEqual([]);
    await click(back);
    expect(row(tavi)).toBeNull();
    expect(document.activeElement).toBe(entry());
  });

  it('Unarchive in the view returns the chat to the list; the empty archive says so', async () => {
    const { snowdrop, mock } = await boot();
    const tavi = mock.world.conversationIds.get('dm-tavi')!;
    await click(entry()!);
    await click(within(row(tavi)!.closest('li')!).getByRole('button', { name: 'Unarchive' }));
    expect(snowdrop.stores.local.getState().conversations[tavi]?.archived).toBe(false);
    expect(screen.getByText('No archived chats')).toBeTruthy();
    await click(screen.getByRole('button', { name: 'Back to conversations' }));
    expect(row(tavi)).not.toBeNull();
    expect(entry()).toBeNull();
  });

  it('Back from an archive emptied meanwhile hands focus to the list, not the page (M15)', async () => {
    const { mock } = await boot();
    const tavi = mock.world.conversationIds.get('dm-tavi')!;
    await click(entry()!);
    const back = screen.getByRole('button', { name: 'Back to conversations' });
    await click(within(row(tavi)!.closest('li')!).getByRole('button', { name: 'Unarchive' }));
    // The entry that takes focus again is gone with the last archived chat.
    await click(back);
    expect(entry()).toBeNull();
    const active = document.activeElement as HTMLElement;
    expect(active).not.toBe(document.body);
    expect(active.closest('[data-snowdrop="conversation-list"]')).not.toBeNull();
    expect(active.closest('[data-row-id]')).not.toBeNull();
  });

  it('Archive from the row menu moves a chat under the entry and closes it if open', async () => {
    const { snowdrop, mock } = await boot();
    const ines = mock.world.conversationIds.get('dm-ines')!;
    await click(row(ines)!);
    expect(snowdrop.stores.ui.getState().selectedConversationBySpace.home).toBe(ines);
    act(() => {
      fireEvent.contextMenu(row(ines)!);
    });
    const menu = await screen.findByRole('menu');
    await click(within(menu).getByRole('menuitem', { name: 'Archive' }));
    expect(row(ines)).toBeNull();
    expect(entry()!.textContent).toContain('2');
    expect(snowdrop.stores.ui.getState().selectedConversationBySpace.home).toBeUndefined();
    await click(entry()!);
    expect(row(ines)).not.toBeNull();
    act(() => {
      fireEvent.contextMenu(row(ines)!);
    });
    const again = await screen.findByRole('menu');
    expect(within(again).getByRole('menuitem', { name: 'Unarchive' })).toBeTruthy();
  });

  describe('the Archive toast', () => {
    const archiveButton = (id: string) =>
      within(row(id)!.closest('li')!).getByRole('button', { name: 'Archive' });
    const toasts = (snowdrop: Awaited<ReturnType<typeof boot>>['snowdrop']) =>
      snowdrop.stores.ui.getState().toasts;

    it('offers Undo, which restores the chat and its pin without touching focus', async () => {
      const { snowdrop, mock } = await boot();
      const ines = mock.world.conversationIds.get('dm-ines')!;
      snowdrop.stores.local.getState().setPinned(ines, true);
      await settle();
      await click(archiveButton(ines));
      expect(snowdrop.stores.local.getState().conversations[ines]).toMatchObject({
        archived: true,
        pinned: false,
      });
      const [toast] = toasts(snowdrop);
      expect(toast?.action?.label).toBe('Undo');
      const focused = document.activeElement;
      act(() => {
        toast!.action!.run();
      });
      await settle();
      expect(snowdrop.stores.local.getState().conversations[ines]).toMatchObject({
        archived: false,
        pinned: true,
      });
      expect(row(ines)).not.toBeNull();
      expect(document.activeElement).toBe(focused);
    });

    it('stands for every chat archived while it shows: one toast, Undo restores them all', async () => {
      const { snowdrop, mock } = await boot();
      const ines = mock.world.conversationIds.get('dm-ines')!;
      const priya = mock.world.conversationIds.get('dm-priya')!;
      await click(archiveButton(ines));
      await click(archiveButton(priya));
      expect(toasts(snowdrop)).toHaveLength(1);
      expect(toasts(snowdrop)[0]?.message).toMatch(/^2 chats archived/u);
      // One of them came back by itself meanwhile (a new message): Undo leaves it alone.
      snowdrop.stores.local.getState().setArchived(ines, false);
      act(() => {
        toasts(snowdrop)[0]!.action!.run();
      });
      await settle();
      expect(snowdrop.stores.local.getState().conversations[priya]?.archived).toBe(false);
      expect(snowdrop.stores.local.getState().conversations[ines]?.archived).toBe(false);
    });

    it('starts a new count once the toast is gone', async () => {
      const { snowdrop, mock } = await boot();
      const ines = mock.world.conversationIds.get('dm-ines')!;
      const priya = mock.world.conversationIds.get('dm-priya')!;
      await click(archiveButton(ines));
      act(() => {
        snowdrop.stores.ui.getState().dismissToast(toasts(snowdrop)[0]!.id);
      });
      await click(archiveButton(priya));
      expect(toasts(snowdrop)).toHaveLength(1);
      expect(toasts(snowdrop)[0]?.message).toMatch(/^Conversation archived/u);
    });
  });

  it('archiving a pinned chat unpins it', async () => {
    const { snowdrop, mock } = await boot();
    const ines = mock.world.conversationIds.get('dm-ines')!;
    snowdrop.stores.local.getState().setPinned(ines, true);
    await settle();
    act(() => {
      fireEvent.contextMenu(row(ines)!);
    });
    const menu = await screen.findByRole('menu');
    await click(within(menu).getByRole('menuitem', { name: 'Archive' }));
    expect(snowdrop.stores.local.getState().conversations[ines]).toMatchObject({
      archived: true,
      pinned: false,
    });
  });

  it('a space has its own archive, holding only its own chats', async () => {
    const { snowdrop } = await boot();
    const spaces = snowdrop.stores.spaces.getState().spaces;
    const [space] = Object.values(spaces).filter((s) =>
      s.categories.some((c) => c.conversationIds.length > 0),
    );
    const id = space!.categories.flatMap((c) => c.conversationIds)[0]!;
    snowdrop.stores.local.getState().setArchived(id, true);
    expect(entry()!.textContent).toContain('1');
    act(() => {
      snowdrop.stores.ui.getState().selectSpace(space!.id);
    });
    await settle();
    expect(row(id)).toBeNull();
    expect(entry()!.textContent).toContain('1');
    await click(entry()!);
    expect(row(id)).not.toBeNull();
    // Leaving the space and coming back shows its list again, not the archive.
    act(() => {
      snowdrop.stores.ui.getState().selectSpace('home');
    });
    await settle();
    expect(screen.queryByRole('navigation', { name: 'Archived chats' })).toBeNull();
  });

  it('Alt+Up/Down walk the archive rows while the archive is open, the list rows again after', async () => {
    const { snowdrop, mock } = await boot();
    const tavi = mock.world.conversationIds.get('dm-tavi')!;
    expect(currentNavigationOrder(snowdrop.stores)).not.toContain(tavi);
    await click(entry()!);
    expect(currentNavigationOrder(snowdrop.stores)).toEqual([tavi]);
    await click(screen.getByRole('button', { name: 'Back to conversations' }));
    expect(currentNavigationOrder(snowdrop.stores)).not.toContain(tavi);
  });
});
