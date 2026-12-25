/**
 * What a row offers when its chat stops taking anything sent into it (blocked on the phone while
 * the row is on screen): Retry and Review safety number on a failed message, the reaction picker
 * and the Delete for everyone question go with the permission (M1, M15); unblocking brings
 * Retry back.
 */
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { directConversationId, type Message } from '@/core/domain';
import { messagesSelectors } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { SafetyNumberChangeDialog } from '@/ui/features/safety';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { RowState } from '../list/rowState';
import { MessageItem } from './MessageItem';
import { RowStateProvider } from './RowStateProvider';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

const AT = 4_000_000_000_000;

async function ownMessageIn(person: 'annika' | 'ines') {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const mock = (await snowdrop.backendReady) as MockBackend;
  const id = mock.world.personIds.get(person)!;
  const dm = directConversationId(id);
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(dm);
    await snowdrop.history.open(dm);
  });
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
  await act(async () => {
    await snowdrop.send.send({
      conversationId: dm,
      text: 'hello',
      mentionIds: [],
      attachments: [],
    });
  });
  const selfId = snowdrop.stores.session.getState().self!.id;
  const own: Message = messagesSelectors
    .list(dm)(snowdrop.stores.messages.getState())
    .findLast((m) => m.authorId === selfId)!;
  renderWithSnowdrop(
    snowdrop,
    <ChatControllerProvider value={new ChatController()}>
      <RowStateProvider value={new RowState()}>
        <div data-snowdrop="message-log">
          <MessageItem conversationId={dm} id={own.id} continuation={false} />
        </div>
      </RowStateProvider>
    </ChatControllerProvider>,
  );
  const answer = async (a: 'block' | 'unblockAndAccept', at: number) => {
    await act(async () => {
      await snowdrop.requests.applySynced({ conversationId: dm, answer: a, at });
    });
    await settle(snowdrop);
  };
  return { snowdrop, dm, own, personId: id, row: screen.getByRole('article'), answer };
}

describe('a chat blocked while its rows are on screen', () => {
  it('a failed message loses Retry and Review safety number, keeps Delete; unblocking brings them back', async () => {
    const { snowdrop, dm, personId, row, answer } = await ownMessageIn('annika');
    const failed = messagesSelectors
      .list(dm)(snowdrop.stores.messages.getState())
      .findLast((m) => m.status === 'failed');
    expect(failed).toMatchObject({ blockedByIdentity: [personId] });
    const names = () =>
      within(within(row).getByRole('status').parentElement!)
        .getAllByRole('button')
        .map((b) => b.textContent)
        .filter((t) => ['Review safety number', 'Retry', 'Delete'].includes(t));
    expect(names()).toEqual(['Review safety number', 'Retry', 'Delete']);
    await answer('block', AT);
    expect(names()).toEqual(['Delete']);
    await answer('unblockAndAccept', AT + 1000);
    expect(names()).toEqual(['Review safety number', 'Retry', 'Delete']);
  });

  it('the Delete for everyone question closes, and does not come back when the chat is unblocked', async () => {
    const { snowdrop, dm, own, row, answer } = await ownMessageIn('ines');
    row.focus();
    fireEvent.keyDown(row, { key: 'Delete' });
    await settle();
    expect(screen.getByRole('alertdialog', { name: 'Delete for everyone' })).toBeTruthy();
    await answer('block', AT);
    expect(screen.queryByRole('alertdialog', { name: 'Delete for everyone' })).toBeNull();
    await answer('unblockAndAccept', AT + 1000);
    expect(screen.queryByRole('alertdialog', { name: 'Delete for everyone' })).toBeNull();
    // Nothing was deleted by any of it.
    expect(
      messagesSelectors.message(dm, own.id)(snowdrop.stores.messages.getState())?.deleted,
    ).toBeUndefined();
  });

  it('the reaction picker closes, and focus goes to the row, not the page', async () => {
    const { row, answer } = await ownMessageIn('ines');
    row.focus();
    fireEvent.keyDown(row, { key: '+' });
    await settle();
    expect(screen.getByRole('dialog', { name: 'Emoji picker' })).toBeTruthy();
    await answer('block', AT);
    expect(screen.queryByRole('dialog', { name: 'Emoji picker' })).toBeNull();
    expect(document.activeElement).not.toBe(document.body);
    // It does not come back by itself when the chat is unblocked.
    await answer('unblockAndAccept', AT + 1000);
    expect(screen.queryByRole('dialog', { name: 'Emoji picker' })).toBeNull();
  });

  it('the Safety Number Changes dialog closes: its Send anyway would retry into the blocked chat', async () => {
    const { snowdrop, dm, own, personId, answer } = await ownMessageIn('annika');
    const onClose = vi.fn();
    renderWithSnowdrop(
      snowdrop,
      <SafetyNumberChangeDialog
        conversationId={dm}
        nonce={own.nonce!}
        contactIds={[personId]}
        onClose={onClose}
      />,
    );
    expect(onClose).not.toHaveBeenCalled();
    await answer('block', AT);
    expect(onClose).toHaveBeenCalled();
  });
});
