import { cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ConversationId, Message } from '@/core/domain';
import { createStores } from '@/core/stores';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { useCustomEmojiResolver } from './useCustomEmojiResolver';

vi.mock('./useAttachmentUrl', () => ({
  useAttachmentUrl: (_conversation: unknown, _message: unknown, attachment: { id: string }) => ({
    status: 'ready',
    url: `blob:${attachment.id}`,
  }),
}));

afterEach(cleanup);

const conversationId = 'c1' as ConversationId;

function resolverFor(names: string[]) {
  const message = {
    id: 'm1',
    conversationId,
    authorId: 'them',
    sentAt: 1,
    receivedAt: 1,
    body: ':a:',
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'read',
    kind: 'normal',
    customEmoji: names.map((name) => ({
      name,
      attachment: { id: `att-${name}`, contentType: 'image/png' },
    })),
  } as unknown as Message;
  const seen: { resolve?: (name: string) => string | undefined } = {};
  function Probe() {
    const { resolveCustomEmoji, emojiSources } = useCustomEmojiResolver(
      message,
      'me',
      conversationId,
    );
    if (resolveCustomEmoji) seen.resolve = resolveCustomEmoji;
    return <>{emojiSources}</>;
  }
  render(
    <SnowdropContextProvider
      value={{ stores: createStores(), repository: {} } as unknown as AppServices}
    >
      <Probe />
    </SnowdropContextProvider>,
  );
  return seen;
}

describe('useCustomEmojiResolver, received messages', () => {
  it('resolves a delivered emoji by its name', async () => {
    const seen = resolverFor(['party']);
    await waitFor(() => {
      expect(seen.resolve?.('party')).toBe('blob:att-party');
    });
  });

  it.each(['constructor', '__proto__', 'toString', 'hasOwnProperty', 'valueOf'])(
    'leaves :%s: as text when it was not delivered',
    async (name) => {
      const seen = resolverFor(['party']);
      await waitFor(() => {
        expect(seen.resolve?.('party')).toBe('blob:att-party');
      });
      expect(seen.resolve?.(name)).toBeUndefined();
    },
  );

  it.each(['constructor', '__proto__'])(
    'still resolves an emoji actually named %s',
    async (name) => {
      const seen = resolverFor([name]);
      await waitFor(() => {
        expect(seen.resolve?.(name)).toBe(`blob:att-${name}`);
      });
    },
  );
});
