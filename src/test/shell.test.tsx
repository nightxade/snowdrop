import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { axe } from 'vitest-axe';
import type { ConversationId } from '@/core/domain';
import { spacesSelectors, uiSelectors } from '@/core/stores';
import { buildMemberSections } from '@/ui/features/members';
import { bootDemo, disposeAll, key, settle, setViewport } from './bootDemo';
import { findAnyDialog } from './anyDialog';

beforeEach(() => {
  setViewport(1440);
});

afterEach(async () => {
  cleanup();
  await disposeAll();
});

const sidebar = () => document.querySelector<HTMLElement>('[data-snowdrop="sidebar"]')!;

/**
 * True once focus has landed on the message list: its roving tab stop (a
 * rendered row) or, when Virtuoso hasn't rendered any row yet (as in these
 * tests, which don't mock its viewport), the scroller itself — the same
 * fallback `ListNavigation.focus()` uses.
 */
const focusedOnMessageList = (): boolean => {
  const el = document.activeElement;
  if (!el) return false;
  if (el.hasAttribute('data-message-scroller')) return true;
  return el.hasAttribute('data-roving-item') && el.hasAttribute('data-message-id');
};

describe('buildMemberSections', () => {
  const contact = (id: string, name: string) => ({ id, name, color: 'x' });
  it('puts admins first, sorts by name and shows unknown ids as unknown contacts', () => {
    const sections = buildMemberSections(
      { memberIds: ['c', 'a', 'b', 'ghost'], adminIds: ['b'] },
      { a: contact('a', 'Zed'), b: contact('b', 'Mia'), c: contact('c', 'Ada') },
    );
    expect(sections.map((s) => [s.title, s.members.map((m) => m.name)])).toEqual([
      ['Admins', ['Mia']],
      ['Members', ['Ada', 'Unknown contact', 'Zed']],
    ]);
    expect(
      buildMemberSections({ memberIds: ['a'], adminIds: [] }, { a: contact('a', 'A') }),
    ).toHaveLength(1);
  });
});

describe('quick switcher', () => {
  it('highlights matches, opens with Enter and focuses the message list', async () => {
    const snowdrop = await bootDemo();
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Quick switcher' });
    expect(document.activeElement).toBe(input);
    act(() => {
      fireEvent.change(input, { target: { value: 'orchard' } });
    });
    const options = screen.getAllByRole('option');
    expect(options.length).toBeGreaterThan(0);
    expect(options[0]!.querySelector('mark')?.textContent.toLowerCase()).toContain('orchard');
    key({ key: 'Enter' }, input);
    await settle();
    const selected = uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
    expect(selected).not.toBeNull();
    expect(screen.queryByRole('combobox', { name: 'Quick switcher' })).toBeNull();
    // Default: lands on the message list's current row, not the composer.
    expect(document.activeElement).not.toBe(
      document.querySelector('[data-snowdrop="composer"] textarea'),
    );
    expect(focusedOnMessageList()).toBe(true);
  });

  it('focuses the composer instead when "Focus the message box…" is on', async () => {
    const snowdrop = await bootDemo();
    snowdrop.stores.settings.getState().update('behaviour', { focusComposerOnOpen: true });
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Quick switcher' });
    act(() => {
      fireEvent.change(input, { target: { value: 'orchard' } });
    });
    key({ key: 'Enter' }, input);
    await settle();
    expect(document.activeElement).toBe(
      document.querySelector('[data-snowdrop="composer"] textarea'),
    );
  });

  it('keeps the spaces typed after a prefix, and Backspace takes them before the scope', async () => {
    await bootDemo();
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    const input = await screen.findByRole<HTMLInputElement>('combobox', { name: 'Quick switcher' });
    const type = (value: string) => {
      act(() => {
        fireEvent.change(input, { target: { value } });
      });
    };
    type('>');
    expect(input.value).toBe('');
    type('open ');
    expect(input.value).toBe('open ');
    type('open settings');
    expect(screen.getAllByRole('option')[0]!.textContent).toContain('Open settings');
    type(' ');
    expect(input.value).toBe(' ');
    key({ key: 'Backspace' }, input);
    expect(screen.getByRole('dialog').textContent).not.toContain('Where would you like');
    expect(input.placeholder).toBe('Search commands');
    type('');
    key({ key: 'Backspace' }, input);
    expect(input.placeholder).toBe('Where would you like to go?');
  });

  it('announces "Nothing matches" outside an empty (hidden) listbox', async () => {
    await bootDemo();
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Quick switcher' });
    act(() => {
      fireEvent.change(input, { target: { value: 'qqqzzzxx' } });
    });
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('status').textContent).toContain('Nothing matches');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.querySelector('[cmdk-list]')?.hasAttribute('hidden')).toBe(true);
    const results = await axe(dialog, {
      rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
    });
    expect(results.violations.map((v) => v.id)).toEqual([]);
  });

  it('returns focus to where it was when dismissed', async () => {
    await bootDemo();
    const row = sidebar().querySelectorAll<HTMLElement>('[data-conversation-id]')[1]!;
    act(() => {
      row.focus();
    });
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    await screen.findByRole('combobox');
    key({ key: 'Escape' });
    await settle();
    expect(screen.queryByRole('combobox', { name: 'Quick switcher' })).toBeNull();
    expect(document.activeElement).toBe(row);
  });
});

describe('conversation menu', () => {
  it('opens from the keyboard and applies pin, mute and archive', async () => {
    const snowdrop = await bootDemo();
    const { local } = snowdrop.stores;
    // Not already pinned, so the menu offers "Pin to top" rather than "Unpin".
    const row = sidebar().querySelector<HTMLElement>(
      'section[aria-label="Conversations"] li:not([data-pinned]) [data-conversation-id^="dm:"]',
    )!;
    const id = row.getAttribute('data-conversation-id') as ConversationId;
    const openMenu = async () => {
      // Re-query: pinning reorders the row within the section (a new element).
      const current = sidebar().querySelector<HTMLElement>(`[data-conversation-id="${id}"]`)!;
      act(() => {
        current.focus();
      });
      key({ key: 'F10', shiftKey: true }, current);
      return screen.findByRole('menu');
    };

    let menu = await openMenu();
    act(() => {
      fireEvent.click(within(menu).getByRole('menuitem', { name: /Pin to top/u }));
    });
    expect(local.getState().conversations[id]?.pinned).toBe(true);
    // Pinning just reordered the row to the top of the same section; let that
    // settle before reopening, or the next menu's close/focus-return races it.
    await settle();

    menu = await openMenu();
    act(() => {
      fireEvent.click(within(menu).getByRole('menuitem', { name: /Archive/u }));
    });
    expect(local.getState().conversations[id]?.archived).toBe(true);

    // Muting through the store's action is what the submenu calls; check the row reflects it.
    act(() => {
      local.getState().setArchived(id, false);
      local.getState().setMuted(id, true);
    });
    expect(
      sidebar().querySelector(`[data-conversation-id="${id}"]`)?.getAttribute('aria-label'),
    ).toMatch(/muted/u);
  });
});

describe('spaces', () => {
  it('creates a space from the dialog and deletes it with confirmation', async () => {
    const snowdrop = await bootDemo();
    const { spaces, ui } = snowdrop.stores;
    const before = spacesSelectors.orderedIds(spaces.getState()).length;
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Create a space' }));
    });
    const name = await screen.findByRole('textbox', { name: 'Space name' });
    expect(document.activeElement).toBe(name);
    act(() => {
      fireEvent.change(name, { target: { value: 'Book club' } });
    });
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Create space' }));
    });
    const ids = spacesSelectors.orderedIds(spaces.getState());
    expect(ids).toHaveLength(before + 1);
    const created = ids.at(-1)!;
    expect(spaces.getState().spaces[created]?.name).toBe('Book club');
    expect(ui.getState().selectedSpace).toBe(created);

    act(() => {
      ui.getState().openModal({ type: 'deleteSpace', props: { spaceId: created } });
    });
    const dialog = await findAnyDialog();
    // The safe action has focus.
    expect(document.activeElement?.textContent).toBe('Cancel');
    act(() => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Delete space' }));
    });
    expect(spaces.getState().spaces[created]).toBeUndefined();
    expect(ui.getState().selectedSpace).toBe('home');
  });
});

describe('responsive overlays', () => {
  it('shows the member list as a modal sheet below 1100px; Esc closes it', async () => {
    // Laid out at the 0.9 base scale: a 960 px window is 1067 layout px.
    setViewport(960);
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const spaceId = spacesSelectors.orderedIds(stores.spaces.getState())[0]!;
    const group = stores.spaces.getState().spaces[spaceId]!.categories[0]!.conversationIds[0]!;
    act(() => {
      stores.ui.getState().selectConversation(group, spaceId);
    });
    expect(stores.ui.getState().memberListOpen).toBe(false);
    const toggle = screen.getByRole('button', { name: 'Show member list' });
    act(() => {
      toggle.focus();
      fireEvent.click(toggle);
    });
    const sheet = await screen.findByRole('dialog', { name: 'Members' });
    await settle();
    expect(sheet.contains(document.activeElement)).toBe(true);
    key({ key: 'Escape' });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Members' })).toBeNull();
    expect(stores.ui.getState().memberListOpen).toBe(false);
  });

  it('puts navigation in a drawer below 760px, open until a conversation is picked', async () => {
    setViewport(390);
    await bootDemo();
    const drawer = await screen.findByRole('dialog', { name: 'Navigation' });
    expect(within(drawer).getByRole('navigation', { name: 'Spaces' })).toBeTruthy();
    act(() => {
      fireEvent.click(drawer.querySelector<HTMLElement>('[data-conversation-id]')!);
    });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
    expect(screen.getByRole('button', { name: /Open navigation/u })).toBeTruthy();
  });
});

describe('panels closed by their shortcut keep focus', () => {
  it('a second Ctrl+F closes search from its field and focus goes to the composer', async () => {
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const spaceId = spacesSelectors.orderedIds(stores.spaces.getState())[0]!;
    const group = stores.spaces.getState().spaces[spaceId]!.categories[0]!.conversationIds[0]!;
    act(() => {
      stores.ui.getState().selectConversation(group, spaceId);
    });
    await settle();
    key({ key: 'f', code: 'KeyF', ctrlKey: true });
    const field = await screen.findByRole('searchbox', { name: 'Search messages' });
    await settle();
    expect(document.activeElement).toBe(field);
    key({ key: 'f', code: 'KeyF', ctrlKey: true });
    await settle();
    expect(screen.queryByRole('searchbox', { name: 'Search messages' })).toBeNull();
    expect(document.activeElement?.closest('[data-snowdrop="composer"]')).not.toBeNull();
  });

  it('the chat search closes when another chat opens, and the new chat gets no search field focus', async () => {
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const spaceId = spacesSelectors.orderedIds(stores.spaces.getState())[0]!;
    const [first, second] =
      stores.spaces.getState().spaces[spaceId]!.categories[0]!.conversationIds;
    act(() => {
      stores.ui.getState().selectConversation(first!, spaceId);
    });
    await settle();
    key({ key: 'f', code: 'KeyF', ctrlKey: true });
    await screen.findByRole('searchbox', { name: 'Search messages' });
    act(() => {
      stores.ui.getState().selectConversation(second!, spaceId);
    });
    await settle();
    expect(screen.queryByRole('searchbox', { name: 'Search messages' })).toBeNull();
  });

  it('Ctrl+Shift+M closes the wide member panel from inside it and focus goes to its toggle', async () => {
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const spaceId = spacesSelectors.orderedIds(stores.spaces.getState())[0]!;
    const group = stores.spaces.getState().spaces[spaceId]!.categories[0]!.conversationIds[0]!;
    act(() => {
      stores.ui.getState().selectConversation(group, spaceId);
      stores.ui.getState().toggleMemberList(true);
    });
    await settle();
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    const inside = panel.querySelector<HTMLElement>('button, [tabindex]')!;
    act(() => {
      inside.focus();
    });
    expect(panel.contains(document.activeElement)).toBe(true);
    key({ key: 'M', code: 'KeyM', ctrlKey: true, shiftKey: true });
    await settle();
    expect(document.querySelector('[data-snowdrop="members"]')).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Show member list' }));
  });
});

describe('shortcuts while a dialog is open', () => {
  it('Alt+Up/Down, Ctrl+Shift+M, Ctrl+K and Ctrl+F do nothing behind Settings; they work again once it closes', async () => {
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const selected = () => uiSelectors.selectedConversation(stores.ui.getState());
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    const open = selected();
    expect(open).not.toBeNull();
    const members = stores.ui.getState().memberListOpen;
    act(() => {
      stores.ui.getState().openModal({ type: 'settings' });
    });
    await screen.findByRole('dialog');
    await settle();
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    key({ key: 'ArrowUp', code: 'ArrowUp', altKey: true });
    key({ key: 'M', code: 'KeyM', ctrlKey: true, shiftKey: true });
    key({ key: 'k', code: 'KeyK', ctrlKey: true });
    key({ key: 'f', code: 'KeyF', ctrlKey: true });
    await settle();
    expect(selected()).toBe(open);
    expect(stores.ui.getState().memberListOpen).toBe(members);
    expect(stores.ui.getState().modal?.type).toBe('settings');
    expect(screen.queryByRole('searchbox', { name: 'Search messages' })).toBeNull();
    act(() => {
      stores.ui.getState().closeModal();
    });
    await settle();
    expect(screen.queryByRole('dialog')).toBeNull();
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    expect(selected()).not.toBe(open);
  });
});

/** A viewport that can be resized while mounted: `matchMedia` lists that notify their listeners. */
function resizableViewport(initial: number): (width: number) => void {
  let width = initial;
  const lists = new Set<{ max: number; listeners: Set<() => void>; list: MediaQueryList }>();
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    value: (query: string) => {
      const max = Number(/max-width:\s*([\d.]+)px/u.exec(query)?.[1] ?? 0);
      const listeners = new Set<() => void>();
      const list = {
        get matches() {
          return width <= max;
        },
        media: query,
        addEventListener: (_: string, l: () => void) => listeners.add(l),
        removeEventListener: (_: string, l: () => void) => listeners.delete(l),
      } as unknown as MediaQueryList;
      lists.add({ max, listeners, list });
      return list;
    },
  });
  return (next) => {
    width = next;
    for (const { listeners } of lists) for (const l of listeners) l();
  };
}

describe('navigation drawer across resizes', () => {
  it('the archive view opened in the drawer is still open when the sidebar comes back', async () => {
    const resize = resizableViewport(390);
    await bootDemo();
    const drawer = await screen.findByRole('dialog', { name: 'Navigation' });
    await act(async () => {
      fireEvent.click(within(drawer).getByRole('button', { name: /^Archived chats/u }));
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(within(drawer).getByRole('navigation', { name: 'Archived chats' })).toBeTruthy();
    act(() => {
      resize(1440);
    });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
    expect(within(sidebar()).getByRole('navigation', { name: 'Archived chats' })).toBeTruthy();
  });

  it('a drawer left open when the window is widened does not come back when it is narrowed again', async () => {
    const resize = resizableViewport(390);
    await bootDemo();
    await screen.findByRole('dialog', { name: 'Navigation' });
    act(() => {
      resize(1440);
    });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
    act(() => {
      resize(390);
    });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
  });
});

describe('breakpoints follow the Zoom setting', () => {
  it('at 150% a 1000 px window is laid out like 741 px (the page scale is the zoom times the 0.9 base): the sidebar leaves the page for the drawer', async () => {
    setViewport(1000);
    const snowdrop = await bootDemo();
    expect(sidebar()).toBeTruthy();
    const root = document.documentElement;
    expect(root.hasAttribute('data-below-760')).toBe(false);
    // At 100% the page is scaled by 0.9: a 1000 px window is laid out 1111 px wide.
    expect(root.hasAttribute('data-below-1100')).toBe(false);
    act(() => {
      snowdrop.stores.settings.getState().update('appearance', { zoom: 1.5 });
    });
    await settle();
    expect(document.querySelector('[data-snowdrop="sidebar"]')).toBeNull();
    // The stylesheets' breakpoints (`:root[data-below-760]`) follow the same zoom.
    expect(root.hasAttribute('data-below-760')).toBe(true);
    expect(root.hasAttribute('data-below-640')).toBe(false);
    act(() => {
      snowdrop.stores.settings.getState().update('appearance', { zoom: 1 });
    });
    await settle();
    expect(sidebar()).toBeTruthy();
    expect(root.hasAttribute('data-below-760')).toBe(false);
  });
});

describe('drawer focus and Escape', () => {
  const frames = () =>
    act(async () => {
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 10)));
    });

  it('member sheet: one Esc from a descendant closes it; focus returns to the toggle', async () => {
    setViewport(960);
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    const spaceId = spacesSelectors.orderedIds(stores.spaces.getState())[0]!;
    const group = stores.spaces.getState().spaces[spaceId]!.categories[0]!.conversationIds[0]!;
    act(() => {
      stores.ui.getState().selectConversation(group, spaceId);
    });
    const toggle = screen.getByRole('button', { name: 'Show member list' });
    act(() => {
      toggle.focus();
      fireEvent.click(toggle);
    });
    const sheet = await screen.findByRole('dialog', { name: 'Members' });
    await settle();
    const row = sheet.querySelector<HTMLElement>('[data-snowdrop="member-row"]')!;
    act(() => {
      row.focus();
    });
    key({ key: 'Escape' }, row);
    await frames();
    expect(screen.queryByRole('dialog', { name: 'Members' })).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Show member list' }));
  });

  it('navigation drawer: tapping the conversation that is already open closes it', async () => {
    setViewport(390);
    await bootDemo();
    const drawer = await screen.findByRole('dialog', { name: 'Navigation' });
    const rowOf = (root: HTMLElement) => root.querySelector<HTMLElement>('[data-conversation-id]')!;
    const id = rowOf(drawer).getAttribute('data-conversation-id');
    act(() => {
      fireEvent.click(rowOf(drawer));
    });
    await frames();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: /Open navigation/u }));
    });
    const reopened = await screen.findByRole('dialog', { name: 'Navigation' });
    expect(rowOf(reopened).getAttribute('data-conversation-id')).toBe(id);
    act(() => {
      fireEvent.click(rowOf(reopened));
    });
    await frames();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
  });

  it('navigation drawer: Esc from a row closes it; focus returns to the hamburger', async () => {
    setViewport(390);
    await bootDemo();
    const drawer = await screen.findByRole('dialog', { name: 'Navigation' });
    act(() => {
      fireEvent.click(drawer.querySelector<HTMLElement>('[data-conversation-id]')!);
    });
    await frames();
    const hamburger = screen.getByRole('button', { name: /Open navigation/u });
    act(() => {
      hamburger.focus();
      fireEvent.click(hamburger);
    });
    const reopened = await screen.findByRole('dialog', { name: 'Navigation' });
    await settle();
    const row = reopened.querySelector<HTMLElement>('[data-conversation-id]')!;
    act(() => {
      row.focus();
    });
    key({ key: 'Escape' }, row);
    await frames();
    expect(screen.queryByRole('dialog', { name: 'Navigation' })).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: /Open navigation/u }));
  });
});

describe('accessibility smoke test', () => {
  it('has no axe violations in the demo shell (layout-dependent rules off)', async () => {
    await bootDemo();
    const results = await axe(document.body, {
      rules: {
        // happy-dom has no layout or computed colours; contrast is covered by contrast.test.ts.
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    });
    expect(results.violations.map((v) => `${v.id}: ${v.nodes.length}`)).toEqual([]);
  });
});

describe('conversation navigation keeps focus', () => {
  const composer = () => document.querySelector<HTMLElement>('[data-snowdrop="composer"] textarea');
  const settleFrame = () =>
    act(async () => {
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
    });

  it('Alt+↓ and Alt+Shift+↓ from the composer land on the new message list', async () => {
    const snowdrop = await bootDemo();
    const first = sidebar().querySelector<HTMLElement>('[data-conversation-id]')!;
    act(() => {
      fireEvent.click(first);
    });
    await settleFrame();
    act(() => {
      composer()!.focus();
    });
    const start = uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    await settleFrame();
    const second = uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
    expect(second).not.toBe(start);
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).not.toBe(composer());
    expect(focusedOnMessageList()).toBe(true);

    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true, shiftKey: true });
    await settleFrame();
    // Wherever next-unread went (possibly another space), focus is on its
    // message list, never dropped to <body>.
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).not.toBe(composer());
    expect(focusedOnMessageList()).toBe(true);
  });

  it('Alt+Shift+↓ fires during a held catch-up and walks the real unread state, not the held badges', async () => {
    const snowdrop = await bootDemo();
    const { stores } = snowdrop;
    act(() => {
      for (const id of Object.keys(stores.conversations.getState().byId))
        stores.conversations.getState().setUnread(id as ConversationId, { count: 0, mentions: 0 });
    });
    const first = sidebar().querySelector<HTMLElement>('[data-conversation-id]')!;
    act(() => {
      fireEvent.click(first);
    });
    await settle();
    const start = uiSelectors.selectedConversation(stores.ui.getState());
    const target = Object.keys(stores.conversations.getState().byId).find((id) => id !== start)!;
    act(() => {
      stores.session.getState().setCatchingUp(true);
      stores.session.getState().setNotificationsHeld(true);
      // Arrives during the hold: the held list shows no badge for it yet.
      stores.conversations
        .getState()
        .setUnread(target as ConversationId, { count: 1, mentions: 0 });
    });
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true, shiftKey: true });
    await settle();
    expect(uiSelectors.selectedConversation(stores.ui.getState())).toBe(target);
  });

  it('with "Focus the message box…" on, Alt+↓ from the composer lands in the new composer', async () => {
    const snowdrop = await bootDemo();
    snowdrop.stores.settings.getState().update('behaviour', { focusComposerOnOpen: true });
    // The demo's message requests have no composer to land in; this is about ordinary chats.
    act(() => {
      for (const id of Object.keys(snowdrop.stores.conversations.getState().byId))
        snowdrop.stores.local.getState().markAccepted(id as ConversationId, 0);
    });
    const first = sidebar().querySelector<HTMLElement>('[data-conversation-id]')!;
    act(() => {
      fireEvent.click(first);
    });
    await settleFrame();
    act(() => {
      composer()!.focus();
    });
    const start = uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).not.toBe(start);
    expect(document.activeElement).toBe(composer());
  });

  it('Alt+↓ from a sidebar row moves focus to the next row', async () => {
    const snowdrop = await bootDemo();
    const rows = () => [
      ...sidebar().querySelectorAll<HTMLElement>('[data-conversation-id][data-roving-item]'),
    ];
    act(() => {
      fireEvent.click(rows()[0]!);
    });
    await settleFrame();
    const row = sidebar().querySelector<HTMLElement>(
      `[data-conversation-id="${uiSelectors.selectedConversation(snowdrop.stores.ui.getState())}"][data-roving-item]`,
    )!;
    act(() => {
      row.focus();
    });
    key({ key: 'ArrowDown', code: 'ArrowDown', altKey: true });
    await settleFrame();
    const next = uiSelectors.selectedConversation(snowdrop.stores.ui.getState())!;
    expect(document.activeElement?.getAttribute('data-conversation-id')).toBe(next);
    expect(sidebar().contains(document.activeElement)).toBe(true);
  });
});
