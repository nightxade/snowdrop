import { act, cleanup } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { messagesSelectors } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { RowState } from '../list/rowState';
import { MessageItem } from './MessageItem';
import { RowStateProvider } from './RowStateProvider';

const highlights = new Map<string, Set<Range>>();
const underlined = () => [...(highlights.get('snowdrop-keyword') ?? [])].map(String);

let snowdrop: Snowdrop | null = null;
beforeEach(() => {
  // The test page has no CSS Custom Highlight API.
  vi.stubGlobal('CSS', { highlights });
  vi.stubGlobal('Highlight', Set);
});
afterEach(async () => {
  cleanup();
  vi.unstubAllGlobals();
  highlights.clear();
  await snowdrop?.dispose();
  snowdrop = null;
});

/** Someone's message with the keyword in it. */
async function show(continuation: boolean) {
  const sd = (snowdrop = await bootSnowdrop());
  const messages = sd.stores.messages;
  const conv = Object.values(sd.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!.id;
  await act(async () => {
    sd.stores.settings.getState().setPluginSetting('keyword-alerts', 'keywords', 'lunch');
    await sd.plugins.setEnabled('keyword-alerts', true);
    await sd.history.open(conv);
  });
  const selfId = sd.stores.session.getState().self!.id;
  const { id } = messagesSelectors
    .list(conv)(messages.getState())
    .find((m) => m.kind === 'normal' && !m.deleted && m.body !== '' && m.authorId !== selfId)!;
  act(() => {
    messages
      .getState()
      .update(conv, id, (m) => ({ ...m, body: 'Lunch at noon? lunch!', ranges: [] }));
  });
  renderWithSnowdrop(
    sd,
    <ChatControllerProvider value={new ChatController()}>
      <RowStateProvider value={new RowState()}>
        <MessageItem conversationId={conv} id={id} continuation={continuation} />
      </RowStateProvider>
    </ChatControllerProvider>,
  );
  return sd;
}

describe('Keyword Alerts’ underline', () => {
  it.each([
    ['the first message of a group', false],
    ['a later message of a group', true],
  ])('marks the word in %s', async (_, continuation) => {
    await show(continuation);
    expect(underlined()).toEqual(['Lunch', 'lunch']);
  });

  it('goes when the plugin is turned off', async () => {
    const sd = await show(true);
    expect(underlined()).not.toEqual([]);
    await act(async () => {
      await sd.plugins.setEnabled('keyword-alerts', false);
    });
    expect(underlined()).toEqual([]);
  });
});
