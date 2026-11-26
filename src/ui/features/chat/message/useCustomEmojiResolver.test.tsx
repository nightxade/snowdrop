import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ConversationId, Message } from '@/core/domain';
import { createStores } from '@/core/stores';
import { emojiImageKey } from '@/core/stores/customEmoji';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { useCustomEmojiResolver } from './useCustomEmojiResolver';

afterEach(cleanup);

const SUNNY = 'data:image/png;base64,c3Vubnk=';
const SKY = 'data:image/png;base64,c2t5';
const conversationId = 'c1' as ConversationId;

const own = (extra: Partial<Message> = {}): Message =>
  ({
    id: 'm1',
    conversationId,
    authorId: 'me',
    sentAt: 1,
    receivedAt: 1,
    body: ':party:',
    ranges: [],
    attachments: [],
    reactions: [],
    status: 'sent',
    kind: 'normal',
    ...extra,
  }) as Message;

// Keys are unique per test: the images used lately are remembered in memory across tests.
async function setup(message: (key: string) => Message, images: Record<string, string> = {}) {
  const stores = createStores();
  stores.local.getState().saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: SUNNY });
  const key = await emojiImageKey(`${SUNNY}${Math.random()}`);
  const stored = new Map(Object.entries(images).map(([k, v]) => [k === 'key' ? key : k, v]));
  const repository = {
    readEmojiImage: vi.fn((k: string) => Promise.resolve(stored.get(k))),
  };
  const wrapper = ({ children }: { children: ReactNode }) => (
    <SnowdropContextProvider value={{ stores, repository } as unknown as AppServices}>
      {children}
    </SnowdropContextProvider>
  );
  const hook = renderHook(() => useCustomEmojiResolver(message(key), 'me', conversationId), {
    wrapper,
  });
  return { stores, hook, key, repository };
}

describe('useCustomEmojiResolver, own messages (P14)', () => {
  it('shows the emoji a message was sent with, loaded from the repository, whatever becomes of the collection', async () => {
    const { stores, hook, repository, key } = await setup(
      (key) => own({ sentEmoji: [{ name: 'party', image: key }] }),
      { key: SUNNY },
    );
    await waitFor(() => {
      expect(hook.result.current.resolveCustomEmoji?.('party')).toBe(SUNNY);
    });
    expect(repository.readEmojiImage).toHaveBeenCalledWith(key);
    // Removed, then replaced by a different image under the same name: the message keeps its own.
    act(() => {
      stores.local.getState().removeCustomEmoji('party');
    });
    expect(hook.result.current.resolveCustomEmoji?.('party')).toBe(SUNNY);
    act(() => {
      stores.local.getState().saveCustomEmoji({ kind: 'image', name: 'party', dataUrl: SKY });
    });
    expect(hook.result.current.resolveCustomEmoji?.('party')).toBe(SUNNY);
  });

  it('leaves a name it was not sent with as text, even when the collection has it now', async () => {
    const { hook } = await setup(() => own({ sentEmoji: [] }));
    expect(hook.result.current.resolveCustomEmoji?.('party')).toBeUndefined();
  });

  it('falls back to the collection for a message stored before emoji were kept with it', async () => {
    const { stores, hook } = await setup(() => own());
    expect(hook.result.current.resolveCustomEmoji?.('party')).toBe(SUNNY);
    act(() => {
      stores.local.getState().removeCustomEmoji('party');
    });
    expect(hook.result.current.resolveCustomEmoji?.('party')).toBeUndefined();
  });
});
