/**
 * The one message layout: a header (name, time, and a small picture in the gutter when pictures are
 * on) on the first message of a group, continuation rows under it with their time in the gutter,
 * all text in the one content column. Where that column starts is a stylesheet matter, measured by
 * journeys/test_layout.py; here the markup that makes it possible is pinned.
 */
import { act, cleanup, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { ConversationId, Message } from '@/core/domain';
import { messagesSelectors } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { RowState } from '../list/rowState';
import { RowStateProvider } from './RowStateProvider';
import { MessageItem } from './MessageItem';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

interface Layout {
  continuation: boolean;
  showAvatars: boolean;
  oneLine?: boolean;
}

async function open() {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id);
    await snowdrop.history.open(conv.id);
  });
  const selfId = snowdrop.stores.session.getState().self!.id;
  const message = messagesSelectors
    .list(conv.id)(snowdrop.stores.messages.getState())
    .find((m) => m.kind === 'normal' && !m.deleted && m.body !== '' && m.authorId !== selfId)!;
  return { snowdrop, conv: conv.id, message };
}

function renderRow(snowdrop: Snowdrop, conv: ConversationId, message: Message, layout: Layout) {
  // Pictures are the Appearance setting's, not a prop of the row.
  snowdrop.stores.settings.getState().update('appearance', { showAvatars: layout.showAvatars });
  renderWithSnowdrop(
    snowdrop,
    <ChatControllerProvider value={new ChatController()}>
      <RowStateProvider value={new RowState()}>
        <div data-snowdrop="message-log">
          <MessageItem
            conversationId={conv}
            id={message.id}
            continuation={layout.continuation}
            {...(layout.oneLine ? { oneLine: true } : {})}
          />
        </div>
      </RowStateProvider>
    </ChatControllerProvider>,
  );
  return screen.getByRole('article');
}

const profileButton = (row: HTMLElement) =>
  within(row).queryByRole('button', { name: /s profile$/u });
const author = (row: HTMLElement) => row.querySelector('[data-snowdrop="message-author"]');

describe('<MessageItem /> layout', () => {
  it('out of the box (default settings): no density setting, a picture in the header gutter, a header per group', async () => {
    const { snowdrop, conv, message } = await open();
    const a = snowdrop.stores.settings.getState().appearance;
    expect(a).not.toHaveProperty('density');
    expect(a.showAvatars).toBe(true);
    expect(document.documentElement.hasAttribute('data-density')).toBe(false);
    const row = renderRow(snowdrop, conv, message, {
      continuation: false,
      showAvatars: a.showAvatars,
    });
    expect(profileButton(row)).not.toBeNull();
    expect(row.hasAttribute('data-oneline')).toBe(false);
    expect(
      row.querySelector('[data-snowdrop="message-content"] time[data-variant="header"]'),
    ).not.toBeNull();
  });

  it('a header without pictures: the gutter stays, empty, and the header starts the content', async () => {
    const { snowdrop, conv, message } = await open();
    const row = renderRow(snowdrop, conv, message, { continuation: false, showAvatars: false });
    const content = row.querySelector('[data-snowdrop="message-content"]')!;
    expect(content.previousElementSibling?.className).toMatch(/gutter/u);
    expect(content.previousElementSibling?.children.length).toBe(0);
    expect(content.querySelector('[data-snowdrop="message-author"]')).not.toBeNull();
    expect(row.querySelector('time[data-variant="compact"]')).toBeNull();
  });

  it('a header with pictures: a small picture in the gutter, not in the content', async () => {
    const { snowdrop, conv, message } = await open();
    const row = renderRow(snowdrop, conv, message, { continuation: false, showAvatars: true });
    const avatar = profileButton(row);
    expect(avatar).not.toBeNull();
    expect(avatar?.closest('[data-snowdrop="message-content"]')).toBeNull();
    expect(
      row.querySelector('[data-snowdrop="message-content"] [data-snowdrop="message-author"]'),
    ).not.toBeNull();
  });

  it('a continuation: no name, no picture, its time in the gutter, still says who sent it', async () => {
    const { snowdrop, conv, message } = await open();
    const row = renderRow(snowdrop, conv, message, { continuation: true, showAvatars: true });
    expect(author(row)).toBeNull();
    expect(profileButton(row)).toBeNull();
    const time = row.querySelector('time[data-variant="gutter"]');
    expect(time).not.toBeNull();
    expect(time?.closest('[data-snowdrop="message-content"]')).toBeNull();
    const label = document.getElementById(row.getAttribute('aria-labelledby')!);
    expect(label?.textContent).toMatch(/^.+, \d{2}:\d{2}$/u);
    expect(row.hasAttribute('data-continuation')).toBe(true);
  });

  it('puts every row kind’s text in the one content column', async () => {
    const { snowdrop, conv, message } = await open();
    for (const layout of [
      { continuation: false, showAvatars: false },
      { continuation: true, showAvatars: false },
      { continuation: false, showAvatars: true },
    ]) {
      const row = renderRow(snowdrop, conv, message, layout);
      const body = row.querySelector('[data-snowdrop="message-body"]')!;
      const content = body.closest('[data-snowdrop="message-content"]');
      expect(content, JSON.stringify(layout)).not.toBeNull();
      expect(content?.parentElement).toBe(row);
      cleanup();
    }
  });

  it('one-line (the TUI shell): the old single line, a name on every row and the time column', async () => {
    const { snowdrop, conv, message } = await open();
    const row = renderRow(snowdrop, conv, message, {
      continuation: true,
      showAvatars: false,
      oneLine: true,
    });
    expect(author(row)).not.toBeNull();
    expect(row.querySelector('time[data-variant="compact"]')).not.toBeNull();
    expect(row.querySelector('time[data-variant="header"]')).toBeNull();
    expect(row.hasAttribute('data-oneline')).toBe(true);
  });
});
