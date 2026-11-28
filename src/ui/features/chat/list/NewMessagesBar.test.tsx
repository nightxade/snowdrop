import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { conversationIdFor } from '@/core/domain/testing';
import { Emitter } from '@/core/lib';
import { createStores } from '@/core/stores';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { NewMessagesBar } from './NewMessagesBar';

const conv = conversationIdFor('g');

afterEach(cleanup);

describe('<NewMessagesBar />', () => {
  it('is a normal control, not a live region: new messages are announced by the announcer alone', () => {
    const stores = createStores();
    stores.session.getState().setSelf({ id: 'me', name: 'Me', color: 'x', isSelf: true });
    stores.ui.getState().setUnreadMarker(conv, 1);
    stores.conversations.getState().setUnread(conv, { count: 4, mentions: 0 });
    const { container } = render(
      <SnowdropContextProvider value={{ stores, sync: new Emitter() } as unknown as AppServices}>
        <NewMessagesBar
          conversationId={conv}
          dividerLoaded
          dividerAbove
          dividerVisible={false}
          onJump={vi.fn()}
          onJumpToPresent={vi.fn()}
        />
      </SnowdropContextProvider>,
    );
    const bar = container.querySelector('[data-snowdrop="new-messages-bar"]');
    expect(bar?.textContent).toContain('4 new messages');
    expect(bar?.closest('[role="status"], [aria-live]')).toBeNull();
    act(() => {
      stores.conversations.getState().setUnread(conv, { count: 5, mentions: 0 });
    });
    expect(bar?.textContent).toContain('5 new messages');
    expect(container.querySelector('[role="status"], [aria-live]')).toBeNull();
  });

  function setup(props: { dividerAbove: boolean; dividerLoaded?: boolean }) {
    const stores = createStores();
    stores.session.getState().setSelf({ id: 'me', name: 'Me', color: 'x', isSelf: true });
    stores.ui.getState().setUnreadMarker(conv, 1);
    stores.conversations.getState().setUnread(conv, { count: 4, mentions: 0 });
    const markConversationRead = vi.fn().mockResolvedValue(undefined);
    const onJump = vi.fn();
    const onJumpToPresent = vi.fn();
    const utils = render(
      <SnowdropContextProvider
        value={{ stores, sync: { markConversationRead } } as unknown as AppServices}
      >
        <NewMessagesBar
          conversationId={conv}
          dividerLoaded={props.dividerLoaded ?? true}
          dividerAbove={props.dividerAbove}
          dividerVisible={false}
          onJump={onJump}
          onJumpToPresent={onJumpToPresent}
        />
      </SnowdropContextProvider>,
    );
    return { stores, markConversationRead, onJump, onJumpToPresent, ...utils };
  }

  it('jumps to the divider when its count is pressed', () => {
    const { container, onJump, onJumpToPresent } = setup({ dividerAbove: true });
    const bar = container.querySelector('[data-snowdrop="new-messages-bar"]')!;
    fireEvent.click(bar.querySelector('button')!);
    expect(onJump).toHaveBeenCalledTimes(1);
    expect(onJumpToPresent).not.toHaveBeenCalled();
  });

  it('is hidden while the divider is loaded and not above the view', () => {
    const { container } = setup({ dividerAbove: false });
    expect(container.querySelector('[data-snowdrop="new-messages-bar"]')).toBeNull();
  });

  it('Mark as read reads the chat and hides the bar, but keeps the divider marker where it was', () => {
    const { container, stores, markConversationRead, onJump } = setup({ dividerAbove: true });
    const read = [...container.querySelectorAll('button')].find((b) =>
      /Mark as read/u.test(b.textContent),
    )!;
    fireEvent.click(read);
    expect(markConversationRead).toHaveBeenCalledWith(conv);
    expect(onJump).not.toHaveBeenCalled();
    expect(container.querySelector('[data-snowdrop="new-messages-bar"]')).toBeNull();
    // The divider stays where it sat: the chat is read, the reader keeps their place.
    expect(stores.ui.getState().unreadMarkers[conv]).toBe(1);
  });

  it('brings the bar back for what arrives after Mark as read, and then jumps to the present', () => {
    const { container, stores, onJump, onJumpToPresent } = setup({ dividerAbove: true });
    fireEvent.click(
      [...container.querySelectorAll('button')].find((b) => /Mark as read/u.test(b.textContent))!,
    );
    act(() => {
      stores.conversations.getState().setUnread(conv, { count: 0, mentions: 0 });
    });
    act(() => {
      stores.conversations.getState().setUnread(conv, { count: 2, mentions: 0 });
    });
    const bar = container.querySelector('[data-snowdrop="new-messages-bar"]')!;
    expect(bar.textContent).toContain('2 new messages');
    fireEvent.click(bar.querySelector('button')!);
    expect(onJumpToPresent).toHaveBeenCalledTimes(1);
    expect(onJump).not.toHaveBeenCalled();
  });
});
