import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { MockBackend } from '@/core/backend/mock';
import {
  applyDelete,
  messageId,
  type ConversationId,
  type Message,
  type MessageId,
} from '@/core/domain';
import { messagesSelectors } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { quoteOf } from '../composer/useComposer';
import { RowState } from '../list/rowState';
import { RowStateProvider } from './RowStateProvider';
import { MessageItem } from './MessageItem';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

async function withOwnMessage(options: { fail?: boolean } = {}) {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id);
    await snowdrop.history.open(conv.id);
  });
  // snowdrop.backend is a lazy-loading proxy; the concrete adapter is backendReady.
  const backend = await snowdrop.backendReady;
  if (options.fail && backend instanceof MockBackend) backend.failNext();
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
  await act(async () => {
    await snowdrop.send.send({
      conversationId: conv.id,
      text: 'from the keyboard',
      mentionIds: [],
      attachments: [],
    });
  });
  const selfId = snowdrop.stores.session.getState().self!.id;
  const own = messagesSelectors
    .list(conv.id)(snowdrop.stores.messages.getState())
    .findLast((m) => m.authorId === selfId)!;
  const chat = new ChatController();
  const rows = new RowState();
  renderWithSnowdrop(
    snowdrop,
    <ChatControllerProvider value={chat}>
      <RowStateProvider value={rows}>
        <div data-snowdrop="message-log">
          <MessageItem conversationId={conv.id} id={own.id} continuation={false} />
        </div>
      </RowStateProvider>
    </ChatControllerProvider>,
  );
  const row = screen.getByRole('article');
  return { snowdrop, conv: conv.id, own, row, chat, rows };
}

const current = (snowdrop: Snowdrop, conv: ConversationId, id: MessageId) =>
  messagesSelectors.message(conv, id)(snowdrop.stores.messages.getState());

describe('<MessageItem /> keyboard', () => {
  it('is an article labelled by author and time, described by its body', async () => {
    const { row } = await withOwnMessage();
    const label = document.getElementById(row.getAttribute('aria-labelledby')!);
    expect(label?.textContent).toMatch(/^Juniper Hale, \d{2}:\d{2}$/u);
    expect(document.getElementById(row.getAttribute('aria-describedby')!)?.textContent).toBe(
      'from the keyboard',
    );
    expect(row.getAttribute('aria-keyshortcuts')).toContain('R');
  });

  it('keeps inner controls out of the tab order until the row is entered', async () => {
    const { row } = await withOwnMessage();
    const inner = within(row).getAllByRole('button');
    expect(inner.length).toBeGreaterThan(0);
    expect(inner.every((b) => b.getAttribute('tabindex') === '-1')).toBe(true);
  });

  it('R replies, E edits', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'r' });
    expect(snowdrop.stores.ui.getState().replyTo[conv]).toBe(own.id);
    fireEvent.keyDown(row, { key: 'e' });
    expect(snowdrop.stores.ui.getState().editing).toMatchObject({ messageId: own.id });
  });

  it('+ opens the reaction picker', async () => {
    const { row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: '+' });
    await settle();
    expect(screen.getByRole('dialog', { name: 'Emoji picker' })).toBeTruthy();
  });

  it('a row only selected from the keyboard shows no hover bar; Enter brings it, Esc takes it away', async () => {
    const { row } = await withOwnMessage();
    const frame = () =>
      act(async () => {
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      });
    row.focus();
    await frame();
    expect(within(row).queryByRole('button', { name: 'Add reaction' })).toBeNull();
    fireEvent.keyDown(row, { key: 'Enter' });
    await frame();
    expect(within(row).getByRole('button', { name: 'Add reaction' })).toBeTruthy();
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await frame();
    expect(document.activeElement).toBe(row);
    expect(within(row).queryByRole('button', { name: 'Add reaction' })).toBeNull();
  });

  it('Esc closes a picker opened with + onto the message; one opened from the bar button returns to that button', async () => {
    const { row } = await withOwnMessage();
    const settled = () =>
      act(async () => {
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      });
    row.focus();
    fireEvent.keyDown(row, { key: '+' });
    await settle();
    await screen.findByRole('dialog', { name: 'Emoji picker' });
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await settled();
    expect(screen.queryByRole('dialog', { name: 'Emoji picker' })).toBeNull();
    expect(document.activeElement).toBe(row);

    // Back on the row only selected: the bar comes with the pointer.
    fireEvent.pointerEnter(row, { pointerType: 'mouse' });
    const button = within(row).getByRole('button', { name: 'Add reaction' });
    fireEvent.click(button);
    await screen.findByRole('dialog', { name: 'Emoji picker' });
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
    await settled();
    expect(screen.queryByRole('dialog', { name: 'Emoji picker' })).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it('keeps focus on the row when the message is deleted for everyone while it is stepped into', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    const frame = () =>
      act(async () => {
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      });
    const remoteDelete = () => {
      act(() => {
        snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
      });
    };
    row.focus();
    fireEvent.keyDown(row, { key: 'Enter' });
    await frame();
    expect(row.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBe(row);
    remoteDelete();
    await frame();
    expect(document.activeElement).toBe(row);
  });

  it('leaves focus alone when the message is deleted after the reader clicked away from its row', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    const frame = () =>
      act(async () => {
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      });
    row.focus();
    fireEvent.keyDown(row, { key: 'Enter' });
    await frame();
    expect(document.activeElement).not.toBe(row);
    // A click on the page background: the pointer goes down outside, focus falls to the body.
    fireEvent.pointerDown(document.body);
    act(() => {
      (document.activeElement as HTMLElement).blur();
    });
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
    });
    await frame();
    expect(document.activeElement).not.toBe(row);
  });

  it('keeps focus on the row when the message is deleted while a picker opened from its bar is up', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    const frame = () =>
      act(async () => {
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      });
    row.focus();
    fireEvent.keyDown(row, { key: 'Enter' });
    await frame();
    fireEvent.click(within(row).getByRole('button', { name: 'Add reaction' }));
    await screen.findByRole('dialog', { name: 'Emoji picker' });
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
    });
    await frame();
    expect(screen.queryByRole('dialog', { name: 'Emoji picker' })).toBeNull();
    expect(document.activeElement).toBe(row);
  });

  it('Delete asks first, with the destructive button focused so Enter confirms', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete' });
    await settle();
    const dialog = screen.getByRole('alertdialog', { name: 'Delete for everyone' });
    const confirm = within(dialog).getByRole('button', { name: 'Delete for everyone' });
    expect(document.activeElement).toBe(confirm);
    fireEvent.click(confirm);
    await settle(snowdrop);
    expect(current(snowdrop, conv, own.id)?.deleted).toBe(true);
    expect(screen.getByText('You deleted this message.')).toBeTruthy();
  });

  it('closes the delete confirmation when the message is deleted for everyone meanwhile', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    const remoteDelete = async () => {
      act(() => {
        snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
      });
      await settle();
    };
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete' });
    await settle();
    expect(screen.getByRole('alertdialog', { name: 'Delete for everyone' })).toBeTruthy();
    await remoteDelete();
    expect(screen.queryByRole('alertdialog', { name: 'Delete for everyone' })).toBeNull();
  });

  it("offers Message details on someone else's message too, and it says who it is from", async () => {
    const { snowdrop, conv } = await withOwnMessage();
    cleanup();
    const selfId = snowdrop.stores.session.getState().self!.id;
    const theirs = messagesSelectors
      .list(conv)(snowdrop.stores.messages.getState())
      .findLast((m) => m.authorId !== selfId && m.kind === 'normal' && !m.deleted)!;
    const author = snowdrop.stores.contacts.getState().byId[theirs.authorId]!.name;
    renderWithSnowdrop(
      snowdrop,
      <ChatControllerProvider value={new ChatController()}>
        <RowStateProvider value={new RowState()}>
          <div data-snowdrop="message-log">
            <MessageItem conversationId={conv} id={theirs.id} continuation={false} />
          </div>
        </RowStateProvider>
      </ChatControllerProvider>,
    );
    fireEvent.contextMenu(screen.getByRole('article'));
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Message details' }));
    const dialog = await screen.findByRole('dialog', { name: 'Message details' });
    expect(within(dialog).getByText('From')).toBeTruthy();
    expect(within(dialog).getByText(author)).toBeTruthy();
    expect(within(dialog).getByText('Received')).toBeTruthy();
  });

  it('closes Message details when the message is deleted for everyone meanwhile', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Message details' }));
    await screen.findByRole('dialog', { name: 'Message details' });
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
    });
    await settle();
    expect(screen.queryByRole('dialog', { name: 'Message details' })).toBeNull();
  });

  it('Ctrl+Shift+Delete on a focused row deletes without asking, though no hover bar is listening for the keys', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    expect(screen.queryByRole('button', { name: 'Delete for everyone' })).toBeNull();
    fireEvent.keyDown(row, { key: 'Delete', ctrlKey: true, shiftKey: true });
    await settle(snowdrop);
    expect(screen.queryByRole('alertdialog', { name: 'Delete for everyone' })).toBeNull();
    expect(current(snowdrop, conv, own.id)?.deleted).toBe(true);
  });

  it('Cmd+Shift+Delete deletes without asking too', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete', metaKey: true, shiftKey: true });
    await settle(snowdrop);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(current(snowdrop, conv, own.id)?.deleted).toBe(true);
  });

  it('Shift+Delete alone asks first, and deletes nothing until confirmed', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete', shiftKey: true });
    await settle(snowdrop);
    expect(screen.getByRole('alertdialog', { name: 'Delete for everyone' })).toBeTruthy();
    expect(current(snowdrop, conv, own.id)?.deleted).not.toBe(true);
  });

  it('Ctrl+Delete and Alt+Ctrl+Shift+Delete do nothing', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete', ctrlKey: true });
    fireEvent.keyDown(row, { key: 'Delete', ctrlKey: true, shiftKey: true, altKey: true });
    await settle(snowdrop);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(current(snowdrop, conv, own.id)?.deleted).not.toBe(true);
  });

  it("Backspace no longer deletes, and is still the row's: it is consumed, never typed", async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    row.focus();
    const left = fireEvent.keyDown(row, { key: 'Backspace' });
    fireEvent.keyDown(row, { key: 'Backspace', shiftKey: true });
    await settle(snowdrop);
    expect(left).toBe(false);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(current(snowdrop, conv, own.id)?.deleted).not.toBe(true);
  });

  it("lists Delete and Control+Shift+Delete, not Backspace, as the row's shortcuts", async () => {
    const { row } = await withOwnMessage();
    const shortcuts = row.getAttribute('aria-keyshortcuts') ?? '';
    expect(shortcuts).toContain('Delete');
    expect(shortcuts).toContain('Control+Shift+Delete');
    expect(shortcuts).not.toContain('Backspace');
  });

  it('the delete question tells you Ctrl+Shift skips it, not Shift', async () => {
    const { row } = await withOwnMessage();
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete' });
    await settle();
    const dialog = screen.getByRole('alertdialog', { name: 'Delete for everyone' });
    const keys = [...dialog.querySelectorAll('kbd')].map((k) => k.textContent);
    expect(keys).toEqual(['Ctrl', 'Shift']);
    expect(dialog.textContent).toMatch(/while deleting to skip this/iu);
  });
});

describe('<MessageItem /> hover bar quick delete', () => {
  const press = (init: KeyboardEventInit) => {
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', init));
    });
  };
  const release = () => {
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Control' }));
    });
  };

  it('shows the trash button only while Ctrl+Shift is held, never for Shift alone', async () => {
    const { row } = await withOwnMessage();
    fireEvent.pointerEnter(row, { pointerType: 'mouse' });
    const more = () => within(row).queryByRole('button', { name: /^More/u });
    expect(more()).toBeTruthy();
    press({ key: 'Shift', shiftKey: true });
    expect(more()).toBeTruthy();
    expect(within(row).queryByRole('button', { name: 'Delete for everyone' })).toBeNull();
    press({ key: 'Control', ctrlKey: true, shiftKey: true });
    expect(within(row).getByRole('button', { name: 'Delete for everyone' })).toBeTruthy();
    expect(more()).toBeNull();
    release();
    expect(more()).toBeTruthy();
  });

  it('the trash button deletes at once', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    fireEvent.pointerEnter(row, { pointerType: 'mouse' });
    press({ key: 'Control', ctrlKey: true, shiftKey: true });
    fireEvent.click(within(row).getByRole('button', { name: 'Delete for everyone' }));
    await settle(snowdrop);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(current(snowdrop, conv, own.id)?.deleted).toBe(true);
    release();
  });
});

describe('<MessageItem /> pin and unpin', () => {
  const pinned = (snowdrop: Snowdrop, conv: ConversationId, id: MessageId) =>
    current(snowdrop, conv, id)?.pinned === true;

  it('the menu asks first, shows the message, and pins only on confirm', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Pin message' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Pin message' });
    expect(within(dialog).getByText('from the keyboard')).toBeTruthy();
    expect(dialog.textContent).toMatch(/everyone in the chat will see/iu);
    const confirm = within(dialog).getByRole('button', { name: 'Pin' });
    expect(document.activeElement).toBe(confirm);
    await settle(snowdrop);
    expect(pinned(snowdrop, conv, own.id)).toBe(false);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await settle(snowdrop);
    expect(screen.queryByRole('alertdialog', { name: 'Pin message' })).toBeNull();
    expect(pinned(snowdrop, conv, own.id)).toBe(false);
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Pin message' }));
    fireEvent.click(
      within(await screen.findByRole('alertdialog', { name: 'Pin message' })).getByRole('button', {
        name: 'Pin',
      }),
    );
    await settle(snowdrop);
    expect(pinned(snowdrop, conv, own.id)).toBe(true);
  });

  it('unpinning asks first too', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => ({ ...m, pinned: true }));
    });
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Unpin message' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Unpin message' });
    expect(pinned(snowdrop, conv, own.id)).toBe(true);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Unpin' }));
    await settle(snowdrop);
    expect(pinned(snowdrop, conv, own.id)).toBe(false);
  });

  it("the row action behind the pin command and Vim's p asks first", async () => {
    const { snowdrop, conv, own, rows } = await withOwnMessage();
    act(() => {
      expect(rows.runAction(own.id, 'pin')).toBe(true);
    });
    await settle(snowdrop);
    expect(screen.getByRole('alertdialog', { name: 'Pin message' })).toBeTruthy();
    expect(pinned(snowdrop, conv, own.id)).toBe(false);
  });

  it('closes the question when the message is deleted for everyone meanwhile', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Pin message' }));
    await screen.findByRole('alertdialog', { name: 'Pin message' });
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => applyDelete(m));
    });
    await settle();
    expect(screen.queryByRole('alertdialog', { name: 'Pin message' })).toBeNull();
  });

  it('closes the question when the message was pinned elsewhere meanwhile, and does not come back', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage();
    fireEvent.contextMenu(row);
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Pin message' }));
    await screen.findByRole('alertdialog', { name: 'Pin message' });
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => ({ ...m, pinned: true }));
    });
    await settle();
    expect(screen.queryByRole('alertdialog', { name: 'Pin message' })).toBeNull();
    act(() => {
      snowdrop.stores.messages.getState().update(conv, own.id, (m) => ({ ...m, pinned: false }));
    });
    await settle();
    expect(screen.queryByRole('alertdialog', { name: 'Pin message' })).toBeNull();
  });
});

describe('<MessageItem /> failed send', () => {
  it('offers Retry and Delete', async () => {
    const { snowdrop, conv, own, row } = await withOwnMessage({ fail: true });
    expect(own.status).toBe('failed');
    expect(within(row).getByText('Failed to send')).toBeTruthy();
    const retry = vi.spyOn(snowdrop.send, 'retry').mockResolvedValue();
    fireEvent.click(within(row).getByRole('button', { name: 'Retry' }));
    expect(retry).toHaveBeenCalledWith(conv, own.nonce);
    const discard = vi.spyOn(snowdrop.send, 'discard').mockResolvedValue();
    fireEvent.click(within(row).getByRole('button', { name: 'Delete' }));
    expect(discard).toHaveBeenCalledWith(conv, own.nonce);
  });

  it('shows no status mark for a failed send', async () => {
    const { row } = await withOwnMessage({ fail: true });
    expect(within(row).queryByLabelText('Sent')).toBeNull();
    expect(within(row).queryByLabelText('Delivered')).toBeNull();
    expect(within(row).queryByLabelText('Read')).toBeNull();
  });
});

describe('<MessageItem /> status mark', () => {
  it('shows an accessible mark after the timestamp, reflecting the message status', async () => {
    const { own, row } = await withOwnMessage();
    expect(own.status).toBe('sent');
    const mark = within(row).getByLabelText('Sent');
    expect(mark.getAttribute('data-snowdrop')).toBe('message-status');
    expect(mark.getAttribute('data-status')).toBe('sent');
  });

  it('is hidden when Settings → Privacy → "Show read receipts" is off', async () => {
    const { snowdrop, row } = await withOwnMessage();
    act(() => {
      snowdrop.stores.settings.getState().update('behaviour', { showReadReceipts: false });
    });
    expect(within(row).queryByLabelText('Sent')).toBeNull();
  });
});

describe('<MessageItem /> custom emoji delivery', () => {
  it('renders a received message’s own delivered custom emoji inline, from that message alone', async () => {
    const snowdrop = await bootSnowdrop();
    snowdrops.push(snowdrop);
    const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.title === 'Orchard · Engineering',
    )!;
    await act(async () => {
      snowdrop.stores.ui.getState().selectConversation(conv.id);
      await snowdrop.history.open(conv.id);
    });
    const backend = await snowdrop.backendReady;
    const sender = conv.memberIds.find((id) => id !== snowdrop.stores.session.getState().self!.id)!;
    const sentAt = Date.now();
    const received: Message = {
      id: messageId(sender, sentAt),
      conversationId: conv.id,
      authorId: sender,
      sentAt,
      receivedAt: sentAt,
      body: 'nice :party:',
      ranges: [],
      attachments: [],
      customEmoji: [
        {
          name: 'party',
          // A `url` already set resolves synchronously through useAttachmentUrl,
          // same as any other attachment that doesn't need lazy download.
          attachment: {
            id: 'emoji-1',
            contentType: 'image/png',
            url: 'data:image/png;base64,aGk=',
          },
        },
      ],
      reactions: [],
      status: 'delivered',
      kind: 'normal',
    };
    act(() => {
      (backend as MockBackend).deliver(received);
    });
    await settle(snowdrop);
    const chat = new ChatController();
    renderWithSnowdrop(
      snowdrop,
      <ChatControllerProvider value={chat}>
        <div data-snowdrop="message-log">
          <MessageItem conversationId={conv.id} id={received.id} continuation={false} />
        </div>
      </ChatControllerProvider>,
    );
    await settle(snowdrop);
    const img = screen.getByAltText(':party:');
    expect(img.getAttribute('src')).toBe('data:image/png;base64,aGk=');
    // The plain `:party:` text is gone, replaced entirely by the image.
    expect(screen.queryByText(':party:')).toBeNull();
  });

  it('renders :name: as plain text while a received custom emoji is still resolving', async () => {
    const snowdrop = await bootSnowdrop();
    snowdrops.push(snowdrop);
    const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.title === 'Orchard · Engineering',
    )!;
    await act(async () => {
      snowdrop.stores.ui.getState().selectConversation(conv.id);
      await snowdrop.history.open(conv.id);
    });
    const backend = await snowdrop.backendReady;
    const sender = conv.memberIds.find((id) => id !== snowdrop.stores.session.getState().self!.id)!;
    const sentAt = Date.now();
    const received: Message = {
      id: messageId(sender, sentAt),
      conversationId: conv.id,
      authorId: sender,
      sentAt,
      receivedAt: sentAt,
      body: 'nice :party:',
      ranges: [],
      attachments: [],
      customEmoji: [
        // No `url`, and the mock omits resolveAttachmentUrl: never resolves.
        { name: 'party', attachment: { id: 'emoji-1', contentType: 'image/png' } },
      ],
      reactions: [],
      status: 'delivered',
      kind: 'normal',
    };
    act(() => {
      (backend as MockBackend).deliver(received);
    });
    await settle(snowdrop);
    const chat = new ChatController();
    renderWithSnowdrop(
      snowdrop,
      <ChatControllerProvider value={chat}>
        <div data-snowdrop="message-log">
          <MessageItem conversationId={conv.id} id={received.id} continuation={false} />
        </div>
      </ChatControllerProvider>,
    );
    await settle(snowdrop);
    expect(screen.queryByAltText(':party:')).toBeNull();
    expect(screen.getByText((text) => text.includes(':party:'))).toBeTruthy();
  });
});

describe('quoteOf', () => {
  it('copies the quoted message’s attachment types (Signal shows them natively)', () => {
    const m = {
      authorId: 'a',
      sentAt: 5,
      body: '',
      ranges: [],
      attachments: [
        {
          id: '1',
          contentType: 'image/png',
          fileName: 'p.png',
          url: 'blob:x',
          width: 1,
          height: 1,
        },
        { id: '2', contentType: 'application/pdf' },
      ],
    } as unknown as Message;
    expect(quoteOf(m)).toEqual({
      authorId: 'a',
      sentAt: 5,
      text: '',
      attachments: [
        { contentType: 'image/png', fileName: 'p.png' },
        { contentType: 'application/pdf' },
      ],
    });
  });
});
