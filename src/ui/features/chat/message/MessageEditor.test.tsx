import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { OutgoingLinkPreview } from '@/core/backend';
import { directConversationId, messageId, type Message } from '@/core/domain';
import type { UiState } from '@/core/stores';
import { bootForward } from '@/test/forwardKit';
import { renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { setConversationFocusPolicy } from '@/ui/hooks';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { RowState } from '../list/rowState';
import { RowStateProvider } from './RowStateProvider';
import { MessageItem } from './MessageItem';

// Real timers (the link-preview debounce is 600 ms): short, generous margins around it.
const DEBOUNCE_MS = 600;
const wait = (ms: number) => act(() => new Promise<void>((resolve) => setTimeout(resolve, ms)));

const live: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of live.splice(0)) await s.dispose();
});

const URL_A = 'https://example.org/a';
const URL_B = 'https://example.net/b';

/** One message of ours in the demo group "crux", being edited in a row. */
async function editing(
  patch: Partial<Message> = {},
  fetchPreview?: (url: string) => Promise<OutgoingLinkPreview | undefined>,
) {
  const kit = await bootForward();
  live.push(kit.snowdrop);
  const { snowdrop, conversationId } = kit;
  const self = snowdrop.stores.session.getState().self!.id;
  snowdrop.stores.settings.getState().update('behaviour', { linkPreviews: true });
  if (fetchPreview)
    (snowdrop as { linkPreviewFetch: typeof fetchPreview }).linkPreviewFetch = fetchPreview;
  act(() => {
    snowdrop.stores.messages.getState().update(conversationId, kit.message.id, (m) => ({
      ...m,
      authorId: self,
      status: 'read',
      sentAt: Date.now() - 60_000,
      ...patch,
    }));
    snowdrop.stores.ui.getState().setEditing({ conversationId, messageId: kit.message.id });
  });
  const edit = vi.spyOn(snowdrop.send, 'edit').mockResolvedValue(true);
  const chat = new ChatController();
  const mount = () =>
    renderWithSnowdrop(
      snowdrop,
      <ChatControllerProvider value={chat}>
        <RowStateProvider value={new RowState()}>
          <div data-snowdrop="message-log">
            <MessageItem conversationId={conversationId} id={kit.message.id} continuation={false} />
          </div>
        </RowStateProvider>
      </ChatControllerProvider>,
    );
  const view = mount();
  await settle(snowdrop);
  const field = () => screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Edit message' });
  const type = (value: string) => {
    fireEvent.change(field(), { target: { value } });
    field().setSelectionRange(value.length, value.length);
    fireEvent.select(field());
  };
  const save = () => {
    fireEvent.keyDown(field(), { key: 'Enter' });
  };
  return { snowdrop, kit, edit, view, mount, field, type, save, chat };
}

describe('<MessageEditor />', () => {
  it('sends the edit without leading and trailing blanks and empty lines', async () => {
    const { edit, type, save } = await editing({ body: 'hello' });
    type('\n  hello there \n\n');
    save();
    await vi.waitFor(() => {
      expect(edit).toHaveBeenCalled();
    });
    expect(edit.mock.calls[0]?.[2]).toBe('hello there');
  });

  it('closes without sending when only blanks were added', async () => {
    const { edit, type, save } = await editing({ body: 'hello' });
    type('hello \n');
    save();
    await vi.waitFor(() => {
      expect(screen.queryByRole('textbox', { name: 'Edit message' })).toBeNull();
    });
    expect(edit).not.toHaveBeenCalled();
  });

  it('compares with the message as it is now: another device edited it meanwhile', async () => {
    const { snowdrop, kit, edit, type, save } = await editing({ body: 'hello' });
    // Text equal to what the editor opened with, typed in (so it is a draft of its own).
    type('hello ');
    act(() => {
      snowdrop.stores.messages
        .getState()
        .update(kit.conversationId, kit.message.id, (m) => ({ ...m, body: 'changed elsewhere' }));
    });
    save();
    await vi.waitFor(() => {
      expect(edit).toHaveBeenCalled();
    });
    expect(edit.mock.calls[0]?.[2]).toBe('hello');
  });

  it('closes without sending when the text equals the message as it is now', async () => {
    const { snowdrop, kit, edit, type, save } = await editing({ body: 'hello' });
    type('changed elsewhere');
    act(() => {
      snowdrop.stores.messages
        .getState()
        .update(kit.conversationId, kit.message.id, (m) => ({ ...m, body: 'changed elsewhere' }));
    });
    save();
    await vi.waitFor(() => {
      expect(screen.queryByRole('textbox', { name: 'Edit message' })).toBeNull();
    });
    expect(edit).not.toHaveBeenCalled();
  });

  describe('when another message is edited before the save is answered', () => {
    async function savingWhile(leave: (ui: UiState, chat: Message['conversationId']) => void) {
      const all = await editing({ body: 'hello' });
      const { snowdrop, kit, edit, type, save } = all;
      let answer!: (saved: boolean) => void;
      edit.mockReturnValue(
        new Promise((resolve) => {
          answer = resolve;
        }),
      );
      type('hello there');
      save();
      const ui = snowdrop.stores.ui.getState;
      act(() => {
        leave(ui(), kit.conversationId);
      });
      return {
        ui,
        chat: kit.conversationId,
        answer: (saved: boolean) =>
          act(async () => {
            answer(saved);
            await Promise.resolve();
          }),
        again: () => {
          act(() => {
            ui().setEditing({ conversationId: kit.conversationId, messageId: kit.message.id });
          });
        },
      };
    }

    const other = messageId('someone', 5);
    const savingWhileAnotherOpens = () =>
      savingWhile((ui, conversationId) => {
        ui.setEditing({ conversationId, messageId: other });
      });

    it('leaves that one open, and forgets the text that was saved', async () => {
      const { ui, answer, again } = await savingWhileAnotherOpens();
      await answer(true);
      expect(ui().editing?.messageId).toBe(other);
      again();
      expect(ui().editing?.draft).toBeUndefined();
    });

    it('says when it could not be saved, and keeps the text', async () => {
      const { ui, answer, again } = await savingWhileAnotherOpens();
      await answer(false);
      expect(ui().editing?.messageId).toBe(other);
      expect(ui().toasts.at(-1)?.message).toBe(
        "Couldn't save the edit. Edit the message again: your text is still there.",
      );
      again();
      expect(ui().editing?.draft).toBe('hello there');
    });

    it('forgets the text that was saved when the chat was left meanwhile', async () => {
      const { ui, chat, answer } = await savingWhile((ui) => {
        ui.selectConversation(directConversationId('ana'));
      });
      await answer(true);
      act(() => {
        ui().selectConversation(chat);
      });
      expect(ui().editing).toBeNull();
    });

    it('promises no text once the edit was cancelled', async () => {
      const { ui, answer } = await savingWhile((ui) => {
        ui.setEditing(null);
      });
      await answer(false);
      expect(ui().toasts.at(-1)?.message).toBe("Couldn't save the edit.");
    });
  });

  describe('where focus goes when the edit ends', () => {
    const withComposer = (chat: ChatController, conversationId: Message['conversationId']) => {
      const focus = vi.fn();
      chat.registerComposer({
        conversationId,
        addFiles: () => undefined,
        focus,
        startVoiceNote: () => undefined,
      });
      return focus;
    };

    it('is the composer after a save and after a cancel', async () => {
      const { kit, chat, field, type, save } = await editing({ body: 'hello' });
      const focus = withComposer(chat, kit.conversationId);
      fireEvent.keyDown(field(), { key: 'Escape' });
      expect(focus).toHaveBeenCalledTimes(1);
      act(() => {
        kit.snowdrop.stores.ui.getState().setEditing({
          conversationId: kit.conversationId,
          messageId: kit.message.id,
        });
      });
      type('hello again');
      save();
      await vi.waitFor(() => {
        expect(focus).toHaveBeenCalledTimes(2);
      });
    });

    it('is the message list, not the composer, with Vim navigation on (M11)', async () => {
      const unset = setConversationFocusPolicy(() => true);
      try {
        const { kit, chat, field } = await editing({ body: 'hello' });
        const focus = withComposer(chat, kit.conversationId);
        fireEvent.keyDown(field(), { key: 'Escape' });
        expect(focus).not.toHaveBeenCalled();
        expect(document.activeElement).toBe(
          document.querySelector(`[data-message-id="${kit.message.id}"]`),
        );
      } finally {
        unset();
      }
    });
  });

  it('takes focus each time the same message is edited again', async () => {
    const { snowdrop, kit, field } = await editing({ body: 'hello' });
    const target = { conversationId: kit.conversationId, messageId: kit.message.id };
    expect(document.activeElement).toBe(field());
    act(() => {
      snowdrop.stores.ui.getState().setEditing(null);
    });
    expect(screen.queryByRole('textbox', { name: 'Edit message' })).toBeNull();
    act(() => {
      snowdrop.stores.ui.getState().setEditing(target);
    });
    await settle(snowdrop);
    expect(document.activeElement).toBe(field());
  });

  it('keeps a mention picked while editing when the row is virtualised away and back', async () => {
    const { snowdrop, edit, mount, field, type, save } = await editing({ body: 'hello' });
    type('hello @');
    const list = await screen.findByRole('listbox');
    expect(within(list).getAllByRole('option').length).toBeGreaterThan(0);
    fireEvent.keyDown(field(), { key: 'Tab' });
    const withMention = field().value;
    expect(withMention).toMatch(/^hello @\S.* $/u);

    // The list drops the row far from the viewport, then brings it back.
    cleanup();
    mount();
    await settle(snowdrop);
    expect(field().value).toBe(withMention);
    type(`${withMention}there`);
    save();
    expect(edit).toHaveBeenCalledTimes(1);
    // Sent as a real mention, not as plain "@Name" text.
    expect(edit.mock.calls[0]?.[3]).toHaveLength(1);
  });

  it('keeps a picked mention through a delete that is undone while editing', async () => {
    const { edit, field, type, save } = await editing({ body: 'hello' });
    type('hello @');
    await screen.findByRole('listbox');
    fireEvent.keyDown(field(), { key: 'Tab' });
    const withMention = field().value;
    const label = withMention.slice(6).trim();
    const replace = (start: number, end: number, insert: string, inputType = 'insertText') => {
      field().setSelectionRange(start, end);
      fireEvent(
        field(),
        new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType }),
      );
      const value = field().value.slice(0, start) + insert + field().value.slice(end);
      fireEvent.change(field(), { target: { value } });
    };
    replace(6, 6 + label.length, '');
    replace(6, 6, label, 'historyUndo');
    expect(field().value).toBe(withMention);
    type(`${withMention}there`);
    save();
    expect(edit).toHaveBeenCalledTimes(1);
    expect(edit.mock.calls[0]?.[3]).toHaveLength(1);
  });

  it('opens suggestions only from typing in the focused field', async () => {
    const { snowdrop, mount, field, type } = await editing({ body: 'hi @' });
    // The text it starts with ends in a trigger, but nothing has been typed.
    await settle(snowdrop);
    expect(screen.queryByRole('listbox')).toBeNull();
    type('hi @');
    expect(await screen.findByRole('listbox')).toBeTruthy();
    act(() => {
      field().blur();
    });
    expect(screen.queryByRole('listbox')).toBeNull();
    cleanup();
    mount();
    await settle(snowdrop);
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  describe('a save that cannot go through', () => {
    it('keeps the editor and the text open, and says why, when the edit is refused', async () => {
      const { edit, field, type, save } = await editing({ body: 'hello' });
      edit.mockResolvedValue(false);
      type('hello, rewritten');
      save();
      expect((await screen.findByRole('alert')).textContent).toMatch(/Couldn't save the edit/u);
      expect(field().value).toBe('hello, rewritten');
      // Trying again is possible, and a success closes the editor.
      edit.mockResolvedValue(true);
      save();
      await vi.waitFor(() => {
        expect(screen.queryByRole('textbox', { name: 'Edit message' })).toBeNull();
      });
    });

    it('does the same when the edit throws', async () => {
      const { edit, field, type, save } = await editing({ body: 'hello' });
      edit.mockRejectedValue(new Error('boom'));
      type('hello again');
      save();
      expect((await screen.findByRole('alert')).textContent).toMatch(/Couldn't save the edit/u);
      expect(field().value).toBe('hello again');
    });

    it('says the window closed, without sending, when it did while the editor was open', async () => {
      const { snowdrop, kit, edit, field, type, save } = await editing({ body: 'hello' });
      type('hello, much later');
      act(() => {
        snowdrop.stores.messages.getState().update(kit.conversationId, kit.message.id, (m) => ({
          ...m,
          sentAt: Date.now() - 2 * 24 * 3_600_000,
        }));
      });
      save();
      expect((await screen.findByRole('alert')).textContent).toBe(
        'Messages can only be edited for 24 hours.',
      );
      expect(edit).not.toHaveBeenCalled();
      expect(field().value).toBe('hello, much later');
    });
  });

  describe('link preview', () => {
    const preview = { url: URL_A, title: 'A page', description: 'About it' };
    const withPreview = { body: `read ${URL_A} please`, previews: [preview] };

    it('shows the message’s own card and lets the service send it again with the edit', async () => {
      const { edit, type, save } = await editing(withPreview);
      expect(screen.getByText('A page')).toBeTruthy();
      type(`read ${URL_A} now`);
      save();
      // Left out (undefined): the original's own preview goes again.
      expect(edit.mock.calls[0]?.slice(4)).toEqual([undefined]);
    });

    it('drops it when the link is removed from the text', async () => {
      const { edit, type, save } = await editing(withPreview);
      type('no link any more');
      expect(screen.queryByText('A page')).toBeNull();
      save();
      expect(edit.mock.calls[0]?.[4]).toBeNull();
    });

    it('drops it when the card is removed', async () => {
      const { edit, type, save } = await editing(withPreview);
      fireEvent.click(screen.getByRole('button', { name: 'Remove link preview' }));
      expect(screen.queryByText('A page')).toBeNull();
      type(`read ${URL_A} now`);
      save();
      expect(edit.mock.calls[0]?.[4]).toBeNull();
    });

    it('fetches a preview for a link the edit points to, and sends that', async () => {
      const fetched = { url: URL_B, title: 'Another page' };
      const fetchPreview = vi.fn().mockResolvedValue(fetched);
      const { edit, type, save } = await editing(withPreview, fetchPreview);
      type(`read ${URL_B} instead`);
      // Not the old card, and not yet the new one.
      expect(screen.queryByText('A page')).toBeNull();
      await wait(DEBOUNCE_MS + 200);
      expect(fetchPreview).toHaveBeenCalledWith(URL_B, expect.any(AbortSignal));
      expect(await screen.findByText('Another page')).toBeTruthy();
      save();
      expect(edit.mock.calls[0]?.[4]).toMatchObject(fetched);
    });

    it('sends none for a new link whose preview has not arrived', async () => {
      const fetchPreview = vi.fn().mockReturnValue(new Promise(() => undefined));
      const { edit, type, save } = await editing(withPreview, fetchPreview);
      type(`read ${URL_B} instead`);
      save();
      expect(edit.mock.calls[0]?.[4]).toBeNull();
    });

    it('keeps a removed card removed when the row is virtualised away and back', async () => {
      const { snowdrop, edit, mount, type, save } = await editing(withPreview);
      fireEvent.click(screen.getByRole('button', { name: 'Remove link preview' }));
      cleanup();
      mount();
      await settle(snowdrop);
      expect(screen.queryByText('A page')).toBeNull();
      type(`read ${URL_A} now`);
      save();
      expect(edit.mock.calls[0]?.[4]).toBeNull();
    });

    it('fetches and shows nothing for a message with files', async () => {
      const fetchPreview = vi.fn().mockResolvedValue({ url: URL_B, title: 'Another page' });
      const { type } = await editing(
        {
          body: 'caption',
          attachments: [{ id: 'a', contentType: 'image/png', fileName: 'x.png' }],
        },
        fetchPreview,
      );
      type(`caption ${URL_B}`);
      await wait(DEBOUNCE_MS + 200);
      expect(fetchPreview).not.toHaveBeenCalled();
      expect(screen.queryByText('Another page')).toBeNull();
      expect(screen.queryByText('Fetching a preview…')).toBeNull();
    });

    it('has no axe violations with the card showing', async () => {
      const { field } = await editing(withPreview);
      expect(screen.getByText('A page')).toBeTruthy();
      // The editor itself (the row's status mark is outside what changed).
      const editor = field().parentElement!;
      expect((await axe(editor, { rules: { region: { enabled: false } } })).violations).toEqual([]);
    });
  });
});
