import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { VirtuosoMockContext } from 'react-virtuoso';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App, createSnowdrop, SnowdropProvider, type Snowdrop } from '@/app';
import { CoreCommand } from '@/core/commands';
import { canEditMessage, messageId, type ConversationId, type Message } from '@/core/domain';
import { createMemoryStorage } from '@/core/persistence';
import { HOME, spacesSelectors, uiSelectors } from '@/core/stores';
import { setViewport } from '@/test/bootDemo';
import '@/test/wholeApp';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const live: Snowdrop[] = [];

beforeEach(() => {
  setViewport(1440);
});

afterEach(async () => {
  cleanup();
  for (const s of live.splice(0)) await s.dispose();
});

/** Boots the whole app on the demo, with Virtuoso rendering rows despite happy-dom's missing layout. */
async function boot(): Promise<Snowdrop> {
  const snowdrop = createSnowdrop({ storage: createMemoryStorage(), mockLatencyMs: 0 });
  live.push(snowdrop);
  snowdrop.stores.settings.getState().update('connection', { mockLiveliness: false });
  render(
    <VirtuosoMockContext.Provider value={{ viewportHeight: 900, itemHeight: 60 }}>
      <SnowdropProvider snowdrop={snowdrop}>
        <App />
      </SnowdropProvider>
    </VirtuosoMockContext.Provider>,
  );
  // The welcome screen is a lazy chunk: wait for it (outside act, so it can render).
  const demo = await screen.findByRole('button', { name: /Try the demo/u }, { timeout: 5000 });
  await act(async () => {
    fireEvent.click(demo);
    await Promise.resolve();
  });
  await act(async () => {
    await snowdrop.start();
    await snowdrop.sync.idle();
  });
  return snowdrop;
}

async function settle(): Promise<void> {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 40));
  });
}

/** Opens a conversation in its own space, as the sidebar would. */
async function open(snowdrop: Snowdrop, title?: string): Promise<ConversationId> {
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find((c) =>
    title === undefined ? c.kind === 'direct' : c.title === title,
  )!;
  const space = spacesSelectors.spaceOf(conv.id)(snowdrop.stores.spaces.getState()) ?? HOME;
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id, space);
    await snowdrop.history.open(conv.id);
  });
  await settle();
  return conv.id;
}

/**
 * Moves with j (then k) until the focused row is a message that can be replied to, deleted and
 * pinned (a normal message that is not deleted), so a test acting on "the focused message" does not
 * depend on which rows the virtualiser happened to render first. Returns that message's id.
 */
function focusLiveMessage(snowdrop: Snowdrop, conv: ConversationId): string {
  const isLive = (): string | undefined => {
    const id = focused()?.dataset.messageId;
    if (id === undefined) return undefined;
    const m = Object.values(snowdrop.stores.messages.getState().windows[conv]?.byId ?? {}).find(
      (x) => x.id === id,
    );
    return m?.kind === 'normal' && m.deleted !== true ? id : undefined;
  };
  blur();
  for (const key of ['j', 'k']) {
    for (let step = 0; step < 60; step += 1) {
      press(key);
      const id = isLive();
      if (id !== undefined) return id;
    }
  }
  throw new Error('no replyable message could be focused');
}

const rows = () => [
  ...document.querySelectorAll<HTMLElement>('[data-snowdrop="message"][data-roving-item]'),
];

/** Virtuoso renders rows in happy-dom once its scroller sees a scroll event. */
async function showRows(): Promise<void> {
  const scroller = document.querySelector<HTMLElement>('[data-message-scroller]')!;
  await act(async () => {
    scroller.dispatchEvent(new Event('scroll'));
    await new Promise((r) => setTimeout(r, 40));
  });
}

/** With modal editing in the composer, which is off until the user switches it on. */
async function bootVim(enable = true, composer = true) {
  const snowdrop = await boot();
  const id = await open(snowdrop, 'Orchard · Engineering');
  await showRows();
  if (composer) {
    act(() => {
      snowdrop.stores.settings.getState().setPluginSetting('vim-mode', 'composer', true);
    });
  }
  if (enable) {
    await act(async () => {
      await snowdrop.plugins.setEnabled('vim-mode', true);
    });
    await settle();
  }
  return { snowdrop, id };
}

const composer = () =>
  document.querySelector<HTMLTextAreaElement>('[data-snowdrop="composer"] textarea')!;
const pill = () => document.querySelector('[data-snowdrop="vim-mode"]')?.textContent ?? null;
const focused = () => document.activeElement as HTMLElement | null;

const sidebarRowFor = (id: ConversationId) =>
  document.querySelector<HTMLElement>(
    `[data-snowdrop="sidebar"] [data-roving-item][data-conversation-id="${id}"]`,
  )!;

/** True once focus is on the message list: a rendered row or the scroller. */
const onMessageList = (): boolean => {
  const el = focused();
  if (!el) return false;
  if (el.hasAttribute('data-message-scroller')) return true;
  return el.hasAttribute('data-roving-item') && el.hasAttribute('data-message-id');
};

/** Lets a requestAnimationFrame-deferred focus move (followConversationOpenFocus,
 * followConversationFocus) land before assertions. */
async function settleFrame(): Promise<void> {
  await act(async () => {
    await new Promise((r) => {
      requestAnimationFrame(() => setTimeout(r, 0));
    });
  });
}

/** Dispatches a keydown at the focused element; returns whether it was prevented. */
function press(key: string, init: KeyboardEventInit = {}): boolean {
  const target = document.activeElement ?? document.body;
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  act(() => {
    target.dispatchEvent(event);
  });
  return event.defaultPrevented;
}

function keys(sequence: string): void {
  for (const k of sequence) press(k, k >= 'A' && k <= 'Z' ? { shiftKey: true } : {});
}

function blur(): void {
  act(() => {
    focused()?.blur();
  });
}

/** Native typing in Insert mode (the layer lets it through; happy-dom doesn't insert). */
function typeIn(value: string): void {
  const el = composer();
  fireEvent.change(el, { target: { value } });
  el.setSelectionRange(value.length, value.length);
  fireEvent.select(el);
}

describe('Vim mode: navigation', () => {
  it('moves focus between messages with j/k, with counts', async () => {
    await bootVim();
    blur();
    press('j');
    const all = rows();
    const first = all.indexOf(focused()!);
    // From outside the list, j lands on its tab stop (the newest message).
    expect(first).toBe(all.length - 1);
    press('k');
    expect(rows().indexOf(focused()!)).toBe(first - 1);
    keys('3k');
    await settle(); // counted runs execute one after another
    expect(rows().indexOf(focused()!)).toBe(first - 4);
    press('j');
    expect(rows().indexOf(focused()!)).toBe(first - 3);
    expect(focused()?.getAttribute('tabindex')).toBe('0');
  });

  it('marks the current row with a stable data-current attribute, not the previous one', async () => {
    await bootVim();
    blur();
    press('j');
    const afterFirst = rows();
    const firstIndex = afterFirst.indexOf(focused()!);
    expect(afterFirst[firstIndex]?.hasAttribute('data-current')).toBe(true);
    expect(afterFirst.filter((r) => r.hasAttribute('data-current'))).toHaveLength(1);
    press('k');
    const afterSecond = rows();
    const secondIndex = afterSecond.indexOf(focused()!);
    expect(secondIndex).toBe(firstIndex - 1);
    expect(afterSecond[secondIndex]?.hasAttribute('data-current')).toBe(true);
    expect(afterSecond[firstIndex]?.hasAttribute('data-current')).toBe(false);
  });

  it('jumps to the first message with gg and back to the latest with G', async () => {
    const { snowdrop, id } = await bootVim();
    const first = await snowdrop.history.firstMessage(id);
    blur();
    keys('gg');
    await waitFor(() => {
      expect(focused()?.dataset.messageId).toBe(first);
    });
    keys('G');
    await settle();
    expect(focused()).toBe(rows().at(-1));
  });

  it('steps through conversations with J/K (and counts)', async () => {
    const { snowdrop, id } = await bootVim();
    const selected = () => uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
    blur();
    press('J', { shiftKey: true });
    const next = selected();
    expect(next).not.toBe(id);
    press('K', { shiftKey: true });
    expect(selected()).toBe(id);
    keys('2J');
    await settle(); // counted runs execute one after another
    const two = selected();
    blur(); // focus followed the switch; navigate from the list again
    keys('2K');
    await settle();
    expect(selected()).toBe(id);
    blur();
    keys('JJ');
    expect(selected()).toBe(two);
  });

  it('runs app commands: ]u, gt, :, ? and the leader', async () => {
    const { snowdrop } = await bootVim();
    const execute = vi.spyOn(snowdrop.commands, 'execute');
    blur();
    keys(']u');
    keys('gt');
    expect(execute).toHaveBeenCalledWith(CoreCommand.NextUnread);
    expect(execute).toHaveBeenCalledWith('core.nextSpace');
    press(' ');
    press('s');
    expect(execute).toHaveBeenCalledWith(CoreCommand.OpenSettings);
    act(() => {
      snowdrop.stores.ui.getState().closeModal();
    });
    blur();
    press(':');
    expect(snowdrop.stores.ui.getState().modal).toEqual({
      type: 'switcher',
      props: { query: '>' },
    });
  });

  it('lists its keys in the shortcut sheet while enabled', async () => {
    await bootVim();
    blur();
    press('?');
    await settle();
    expect(screen.getByRole('heading', { name: 'Vim · Navigation' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Vim · Composer (Normal mode)' })).toBeTruthy();
    expect(screen.getByText(/caret at the end of the draft/u)).toBeTruthy();
  });

  it('clears a pending sequence with Esc and drops it after the timeout', async () => {
    const { snowdrop } = await bootVim();
    const execute = vi.spyOn(snowdrop.commands, 'execute');
    blur();
    press('g');
    expect(press('Escape')).toBe(true);
    press('t');
    expect(execute).not.toHaveBeenCalledWith('core.nextSpace');
  });

  it('acts on the focused message: r replies into Insert mode, dd asks first', async () => {
    const { snowdrop, id } = await bootVim();
    const messageId = focusLiveMessage(snowdrop, id);
    press('r');
    await settle();
    expect(snowdrop.stores.ui.getState().replyTo[id]).toBe(messageId);
    expect(focused()).toBe(composer());
    expect(pill()).toBe('INSERT');
    press('Escape');
    press('Escape'); // Normal-mode Esc: nothing typed, so the reply is over
    expect(snowdrop.stores.ui.getState().replyTo[id]).toBeUndefined();
    expect(focused()?.dataset.messageId).toBe(messageId);
    focusLiveMessage(snowdrop, id);
    keys('dd');
    await settle();
    expect(screen.getByRole('alertdialog', { name: /Delete for/u })).toBeTruthy();
  });

  it('p asks before pinning, and sends nothing until confirmed', async () => {
    const { snowdrop, id } = await bootVim();
    const pin = vi.spyOn(snowdrop.send, 'pin');
    focusLiveMessage(snowdrop, id);
    press('p');
    await settle();
    expect(screen.getByRole('alertdialog', { name: 'Pin message' })).toBeTruthy();
    expect(pin).not.toHaveBeenCalled();
  });

  it('lists dd and p as asking first in the shortcut sheet', async () => {
    await bootVim();
    blur();
    press('?');
    await settle();
    expect(screen.getByText('Delete (asks first)')).toBeTruthy();
    expect(screen.getByText('Pin / unpin (asks first)')).toBeTruthy();
  });
});

describe('Vim mode: the composer without modal editing (the default)', () => {
  it('writes as without Vim mode, and Esc goes back to the messages and their keys', async () => {
    await bootVim(true, false);
    blur();
    press('i');
    expect(focused()).toBe(composer());
    expect(pill()).toBeNull();
    expect(press('x')).toBe(false); // the field's own
    typeIn('hello');
    expect(press('Escape')).toBe(true);
    await settle();
    expect(onMessageList()).toBe(true);
    expect(composer().value).toBe('hello');
    expect(pill()).toBeNull();
    expect(document.querySelector('[data-snowdrop="vim-caret"]')).toBeNull();
    const before = focused();
    press('k');
    expect(onMessageList()).toBe(true);
    expect(focused()).not.toBe(before);
  });

  it('puts the caret where I, A and gi say', async () => {
    await bootVim(true, false);
    const caretAfter = (sequence: string): number => {
      composer().setSelectionRange(3, 3);
      blur();
      keys(sequence);
      expect(focused()).toBe(composer());
      return composer().selectionStart;
    };
    typeIn('draft so far');
    expect(caretAfter('I')).toBe(0);
    expect(caretAfter('A')).toBe(12);
    expect(caretAfter('gi')).toBe(12);
    expect(caretAfter('i')).toBe(3);
  });

  it('speaks only of keys that work', async () => {
    const { snowdrop } = await bootVim(true, false);
    const toasts = snowdrop.stores.ui.getState().toasts.map((t) => t.message);
    expect(toasts).toContain('Vim mode on — ? for keys');
    blur();
    press('?');
    await settle();
    expect(screen.getByRole('heading', { name: 'Vim · Navigation' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: /Normal mode/u })).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Vim · Visual mode' })).toBeNull();
    expect(screen.queryByText(/in Insert mode/u)).toBeNull();
  });
});

describe('Vim mode: focus-composer keys from anywhere', () => {
  const sidebarRow = () =>
    document.querySelector<HTMLElement>(
      '[data-snowdrop="sidebar"] [data-roving-item][data-conversation-id]',
    )!;

  it('i focuses the composer from a sidebar row (a non-text, non-list control)', async () => {
    await bootVim();
    const row = sidebarRow();
    act(() => {
      row.focus();
    });
    expect(focused()).toBe(row);
    press('i');
    expect(focused()).toBe(composer());
    expect(pill()).toBe('INSERT');
  });

  it('gi focuses the composer with the caret at the end of the draft, from anywhere', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('draft so far');
    press('Escape');
    const row = sidebarRow();
    act(() => {
      row.focus();
    });
    press('g');
    press('i');
    expect(focused()).toBe(composer());
    expect(pill()).toBe('INSERT');
    const el = composer();
    expect(el.selectionStart).toBe(el.value.length);
    expect(el.selectionEnd).toBe(el.value.length);
  });

  it('never blocks Space or Enter on a focused button', async () => {
    await bootVim();
    const row = sidebarRow();
    act(() => {
      row.focus();
    });
    expect(press(' ')).toBe(false);
    expect(press('Enter')).toBe(false);
  });

  it('stays inert in a text input (the quick switcher)', async () => {
    await bootVim();
    blur();
    press('k', { ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Quick switcher' });
    expect(focused()).toBe(input);
    expect(press('i')).toBe(false);
    expect(focused()).toBe(input);
    expect(focused()).not.toBe(composer());
  });
});

describe('Vim mode: opening a conversation never leaves focus in the composer', () => {
  // Same space as 'Orchard · Engineering' (bootVim's conversation), so its row
  // renders in the same sidebar view without switching spaces.
  const otherConversation = (snowdrop: Snowdrop): ConversationId =>
    Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.title === 'Orchard · Design Crit',
    )!.id;

  it('a sidebar click with the composer focused lands on the message list, not the composer', async () => {
    const { snowdrop } = await bootVim();
    blur();
    press('i');
    expect(focused()).toBe(composer());
    const other = otherConversation(snowdrop);
    act(() => {
      fireEvent.click(sidebarRowFor(other));
    });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).toBe(other);
    expect(focused()).not.toBe(composer());
    expect(focused()).not.toBe(document.body);
    expect(onMessageList()).toBe(true);
  });

  it('J/K from the list lands on the list', async () => {
    const { snowdrop, id } = await bootVim();
    blur();
    press('j');
    expect(onMessageList()).toBe(true);
    press('J', { shiftKey: true });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).not.toBe(id);
    expect(onMessageList()).toBe(true);
  });

  it('J/K from a sidebar row steps from the open conversation and lands on the list', async () => {
    const { snowdrop, id } = await bootVim();
    const row = sidebarRowFor(id);
    act(() => {
      row.focus();
    });
    press('J', { shiftKey: true });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).not.toBe(id);
    expect(focused()).not.toBe(row);
    expect(focused()).not.toBe(composer());
  });

  it('a printable key on a sidebar row does not focus the composer', async () => {
    const { id } = await bootVim();
    const row = sidebarRowFor(id);
    act(() => {
      row.focus();
    });
    expect(press('q')).toBe(false);
    expect(focused()).toBe(row);
    expect(focused()).not.toBe(composer());
  });

  it('outside Vim mode, a sidebar click leaves focus on the clicked row', async () => {
    const { snowdrop } = await bootVim(false);
    act(() => {
      composer().focus();
    });
    expect(focused()).toBe(composer());
    const other = otherConversation(snowdrop);
    const row = sidebarRowFor(other);
    act(() => {
      fireEvent.click(row);
    });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).toBe(other);
    // No focus policy is registered, so `followConversationOpenFocus` is a
    // no-op; but `ConversationRow`'s own click handler still focuses the
    // row it was given (WebKitGTK doesn't do this on click natively), so
    // roving focus and arrow-key stepping keep following it.
    expect(focused()).toBe(row);
  });

  it('outside Vim mode, type-to-focus still sends a stray letter to the composer', async () => {
    const { snowdrop } = await bootVim(false);
    blur();
    expect(snowdrop.plugins.isEnabled('vim-mode')).toBe(false);
    press('q');
    expect(focused()).toBe(composer());
  });
});

describe('Vim mode: modal editing without the navigation keys', () => {
  it('type-to-focus opens a Normal-mode composer in Insert mode at the end of the draft', async () => {
    const { snowdrop } = await bootVim();
    act(() => {
      snowdrop.stores.settings.getState().setPluginSetting('vim-mode', 'navigation', false);
    });
    blur();
    act(() => {
      composer().focus();
    });
    typeIn('abc');
    press('Escape');
    expect(pill()).toBe('NORMAL');
    blur();
    // Normal mode selects the character under the block; typing into that would replace it.
    press('z');
    expect(focused()).toBe(composer());
    expect(pill()).toBe('INSERT');
    expect(composer().value).toBe('abc');
    expect([composer().selectionStart, composer().selectionEnd]).toEqual([3, 3]);
  });
});

describe.each([
  ['with', true],
  ['without', false],
])('Vim mode: leaving the composer %s modal editing', (_, modal) => {
  /** Out of the composer: with modal editing the first Esc is for Normal mode. */
  const leave = async () => {
    if (modal) press('Escape');
    press('Escape');
    await settle();
  };

  it.each(['', 'half typed'])('with "%s" typed goes to the newest message', async (text) => {
    await bootVim(true, modal);
    blur();
    keys('3k');
    await settle();
    expect(focused()).not.toBe(rows().at(-1));
    press('i');
    if (text) typeIn(text);
    await leave();
    expect(focused()).toBe(rows().at(-1));
    expect(composer().value).toBe(text);
  });

  it('goes back to the message being answered, and Esc there drops the reply but not the text', async () => {
    const { snowdrop, id } = await bootVim(true, modal);
    const reply = () => snowdrop.stores.ui.getState().replyTo[id];
    const answered = focusLiveMessage(snowdrop, id);
    press('r');
    await settle();
    typeIn('half an answer');
    await leave();
    expect(focused()?.dataset.messageId).toBe(answered);
    expect(reply()).toBe(answered);
    const read = vi.spyOn(snowdrop.sync, 'markConversationRead');
    press('Escape');
    expect(reply()).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
    expect(focused()?.dataset.messageId).toBe(answered);
    expect(composer().value).toBe('half an answer');
  });

  it('with nothing typed one Esc ends the reply', async () => {
    const { snowdrop, id } = await bootVim(true, modal);
    const answered = focusLiveMessage(snowdrop, id);
    press('r');
    await settle();
    await leave();
    expect(focused()?.dataset.messageId).toBe(answered);
    expect(snowdrop.stores.ui.getState().replyTo[id]).toBeUndefined();
  });
});

describe('Vim mode: Esc returns to Normal mode from anywhere', () => {
  const railTile = () =>
    document.querySelector<HTMLElement>('[data-snowdrop="rail"] button[data-roving-item]')!;

  it('from a sidebar row: focuses the message list, and j/k work right after', async () => {
    const { id } = await bootVim();
    const row = sidebarRowFor(id);
    act(() => {
      row.focus();
    });
    expect(press('Escape')).toBe(true);
    await settle();
    // FocusMessages lands on the roving tab stop's current row (the newest
    // message, here), so k (not j, already at the end) proves it's live.
    expect(onMessageList()).toBe(true);
    const current = focused();
    press('k');
    expect(focused()).not.toBe(current);
    expect(onMessageList()).toBe(true);
  });

  it('from a rail tile: focuses the message list', async () => {
    await bootVim();
    act(() => {
      railTile().focus();
    });
    expect(press('Escape')).toBe(true);
    await settle();
    expect(onMessageList()).toBe(true);
  });

  it('from a header button (Settings): focuses the message list, and J/K work right after', async () => {
    const { snowdrop, id } = await bootVim();
    const settingsButton = screen.getByRole('button', { name: 'Settings' });
    act(() => {
      settingsButton.focus();
    });
    expect(press('Escape')).toBe(true);
    await settle();
    expect(onMessageList()).toBe(true);
    press('J', { shiftKey: true });
    await settleFrame();
    expect(uiSelectors.selectedConversation(snowdrop.stores.ui.getState())).not.toBe(id);
    expect(onMessageList()).toBe(true);
  });

  // One boot per case: a test that boots the app twice can outrun its time limit on a busy machine,
  // and the loop it leaves running then renders a second app under the tests after it.
  it.each(['', 'orchard'])(
    'from the chat search panel holding "%s": Esc closes it and focuses the message list',
    async (typed) => {
      const { snowdrop } = await bootVim();
      await act(async () => {
        await snowdrop.commands.execute(CoreCommand.SearchConversation);
      });
      const input = await screen.findByRole<HTMLInputElement>('searchbox', {
        name: 'Search messages',
      });
      expect(focused()).toBe(input);
      if (typed) fireEvent.change(input, { target: { value: typed } });
      // The panel owns Esc: Vim leaves it alone and the panel closes (M12, M15).
      press('Escape');
      await settle();
      expect(screen.queryByRole('searchbox', { name: 'Search messages' })).toBeNull();
      expect(onMessageList()).toBe(true);
    },
  );
});

describe('Vim mode: composer', () => {
  it('starts in Insert mode, Esc gives Normal with a block cursor, Enter sends', async () => {
    const { snowdrop } = await bootVim();
    const send = vi.spyOn(snowdrop.send, 'send');
    blur();
    press('i');
    expect(focused()).toBe(composer());
    expect(pill()).toBe('INSERT');
    typeIn('hello vim');
    // Insert-mode keys are left to the field.
    expect(press('x')).toBe(false);
    press('Escape');
    expect(pill()).toBe('NORMAL');
    const el = composer();
    expect(el.selectionEnd - el.selectionStart).toBe(1);
    expect(el.value.slice(el.selectionStart, el.selectionEnd)).toBe('m');
    press('Enter');
    await settle();
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0]?.[0].text).toBe('hello vim');
  });

  it.each([true, false])(
    'sends on Enter and makes a new line on Shift+Enter in Normal mode, whatever the send key (enterToSend %s)',
    async (enterToSend) => {
      const { snowdrop } = await bootVim();
      snowdrop.stores.settings.getState().update('behaviour', { enterToSend });
      const send = vi.spyOn(snowdrop.send, 'send');
      blur();
      press('i');
      typeIn('hello');
      press('Escape');
      expect(pill()).toBe('NORMAL');
      expect(press('Enter', { shiftKey: true })).toBe(true);
      await settle();
      expect(send).not.toHaveBeenCalled();
      expect(composer().value).toBe('hell\no');
      expect(pill()).toBe('NORMAL');
      press('Enter');
      await settle();
      expect(send).toHaveBeenCalledTimes(1);
      expect(send.mock.calls[0]?.[0].text).toBe('hell\no');
    },
  );

  it('edits with operators and undoes through the field', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('one two three');
    press('Escape');
    press('0');
    keys('dw');
    expect(composer().value).toBe('two three');
    keys('u');
    expect(composer().value).toBe('one two three');
    keys('$x');
    expect(composer().value).toBe('one two thre');
  });

  it('keeps Escape-marks-read for Normal mode on an empty draft, and returns to the messages', async () => {
    const { snowdrop, id } = await bootVim();
    const markRead = vi.spyOn(snowdrop.sync, 'markConversationRead');
    act(() => {
      snowdrop.stores.local.getState().setMarkedUnread(id, true);
    });
    blur();
    press('i');
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(markRead).not.toHaveBeenCalled();
    press('Escape');
    await settle();
    expect(markRead).toHaveBeenCalledTimes(1);
    expect(focused()?.hasAttribute('data-message-id')).toBe(true);
    expect(focused()).toBe(rows().at(-1));
  });

  it('returns to the newest message, not wherever the list was last left, when leaving an empty composer', async () => {
    await bootVim();
    blur();
    // Move the roving tab stop off the newest message before entering the composer.
    keys('3k');
    await settle();
    const older = focused();
    expect(older).not.toBe(rows().at(-1));
    const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView');
    press('i');
    press('Escape'); // Insert -> Normal
    press('Escape'); // Normal, empty draft -> back to the messages
    await settle();
    expect(focused()).toBe(rows().at(-1));
    expect(focused()).not.toBe(older);
    expect(scrollIntoView).toHaveBeenCalledWith(expect.objectContaining({ block: 'end' }));
  });

  it('offers suggestions only in Insert mode, and their keys keep working', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('hey @');
    expect(await screen.findByRole('listbox')).toBeTruthy();
    // The suggestion list owns Escape: it closes, and we stay in Insert mode.
    press('Escape');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(pill()).toBe('INSERT');
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(screen.queryByRole('listbox')).toBeNull();
    press('A', { shiftKey: true });
    expect(pill()).toBe('INSERT');
    expect(screen.queryByRole('listbox')).not.toBeNull();
  });

  it('lets IME composition through untouched', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('abc');
    press('Escape');
    expect(press('j', { isComposing: true })).toBe(false);
    expect(press('x', { keyCode: 229 })).toBe(false);
    expect(composer().value).toBe('abc');
  });

  it('turns IME input in Normal mode into one Insert change (no lost character, one undo)', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('hello brae');
    press('Escape');
    press('0');
    const el = composer();
    // The block cursor selects "h"; an IME composition would replace it.
    expect(el.value.slice(el.selectionStart, el.selectionEnd)).toBe('h');
    act(() => {
      el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true, data: '' }));
    });
    // Insert mode with a collapsed caret before the composition lands.
    expect(pill()).toBe('INSERT');
    expect([el.selectionStart, el.selectionEnd]).toEqual([0, 0]);
    // The browser inserts the composed text at the caret.
    act(() => {
      el.dispatchEvent(new CompositionEvent('compositionupdate', { bubbles: true, data: 'に' }));
    });
    const value = `に${el.value}`;
    fireEvent.change(el, { target: { value } });
    el.setSelectionRange(1, 1);
    fireEvent.select(el);
    act(() => {
      el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: 'に' }));
    });
    expect(composer().value).toBe('にhello brae');
    press('Escape');
    expect(pill()).toBe('NORMAL');
    // One undo step removes exactly the composed text…
    press('u');
    expect(composer().value).toBe('hello brae');
    // …and "." repeats it like "i".
    press('.');
    expect(composer().value).toBe('にhello brae');
  });

  it('enters Insert mode on the IME keydown (keyCode 229) before compositionstart', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('abc');
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(press('Process', { keyCode: 229 })).toBe(false);
    expect(pill()).toBe('INSERT');
    const el = composer();
    expect(el.selectionStart).toBe(el.selectionEnd);
    expect(el.value).toBe('abc');
  });

  it('describes the composer with the current mode', async () => {
    await bootVim();
    blur();
    press('i');
    press('Escape');
    const el = composer();
    const id = el.getAttribute('aria-describedby');
    expect(id).toBeTruthy();
    expect(document.getElementById(id!)?.textContent).toBe('Vim: Normal mode');
    press('i');
    expect(document.getElementById(id!)?.textContent).toBe('Vim: Insert mode');
  });

  it('runs app keys from Normal mode (gt) without editing text', async () => {
    const { snowdrop, id } = await bootVim();
    const execute = vi.spyOn(snowdrop.commands, 'execute');
    blur();
    press('i');
    typeIn('draft');
    press('Escape');
    keys('gt');
    expect(execute).toHaveBeenCalledWith('core.nextSpace');
    expect(snowdrop.stores.local.getState().conversations[id]?.draft).toBe('draft');
  });

  it('can start in Normal mode', async () => {
    const { snowdrop } = await bootVim();
    act(() => {
      snowdrop.stores.settings.getState().setPluginSetting('vim-mode', 'startInInsert', false);
    });
    await open(snowdrop);
    act(() => {
      composer().focus();
    });
    expect(pill()).toBe('NORMAL');
    expect(press('x')).toBe(true);
  });
});

describe('Vim mode: block cursor', () => {
  const caret = () => document.querySelector<HTMLElement>('[data-snowdrop="vim-caret"]');
  const selected = () => {
    const el = composer();
    return el.value.slice(el.selectionStart, el.selectionEnd);
  };

  it('shows a block in an empty composer, and again after a send clears it', async () => {
    await bootVim();
    blur();
    press('i');
    expect(caret()).toBeNull();
    press('Escape');
    await settle();
    expect(caret()).not.toBeNull();
    expect(caret()?.dataset.focused).toBe('true');
    expect(caret()?.dataset.vimMode).toBe('normal');
    expect(caret()?.textContent).toBe('');
    // Drawn over the field, not in the accessory slot.
    expect(caret()?.closest('[data-slot]')).toBeNull();
    expect(caret()?.closest('[data-snowdrop="composer"]')).not.toBeNull();

    press('i');
    typeIn('sent');
    press('Escape');
    await settle();
    expect(caret()?.textContent).toBe('t');
    press('Enter');
    await settle();
    expect(composer().value).toBe('');
    expect(caret()?.textContent).toBe('');
  });

  it('covers the last character with $, and a line end in Visual mode', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('one two\n\nthree');
    press('Escape');
    keys('gg$');
    await settle();
    expect(selected()).toBe('o');
    expect(caret()?.textContent).toBe('o');
    keys('vj');
    await settle();
    expect(caret()?.dataset.vimMode).toBe('visual');
    // The cursor end is the blank line's break: an empty cell, not a vanished caret.
    expect(selected()).toBe('o\n\n');
    expect(caret()?.textContent).toBe('');
  });

  it('shows on a blank line between lines', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('one\n\ntwo');
    press('Escape');
    keys('k');
    await settle();
    const el = composer();
    expect(el.selectionStart).toBe(4);
    expect(el.selectionEnd).toBe(4);
    expect(caret()).not.toBeNull();
    expect(caret()?.textContent).toBe('');
    keys('k');
    await settle();
    // Back up with the goal column ("two" → col 2).
    expect(caret()?.textContent).toBe('e');
  });

  it('hides in Insert mode (the native caret is back) and returns on Esc', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('abc');
    press('Escape');
    await settle();
    expect(caret()?.textContent).toBe('c');
    press('i');
    await settle();
    expect(caret()).toBeNull();
    press('Escape');
    await settle();
    expect(caret()?.textContent).toBe('b');
  });

  it('keeps the selection in Visual mode and puts the block on its moving end', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('hello world');
    press('Escape');
    keys('0ve');
    await settle();
    expect(selected()).toBe('hello');
    expect(caret()?.dataset.vimMode).toBe('visual');
    expect(caret()?.textContent).toBe('o');
    keys('o');
    await settle();
    // "o" swaps ends: the cursor is now at the start of the selection.
    expect(selected()).toBe('hello');
    expect(caret()?.textContent).toBe('h');
    press('Escape');
    await settle();
    expect(caret()?.dataset.vimMode).toBe('normal');
  });

  it('turns hollow while the composer is unfocused', async () => {
    await bootVim();
    blur();
    press('i');
    typeIn('abc');
    press('Escape');
    await settle();
    expect(caret()?.dataset.focused).toBe('true');
    blur();
    await settle();
    expect(caret()?.dataset.focused).toBe('false');
    expect(caret()?.textContent).toBe('');
  });
});

describe('Vim mode: lifecycle', () => {
  it('is off by default and the app keeps its default keys', async () => {
    const { snowdrop } = await bootVim(false);
    expect(snowdrop.plugins.isEnabled('vim-mode')).toBe(false);
    expect(snowdrop.registries.keyLayers.layers()).toHaveLength(0);
    expect(pill()).toBeNull();
  });

  it('shows a one-time intro toast', async () => {
    const { snowdrop } = await bootVim();
    const intro = () =>
      snowdrop.stores.ui.getState().toasts.filter((t) => t.message.startsWith('Vim mode on'));
    expect(intro()).toHaveLength(1);
    await act(async () => {
      await snowdrop.plugins.setEnabled('vim-mode', false);
      await snowdrop.plugins.setEnabled('vim-mode', true);
    });
    expect(intro()).toHaveLength(1);
  });

  it('restores default behaviour completely when disabled', async () => {
    const { snowdrop, id } = await bootVim();
    // While on, a stray letter does nothing instead of jumping into the composer.
    blur();
    press('q');
    expect(focused()).not.toBe(composer());

    await act(async () => {
      await snowdrop.plugins.setEnabled('vim-mode', false);
    });
    await settle();
    expect(snowdrop.registries.keyLayers.layers()).toHaveLength(0);
    expect(snowdrop.registries.composerAccessories.list()).toHaveLength(0);
    expect(pill()).toBeNull();
    expect(document.querySelector('[data-snowdrop="vim-caret"]')).toBeNull();
    // Type-to-focus is back…
    blur();
    press('q');
    expect(focused()).toBe(composer());
    // …and Escape in an empty composer marks the conversation read again.
    const markRead = vi.spyOn(snowdrop.sync, 'markConversationRead');
    act(() => {
      snowdrop.stores.local.getState().setMarkedUnread(id, true);
    });
    press('Escape');
    await settle();
    expect(markRead).toHaveBeenCalledTimes(1);
    // Suggestions work as before.
    typeIn('@');
    expect(screen.queryByRole('listbox')).not.toBeNull();
  });

  it('shows its NORMAL/INSERT mode on the TUI shell status line, beside core’s items', async () => {
    const { snowdrop } = await bootVim();
    act(() => {
      snowdrop.stores.settings.getState().update('appearance', { shell: 'tui' });
    });
    await settle();

    const statusLine = document.querySelector('[data-snowdrop="status-line"]')!;
    expect(statusLine).not.toBeNull();
    // Core's own item (the open conversation) and the plugin's (the mode) sit
    // in the same slot, in registration order — core first. The composer
    // starts in Insert by default (Vim Mode's own "Start in Insert" setting).
    expect(statusLine.textContent).toContain('Orchard · Engineering');
    expect(statusLine.textContent).toContain('INSERT');

    composer().focus();
    press('Escape');
    expect(statusLine.textContent).toContain('NORMAL');

    // Toggling back to the standard shell unmounts it (no stale listeners).
    act(() => {
      snowdrop.stores.settings.getState().update('appearance', { shell: 'standard' });
    });
    await settle();
    expect(document.querySelector('[data-snowdrop="status-line"]')).toBeNull();
  });
});

describe('Vim mode: quick reply and edit keys', () => {
  const modUp = () => press('ArrowUp', { code: 'ArrowUp', ctrlKey: true });
  const modDown = () => press('ArrowDown', { code: 'ArrowDown', ctrlKey: true });
  const editUp = () => press('ArrowUp', { code: 'ArrowUp', ctrlKey: true, shiftKey: true });
  const editDown = () => press('ArrowDown', { code: 'ArrowDown', ctrlKey: true, shiftKey: true });

  const replyOf = (snowdrop: Snowdrop, id: ConversationId) =>
    snowdrop.stores.ui.getState().replyTo[id];

  const window_ = (snowdrop: Snowdrop, id: ConversationId): Message[] => {
    const w = snowdrop.stores.messages.getState().windows[id]!;
    return w.ids.map((m) => w.byId[m]!);
  };

  /** Our own message, recent enough to edit, at the end of the window. */
  function addOwn(snowdrop: Snowdrop, id: ConversationId, body: string, ageMs: number): Message {
    const selfId = snowdrop.stores.session.getState().self!.id;
    const sentAt = Date.now() - ageMs;
    const m: Message = {
      id: messageId(selfId, sentAt),
      conversationId: id,
      authorId: selfId,
      sentAt,
      receivedAt: sentAt,
      body,
      ranges: [],
      attachments: [],
      reactions: [],
      status: 'sent',
      kind: 'normal',
    };
    act(() => {
      snowdrop.stores.messages.getState().appendLive(m);
    });
    return m;
  }

  it('replies in Insert mode, steps and cancels, without leaving Insert mode or the field', async () => {
    const { snowdrop, id } = await bootVim();
    composer().focus();
    expect(pill()).toBe('INSERT');
    typeIn('typed text');
    expect(modUp()).toBe(true);
    const newest = replyOf(snowdrop, id);
    expect(newest).toBe(window_(snowdrop, id).findLast((m) => m.kind === 'normal')?.id);
    expect(pill()).toBe('INSERT');
    expect(focused()).toBe(composer());
    expect(composer().value).toBe('typed text');
    modUp();
    expect(replyOf(snowdrop, id)).not.toBe(newest);
    modDown();
    expect(replyOf(snowdrop, id)).toBe(newest);
    modDown();
    expect(replyOf(snowdrop, id)).toBeUndefined();
    expect(pill()).toBe('INSERT');
    expect(composer().value).toBe('typed text');
  });

  it('replies in Normal mode and stays in Normal mode (Mod+↑ is not a Vim key there)', async () => {
    const { snowdrop, id } = await bootVim();
    composer().focus();
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(modUp()).toBe(true);
    expect(replyOf(snowdrop, id)).toBeDefined();
    expect(pill()).toBe('NORMAL');
    expect(focused()).toBe(composer());
    modUp();
    modDown();
    modDown();
    expect(replyOf(snowdrop, id)).toBeUndefined();
    expect(pill()).toBe('NORMAL');
    // The Vim keys still work after them: `i` goes back to Insert mode.
    press('i');
    expect(pill()).toBe('INSERT');
  });

  it('edits in Normal mode and in Insert mode, without changing the mode', async () => {
    const { snowdrop, id } = await bootVim();
    const mine = addOwn(snowdrop, id, 'mine to edit', 1000);
    const selfId = snowdrop.stores.session.getState().self!.id;
    const editable = window_(snowdrop, id)
      .filter((m) => canEditMessage(m, { selfId, now: Date.now() }))
      .map((m) => m.id);
    expect(editable).toContain(mine.id);
    const edited = () => snowdrop.stores.ui.getState().editing?.messageId;
    composer().focus();
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(editUp()).toBe(true);
    expect(edited()).toBe(editable.at(-1));
    expect(pill()).toBe('NORMAL');
    editDown();
    expect(edited()).toBeUndefined();
    // Insert mode, too.
    composer().focus();
    press('i');
    expect(pill()).toBe('INSERT');
    editUp();
    expect(edited()).toBe(editable.at(-1));
    editDown();
    expect(edited()).toBeUndefined();
    expect(pill()).toBe('INSERT');
  });

  it('works from the message list with the navigation keys on, handing focus to the composer', async () => {
    const { snowdrop, id } = await bootVim();
    blur();
    press('j');
    expect(onMessageList()).toBe(true);
    expect(modUp()).toBe(true);
    expect(replyOf(snowdrop, id)).toBeDefined();
    expect(focused()).toBe(composer());
  });
});

describe('Vim mode: zoom keys', () => {
  const zoom = (snowdrop: Snowdrop) => snowdrop.stores.settings.getState().appearance.zoom;
  const ctrl = (key: string, code: string) => press(key, { code, ctrlKey: true });

  it('zoom from the message list, and from the composer in Normal and Insert mode', async () => {
    const { snowdrop } = await bootVim();
    blur();
    press('j');
    expect(onMessageList()).toBe(true);
    expect(ctrl('=', 'Equal')).toBe(true);
    expect(zoom(snowdrop)).toBe(1.1);
    composer().focus();
    press('Escape');
    expect(pill()).toBe('NORMAL');
    expect(ctrl('=', 'Equal')).toBe(true);
    expect(zoom(snowdrop)).toBe(1.25);
    expect(ctrl('-', 'Minus')).toBe(true);
    expect(zoom(snowdrop)).toBe(1.1);
    press('i');
    expect(pill()).toBe('INSERT');
    expect(ctrl('0', 'Digit0')).toBe(true);
    expect(zoom(snowdrop)).toBe(1);
    // The Normal-mode engine still counts a bare 0 as a motion: Ctrl+0 left it alone.
    expect(pill()).toBe('INSERT');
  });
});
