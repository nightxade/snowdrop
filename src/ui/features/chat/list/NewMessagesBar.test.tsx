import { act, cleanup, render } from '@testing-library/react';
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
});
