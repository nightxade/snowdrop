import { useEffect } from 'react';
import { useOptionalSnowdrop } from './SnowdropContext';

/**
 * Tells the ui store that a full-screen overlay hides the open chat while `open` (N4): the chat
 * behind it is not being looked at, so arrivals there are announced and stay unread. A no-op
 * without a provider.
 */
export function useChatCover(open: boolean): void {
  const stores = useOptionalSnowdrop()?.stores;
  useEffect(() => {
    if (!open || !stores) return;
    return stores.ui.getState().coverChat();
  }, [open, stores]);
}
