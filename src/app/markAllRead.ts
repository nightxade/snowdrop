import type { ConversationId } from '@/core/domain';
import { unreadConversationIds, type Stores } from '@/core/stores';

/**
 * The tray menu's "Mark all as read": every chat with something unread, whether or not a space
 * holds it. Muted and archived ones too, like a space's own "Mark all as read".
 */
export function markAllRead(
  stores: Stores,
  markConversationRead: (id: ConversationId) => Promise<void>,
): void {
  const { unread, byId } = stores.conversations.getState();
  const ids = unreadConversationIds(
    unread,
    stores.local.getState().conversations,
    Object.keys(byId) as ConversationId[],
    { includeArchived: true },
  );
  // The user's own action: badges held for a catch-up clear at once (S1).
  stores.session.getState().releaseHeld(ids);
  for (const id of ids) void markConversationRead(id);
}
