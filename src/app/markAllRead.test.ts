import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from './createSnowdrop';
import { directConversationId, type ConversationId } from '@/core/domain';
import { makeConversation } from '@/core/domain/testing';
import { bootSnowdrop } from '@/test/renderWithSnowdrop';
import { markAllRead } from './markAllRead';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  await snowdrop?.dispose();
  snowdrop = null;
});

describe('Mark all as read from the tray', () => {
  it('reads every chat with something unread, in a space or not, muted and archived ones too', async () => {
    snowdrop = await bootSnowdrop();
    const { stores } = snowdrop;
    const selfId = stores.session.getState().self!.id;
    const chat = (name: string) => directConversationId(name);
    // Whatever the demo content left unread is not what this is about.
    for (const id of Object.keys(stores.conversations.getState().byId) as ConversationId[]) {
      stores.conversations.getState().setUnread(id, { count: 0, mentions: 0 });
      stores.local.getState().setMarkedUnread(id, false);
    }
    stores.conversations.getState().upsertMany(
      ['live', 'quiet', 'marked', 'shelved', 'read'].map((name) =>
        makeConversation({
          id: chat(name),
          kind: 'group',
          title: name,
          memberIds: [selfId, name],
          lastActivityAt: 1,
        }),
      ),
    );
    stores.conversations.getState().setUnread(chat('live'), { count: 2, mentions: 0 });
    stores.conversations.getState().setUnread(chat('quiet'), { count: 3, mentions: 0 });
    stores.local.getState().setMuted(chat('quiet'), true);
    stores.local.getState().setMarkedUnread(chat('marked'), true);
    stores.conversations.getState().setUnread(chat('shelved'), { count: 5, mentions: 0 });
    stores.local.getState().setArchived(chat('shelved'), true);
    const released = vi.spyOn(stores.session.getState(), 'releaseHeld');
    const read = vi.fn((_id: ConversationId) => Promise.resolve());

    markAllRead(stores, read);

    const all = [chat('live'), chat('quiet'), chat('marked'), chat('shelved')];
    expect(read.mock.calls.flat().sort()).toEqual([...all].sort());
    // Badges held back during a catch-up clear at once, as for a single chat.
    expect([...(released.mock.calls[0]?.[0] ?? [])].sort()).toEqual([...all].sort());
  });
});
