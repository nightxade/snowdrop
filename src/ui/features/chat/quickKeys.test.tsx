import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { VirtuosoMockContext } from 'react-virtuoso';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App, createSnowdrop, SnowdropProvider, type Snowdrop } from '@/app';
import { CoreCommand } from '@/core/commands';
import {
  canEditMessage,
  messageId,
  type ConversationId,
  type Message,
  type MessageId,
} from '@/core/domain';
import { createMemoryStorage } from '@/core/persistence';
import { HOME, spacesSelectors } from '@/core/stores';
import { setViewport } from '@/test/bootDemo';
import '@/test/wholeApp';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const live: Snowdrop[] = [];

beforeEach(() => {
  setViewport(1440);
});

afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  for (const s of live.splice(0)) await s.dispose();
});

async function settle(): Promise<void> {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 40));
  });
}

/** Boots the whole app on the demo and opens a group chat, rows rendered. */
async function boot(): Promise<{ snowdrop: Snowdrop; conv: ConversationId }> {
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
  const demo = await screen.findByRole('button', { name: /Try the demo/u }, { timeout: 5000 });
  await act(async () => {
    fireEvent.click(demo);
    await Promise.resolve();
  });
  await act(async () => {
    await snowdrop.start();
    await snowdrop.sync.idle();
  });
  const found = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  const space = spacesSelectors.spaceOf(found.id)(snowdrop.stores.spaces.getState()) ?? HOME;
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(found.id, space);
    await snowdrop.history.open(found.id);
  });
  await settle();
  const scroller = document.querySelector<HTMLElement>('[data-message-scroller]')!;
  await act(async () => {
    scroller.dispatchEvent(new Event('scroll'));
    await new Promise((r) => setTimeout(r, 40));
  });
  return { snowdrop, conv: found.id };
}

const composer = () =>
  document.querySelector<HTMLTextAreaElement>('[data-snowdrop="composer"] textarea')!;

const loaded = (snowdrop: Snowdrop, conv: ConversationId): Message[] => {
  const w = snowdrop.stores.messages.getState().windows[conv]!;
  return w.ids.map((id) => w.byId[id]!);
};

/** What R takes in this (accepted, writable) chat: shown messages that went out, or are going. */
const replyable = (snowdrop: Snowdrop, conv: ConversationId): MessageId[] => {
  const selfId = snowdrop.stores.session.getState().self!.id;
  return loaded(snowdrop, conv)
    .filter(
      (m) => m.kind === 'normal' && !m.deleted && !(m.status === 'failed' && m.authorId === selfId),
    )
    .map((m) => m.id);
};

/** What E takes: our own messages the edit rules allow now. */
const editable = (snowdrop: Snowdrop, conv: ConversationId): MessageId[] => {
  const selfId = snowdrop.stores.session.getState().self!.id;
  return loaded(snowdrop, conv)
    .filter((m) => canEditMessage(m, { selfId, now: Date.now() }))
    .map((m) => m.id);
};

function addOwn(snowdrop: Snowdrop, conv: ConversationId, body: string, ageMs: number): Message {
  const selfId = snowdrop.stores.session.getState().self!.id;
  const sentAt = Date.now() - ageMs;
  const m: Message = {
    id: messageId(selfId, sentAt),
    conversationId: conv,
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

/** Dispatches an arrow key at the focused element; returns whether it was prevented. */
function arrow(dir: 'Up' | 'Down', mods: KeyboardEventInit = {}, target?: EventTarget): boolean {
  const el = target ?? document.activeElement ?? document.body;
  const event = new KeyboardEvent('keydown', {
    key: `Arrow${dir}`,
    code: `Arrow${dir}`,
    bubbles: true,
    cancelable: true,
    ...mods,
  });
  act(() => {
    el.dispatchEvent(event);
  });
  return event.defaultPrevented;
}

const modUp = () => arrow('Up', { ctrlKey: true });
const modDown = () => arrow('Down', { ctrlKey: true });
const editUp = () => arrow('Up', { ctrlKey: true, shiftKey: true });
const editDown = () => arrow('Down', { ctrlKey: true, shiftKey: true });

const replyOf = (snowdrop: Snowdrop, conv: ConversationId) =>
  snowdrop.stores.ui.getState().replyTo[conv];
const editingOf = (snowdrop: Snowdrop) => snowdrop.stores.ui.getState().editing?.messageId;

function focusComposer(): HTMLTextAreaElement {
  const el = composer();
  act(() => {
    el.focus();
  });
  return el;
}

describe('quick reply keys (Mod+↑ / Mod+↓)', () => {
  it('starts a reply to the newest message, steps older and newer, and cancels past the newest', async () => {
    const { snowdrop, conv } = await boot();
    const ids = replyable(snowdrop, conv);
    expect(ids.length).toBeGreaterThan(3);
    const newest = ids.at(-1)!;
    const el = focusComposer();
    fireEvent.change(el, { target: { value: 'half a thought' } });

    expect(replyOf(snowdrop, conv)).toBeUndefined();
    expect(modUp()).toBe(true);
    expect(replyOf(snowdrop, conv)).toBe(newest);
    expect(modUp()).toBe(true);
    expect(replyOf(snowdrop, conv)).toBe(ids.at(-2));
    modUp();
    expect(replyOf(snowdrop, conv)).toBe(ids.at(-3));
    modDown();
    expect(replyOf(snowdrop, conv)).toBe(ids.at(-2));
    modDown();
    expect(replyOf(snowdrop, conv)).toBe(newest);
    // Past the newest: the reply is cancelled.
    modDown();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    // Another Mod+↓ with no reply does nothing.
    modDown();
    expect(replyOf(snowdrop, conv)).toBeUndefined();

    // What was typed stays, and focus never left the composer.
    expect(composer().value).toBe('half a thought');
    expect(document.activeElement).toBe(composer());
  });

  it('shows the reply bar, like R, and drops it when the reply is cancelled', async () => {
    const { snowdrop, conv } = await boot();
    focusComposer();
    expect(screen.queryByRole('button', { name: 'Cancel reply (Esc)' })).toBeNull();
    modUp();
    await settle();
    expect(screen.getByRole('button', { name: 'Cancel reply (Esc)' })).toBeTruthy();
    modDown();
    await settle();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    expect(screen.queryByRole('button', { name: 'Cancel reply (Esc)' })).toBeNull();
  });

  it('skips what R refuses: deleted and failed messages and system lines', async () => {
    const { snowdrop, conv } = await boot();
    const mine = addOwn(snowdrop, conv, 'did not go out', 500);
    const before = replyable(snowdrop, conv);
    const failed = mine.id;
    const [deleted, system] = [before.filter((id) => id !== failed).at(-1)!, before.at(-3)!];
    act(() => {
      const state = snowdrop.stores.messages.getState();
      state.update(conv, deleted, (m) => ({ ...m, deleted: true }));
      state.update(conv, failed, (m) => ({ ...m, status: 'failed' }));
      state.update(conv, system, (m) => ({ ...m, kind: 'system' }));
    });
    const ids = replyable(snowdrop, conv);
    expect(ids).not.toContain(deleted);
    expect(ids).not.toContain(failed);
    expect(ids).not.toContain(system);
    focusComposer();
    modUp();
    expect(replyOf(snowdrop, conv)).toBe(ids.at(-1));
    modUp();
    expect(replyOf(snowdrop, conv)).toBe(ids.at(-2));
    modDown();
    modDown();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
  });

  it('stays on the oldest message and loads older history', async () => {
    const { snowdrop, conv } = await boot();
    act(() => {
      snowdrop.stores.messages.getState().prependPage(conv, [], true);
    });
    const loadOlder = vi.spyOn(snowdrop.history, 'loadOlder').mockResolvedValue(undefined);
    const ids = replyable(snowdrop, conv);
    focusComposer();
    for (let i = 0; i < ids.length; i++) modUp();
    expect(replyOf(snowdrop, conv)).toBe(ids[0]);
    expect(loadOlder).not.toHaveBeenCalled();
    modUp();
    expect(replyOf(snowdrop, conv)).toBe(ids[0]);
    expect(loadOlder).toHaveBeenCalledWith(conv);
  });

  it('starts from the message list and moves focus to the composer', async () => {
    const { snowdrop, conv } = await boot();
    const row = document.querySelector<HTMLElement>('[data-snowdrop="message"][data-roving-item]')!;
    act(() => {
      row.focus();
    });
    expect(document.activeElement).toBe(row);
    modUp();
    expect(replyOf(snowdrop, conv)).toBe(replyable(snowdrop, conv).at(-1));
    expect(document.activeElement).toBe(composer());
  });

  it('does nothing in a chat that cannot be written to, like R', async () => {
    const { snowdrop, conv } = await boot();
    act(() => {
      snowdrop.stores.conversations.getState().upsert({
        ...snowdrop.stores.conversations.getState().byId[conv]!,
        left: true,
      });
    });
    // There is no composer to answer in; the keys on the message list are refused like R.
    const row = document.querySelector<HTMLElement>('[data-snowdrop="message"][data-roving-item]')!;
    act(() => {
      row.focus();
    });
    modUp();
    editUp();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    expect(editingOf(snowdrop)).toBeUndefined();
  });
});

describe('quick edit keys (Mod+Shift+↑ / Mod+Shift+↓)', () => {
  it('steps through your own editable messages and closes past the newest', async () => {
    const { snowdrop, conv } = await boot();
    addOwn(snowdrop, conv, 'first of mine', 3000);
    addOwn(snowdrop, conv, 'second of mine', 2000);
    addOwn(snowdrop, conv, 'third of mine', 1000);
    // One past the 24 hour window and one from someone else are never offered.
    addOwn(snowdrop, conv, 'ancient', 3 * 24 * 3_600_000);
    const ids = editable(snowdrop, conv);
    expect(ids.length).toBeGreaterThanOrEqual(3);
    const own = new Set(
      loaded(snowdrop, conv)
        .filter((m) => m.authorId === snowdrop.stores.session.getState().self!.id)
        .map((m) => m.id),
    );
    expect(ids.every((id) => own.has(id))).toBe(true);
    focusComposer();

    expect(editingOf(snowdrop)).toBeUndefined();
    expect(editUp()).toBe(true);
    expect(editingOf(snowdrop)).toBe(ids.at(-1));
    editUp();
    expect(editingOf(snowdrop)).toBe(ids.at(-2));
    editUp();
    expect(editingOf(snowdrop)).toBe(ids.at(-3));
    editDown();
    expect(editingOf(snowdrop)).toBe(ids.at(-2));
    editDown();
    expect(editingOf(snowdrop)).toBe(ids.at(-1));
    editDown();
    expect(editingOf(snowdrop)).toBeUndefined();
    // With nothing being edited, Mod+Shift+↓ does nothing.
    editDown();
    expect(editingOf(snowdrop)).toBeUndefined();
  });

  it('stays on the oldest editable message', async () => {
    const { snowdrop, conv } = await boot();
    addOwn(snowdrop, conv, 'one', 2000);
    addOwn(snowdrop, conv, 'two', 1000);
    const ids = editable(snowdrop, conv);
    focusComposer();
    for (let i = 0; i < ids.length + 2; i++) editUp();
    expect(editingOf(snowdrop)).toBe(ids[0]);
  });

  it('keeps what was typed when moving off an edit and when closing it', async () => {
    const { snowdrop, conv } = await boot();
    addOwn(snowdrop, conv, 'one', 2000);
    addOwn(snowdrop, conv, 'two', 1000);
    const ids = editable(snowdrop, conv);
    const [older, newer] = [ids.at(-2)!, ids.at(-1)!];
    focusComposer();
    editUp();
    expect(editingOf(snowdrop)).toBe(newer);
    act(() => {
      snowdrop.stores.ui.getState().setEditDraft('typed in the newer one');
    });
    editUp();
    expect(editingOf(snowdrop)).toBe(older);
    expect(snowdrop.stores.ui.getState().editing?.draft).toBeUndefined();
    // Back to the first: what was typed there is still there.
    editDown();
    expect(editingOf(snowdrop)).toBe(newer);
    expect(snowdrop.stores.ui.getState().editing?.draft).toBe('typed in the newer one');
    // Closing past the newest keeps it too: editing the message again brings it back.
    editDown();
    expect(editingOf(snowdrop)).toBeUndefined();
    editUp();
    expect(editingOf(snowdrop)).toBe(newer);
    expect(snowdrop.stores.ui.getState().editing?.draft).toBe('typed in the newer one');
  });

  it('works from inside the inline editor and sends focus to the composer when it closes', async () => {
    const { snowdrop, conv } = await boot();
    // Only a message whose row is on screen can be edited here: make it the only editable one.
    const row = document.querySelector<HTMLElement>('[data-snowdrop="message"][data-roving-item]')!;
    const chosen = row.getAttribute('data-message-id')!;
    const selfId = snowdrop.stores.session.getState().self!.id;
    act(() => {
      const state = snowdrop.stores.messages.getState();
      for (const m of loaded(snowdrop, conv))
        state.update(conv, m.id, (x) =>
          x.id === chosen
            ? { ...x, authorId: selfId, sentAt: Date.now() - 1000, status: 'sent' }
            : { ...x, status: 'failed' },
        );
    });
    expect(editable(snowdrop, conv)).toEqual([chosen]);
    focusComposer();
    editUp();
    await settle();
    expect(editingOf(snowdrop)).toBe(chosen);
    const editor = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Edit message' });
    expect(document.activeElement).toBe(editor);
    // In the editor the keys are understood: ↑ stays on the only one, ↓ closes the edit.
    editUp();
    expect(editingOf(snowdrop)).toBe(chosen);
    editDown();
    await settle();
    expect(editingOf(snowdrop)).toBeUndefined();
    expect(screen.queryByRole('textbox', { name: 'Edit message' })).toBeNull();
    expect(document.activeElement).toBe(composer());
  });

  it('leaves the composer alone: Mod+↑ is not "edit the last message"', async () => {
    const { snowdrop, conv } = await boot();
    addOwn(snowdrop, conv, 'mine', 1000);
    focusComposer();
    modUp();
    expect(editingOf(snowdrop)).toBeUndefined();
    expect(replyOf(snowdrop, conv)).toBeDefined();
  });
});

describe('where the quick keys work', () => {
  it('ignores the keys with Alt held, or the wrong Mod', async () => {
    const { snowdrop, conv } = await boot();
    addOwn(snowdrop, conv, 'mine', 1000);
    focusComposer();
    arrow('Up', { ctrlKey: true, altKey: true });
    arrow('Up', { ctrlKey: true, shiftKey: true, altKey: true });
    // Cmd is not Mod on this platform.
    arrow('Up', { metaKey: true });
    arrow('Up', { metaKey: true, shiftKey: true });
    // Shift+↑ alone is the field's own (selection).
    arrow('Up', { shiftKey: true });
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    expect(editingOf(snowdrop)).toBeUndefined();
  });

  it('does nothing while a dialog is open', async () => {
    const { snowdrop, conv } = await boot();
    focusComposer();
    fireEvent.keyDown(window, { key: 'k', code: 'KeyK', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Quick switcher' });
    expect(document.activeElement).toBe(input);
    modUp();
    editUp();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    expect(editingOf(snowdrop)).toBeUndefined();
  });

  it('does nothing while a menu or picker is open, or a voice message is being recorded', async () => {
    const { snowdrop, conv } = await boot();
    focusComposer();
    const menu = document.createElement('div');
    menu.setAttribute('role', 'menu');
    menu.setAttribute('data-state', 'open');
    document.body.append(menu);
    modUp();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    menu.remove();
    const recorder = document.createElement('div');
    recorder.setAttribute('data-owns-escape', 'always');
    document.body.append(recorder);
    modUp();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    recorder.remove();
    modUp();
    expect(replyOf(snowdrop, conv)).toBeDefined();
  });

  it('does nothing when focus is outside the chat (a sidebar row, a search field)', async () => {
    const { snowdrop, conv } = await boot();
    const row = document.querySelector<HTMLElement>(
      '[data-snowdrop="sidebar"] [data-roving-item][data-conversation-id]',
    )!;
    act(() => {
      row.focus();
    });
    expect(modUp()).toBe(false);
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    act(() => {
      document.body.focus();
    });
    modUp();
    expect(replyOf(snowdrop, conv)).toBeUndefined();
  });
});

describe('rebinding the quick keys', () => {
  it('follows Settings → Keybinds: a new key works, the old one is free again, and removing unbinds', async () => {
    const { snowdrop, conv } = await boot();
    const settings = snowdrop.stores.settings.getState();
    focusComposer();
    settings.setKeybind(CoreCommand.QuickReplyOlder, 'Alt+J');
    expect(modUp()).toBe(false);
    expect(replyOf(snowdrop, conv)).toBeUndefined();
    const j = new KeyboardEvent('keydown', {
      key: 'j',
      code: 'KeyJ',
      altKey: true,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      document.activeElement!.dispatchEvent(j);
    });
    expect(replyOf(snowdrop, conv)).toBe(replyable(snowdrop, conv).at(-1));
    // An empty override unbinds: Mod+↓ no longer cancels.
    settings.setKeybind(CoreCommand.QuickReplyNewer, '');
    modDown();
    expect(replyOf(snowdrop, conv)).toBeDefined();
  });

  it('lists the four keys in the commands with their default keys', async () => {
    const { snowdrop } = await boot();
    const byId = (id: string) => snowdrop.commands.get(id);
    expect(byId(CoreCommand.QuickReplyOlder)?.keybind).toBe('Mod+Up');
    expect(byId(CoreCommand.QuickReplyNewer)?.keybind).toBe('Mod+Down');
    expect(byId(CoreCommand.QuickEditOlder)?.keybind).toBe('Mod+Shift+Up');
    expect(byId(CoreCommand.QuickEditNewer)?.keybind).toBe('Mod+Shift+Down');
    for (const id of [
      CoreCommand.QuickReplyOlder,
      CoreCommand.QuickReplyNewer,
      CoreCommand.QuickEditOlder,
      CoreCommand.QuickEditNewer,
    ])
      expect(byId(id)?.hidden).not.toBe(true);
  });
});
