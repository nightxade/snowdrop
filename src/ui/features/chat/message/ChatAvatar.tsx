import type { ComponentProps } from 'react';
import { useStore } from 'zustand';
import {
  ConversationAvatar,
  PersonAvatar,
  type PersonAvatarProps,
} from '@/ui/features/conversation';
import { useShellStyle, useStores } from '@/ui/hooks';

/**
 * Whether profile pictures show inside a chat: Appearance → "Show profile pictures in chat", and never in
 * the TUI shell (one text line per message). The one place that reads the setting for the chat.
 */
export function useShowAvatars(): boolean {
  const { settings } = useStores();
  const setting = useStore(settings, (s) => s.appearance.showAvatars);
  const tui = useShellStyle();
  return setting && !tui;
}

/**
 * A person's picture inside a chat (a message row, a quote, a poll's voters, message details,
 * search, pins, the mentions inbox): nothing at all when pictures are off. Every picture in the
 * message list goes through this or `ChatConversationAvatar`; ChatAvatar.test.tsx fails on a chat
 * file that reaches for `PersonAvatar` directly, so a new surface cannot forget the setting.
 */
export function ChatAvatar(props: PersonAvatarProps) {
  const show = useShowAvatars();
  return show ? <PersonAvatar {...props} /> : null;
}

/** A conversation's picture inside the message list (the intro at the top of a history). */
export function ChatConversationAvatar(props: ComponentProps<typeof ConversationAvatar>) {
  const show = useShowAvatars();
  return show ? <ConversationAvatar {...props} /> : null;
}
