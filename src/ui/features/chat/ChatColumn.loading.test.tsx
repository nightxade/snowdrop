/**
 * Before the conversation list has loaded the main pane has nothing to point at: it is a quiet
 * loading state, and the "Pick a conversation" prompt appears once the list is there.
 */
import { act, cleanup, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createSnowdrop, type Snowdrop } from '@/app/createSnowdrop';
import { createMemoryStorage } from '@/core/persistence';
import { renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ChatColumn } from './ChatColumn';

const live: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  for (const s of live.splice(0)) await s.dispose();
});

describe('ChatColumn before the list loads', () => {
  it('shows no prompt until the conversation list is there', async () => {
    const snowdrop = createSnowdrop({ storage: createMemoryStorage(), mockLatencyMs: 0 });
    live.push(snowdrop);
    snowdrop.stores.settings
      .getState()
      .update('connection', { backend: 'mock', mockLiveliness: false });
    renderWithSnowdrop(snowdrop, <ChatColumn />);
    await settle();

    expect(screen.queryByText('Pick a conversation')).toBeNull();
    expect(screen.queryByText(/Choose one from the list/u)).toBeNull();
    expect(
      document.querySelector('[data-snowdrop="message-pane"][aria-busy="true"]'),
    ).not.toBeNull();

    await act(async () => {
      await snowdrop.start();
      await snowdrop.sync.idle();
    });
    await settle(snowdrop);
    expect(screen.getByText('Pick a conversation')).toBeTruthy();
    expect(document.querySelector('[aria-busy="true"]')).toBeNull();
  });
});
