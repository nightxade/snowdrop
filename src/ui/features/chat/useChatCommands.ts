import { useEffect } from 'react';
import {
  type Command,
  CoreCommand,
  DEFAULT_KEYBINDS,
  MessageCommand,
  NavCommand,
} from '@/core/commands';
import { uiSelectors } from '@/core/stores';
import { useSnowdrop } from '@/ui/hooks';
import { markUnread } from '@/ui/features/conversation';
import { useChatController } from './ChatController';
import type { MessageAction } from './list/rowState';
import { quickEdit, quickKeysAvailable, quickReply } from './quickKeys';

const MESSAGE_ACTIONS: readonly [id: string, title: string, action: MessageAction][] = [
  [MessageCommand.Reply, 'Reply to focused message', 'reply'],
  [MessageCommand.Forward, 'Forward focused message', 'forward'],
  [MessageCommand.Edit, 'Edit focused message', 'edit'],
  [MessageCommand.React, 'React to focused message', 'react'],
  [MessageCommand.CopyText, 'Copy focused message text', 'copyText'],
  [MessageCommand.CopyMarkdown, 'Copy focused message as Markdown', 'copyMarkdown'],
  [MessageCommand.Delete, 'Delete focused message', 'delete'],
  [MessageCommand.Pin, 'Pin or unpin focused message', 'pin'],
  [MessageCommand.Open, 'Open focused message’s attachment or quote', 'open'],
];

/**
 * Registers the commands that need the message list: jump to
 * present, search, and the hidden list/message actions that key layers
 * (Vim mode) drive through the registry.
 */
export function useChatCommands(): void {
  const app = useSnowdrop();
  const { commands, stores } = app;
  const chat = useChatController();
  useEffect(() => {
    const hasConversation = () => uiSelectors.selectedConversation(stores.ui.getState()) !== null;
    const hasList = () => chat.navigation !== null;
    /** Hidden: they act on the focused message, which the palette can't target. */
    const listCommand = (id: string, title: string, run: () => void): Command => ({
      id,
      title,
      category: 'Messages',
      hidden: true,
      enabled: hasList,
      run,
    });
    const nav = () => chat.navigation;
    const disposers = [
      commands.register({
        id: CoreCommand.JumpToPresent,
        title: 'Jump to latest',
        category: 'Conversation',
        keybind: DEFAULT_KEYBINDS[CoreCommand.JumpToPresent],
        allowInInputs: true,
        enabled: hasConversation,
        run: () => chat.jumpToPresent(),
      }),
      commands.register({
        id: NavCommand.MarkUnread,
        title: 'Mark conversation as unread',
        category: 'Conversation',
        enabled: () => {
          const id = uiSelectors.selectedConversation(stores.ui.getState());
          if (!id) return false;
          const unread = stores.conversations.getState().unread[id];
          const marked = stores.local.getState().conversations[id]?.markedUnread === true;
          return !marked && (unread?.count ?? 0) === 0 && (unread?.mentions ?? 0) === 0;
        },
        run: () => {
          const id = uiSelectors.selectedConversation(stores.ui.getState());
          if (id) markUnread(app, id);
        },
      }),
      commands.register({
        id: CoreCommand.SearchConversation,
        title: 'Search in conversation',
        category: 'Conversation',
        keybind: DEFAULT_KEYBINDS[CoreCommand.SearchConversation],
        allowInInputs: true,
        enabled: hasConversation,
        run: () => {
          chat.setSearchOpen(!chat.isSearchOpen());
        },
      }),
      commands.register({
        id: CoreCommand.RecordVoiceNote,
        title: 'Record a voice message',
        category: 'Conversation',
        keybind: DEFAULT_KEYBINDS[CoreCommand.RecordVoiceNote],
        allowInInputs: true,
        enabled: hasConversation,
        run: () => {
          chat.startVoiceNote();
        },
      }),
      ...(
        [
          [CoreCommand.QuickReplyOlder, 'Reply to the previous message', quickReply, 'older'],
          [CoreCommand.QuickReplyNewer, 'Reply to the next message', quickReply, 'newer'],
          [CoreCommand.QuickEditOlder, 'Edit your previous message', quickEdit, 'older'],
          [CoreCommand.QuickEditNewer, 'Edit your next message', quickEdit, 'newer'],
        ] as const
      ).map(([id, title, quick, step]) =>
        commands.register({
          id,
          title,
          category: 'Messages',
          keybind: DEFAULT_KEYBINDS[id],
          allowInInputs: true,
          enabled: () => quickKeysAvailable(app),
          run: () => {
            quick(app, chat, step);
          },
        }),
      ),
      commands.register({
        id: NavCommand.OpenSearch,
        title: 'Open search in conversation',
        category: 'Conversation',
        hidden: true,
        enabled: hasConversation,
        run: () => {
          chat.setSearchOpen(true);
        },
      }),
      commands.register({
        id: NavCommand.ToggleGallery,
        title: 'Media, files & links',
        category: 'Conversation',
        enabled: hasConversation,
        run: () => {
          chat.setGalleryOpen(!chat.isGalleryOpen());
        },
      }),
      commands.register({
        id: NavCommand.FocusComposer,
        title: 'Focus the message composer',
        category: 'Navigation',
        enabled: hasConversation,
        run: () => {
          chat.focusComposer();
        },
      }),
      commands.register({
        id: NavCommand.FocusMessages,
        title: 'Focus the message list',
        category: 'Navigation',
        enabled: hasList,
        run: () => {
          nav()?.focus();
        },
      }),
      commands.register({
        id: NavCommand.FocusLatestMessage,
        title: 'Focus the latest message',
        category: 'Navigation',
        hidden: true,
        enabled: hasList,
        run: () => {
          nav()?.focusLatest();
        },
      }),
      commands.register(
        listCommand(MessageCommand.Next, 'Next message', () => {
          nav()?.navigate('next', 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.Prev, 'Previous message', () => {
          nav()?.navigate('prev', 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.First, 'First message', () => nav()?.navigate('first', 1)),
      ),
      commands.register(
        listCommand(MessageCommand.Last, 'Latest message', () => {
          nav()?.navigate('last', 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.HalfPageDown, 'Scroll half a page down', () => {
          nav()?.scroll('halfPage', 1, 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.HalfPageUp, 'Scroll half a page up', () => {
          nav()?.scroll('halfPage', -1, 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.LineDown, 'Scroll one line down', () => {
          nav()?.scroll('line', 1, 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.LineUp, 'Scroll one line up', () => {
          nav()?.scroll('line', -1, 1);
        }),
      ),
      commands.register(
        listCommand(MessageCommand.Center, 'Centre focused message', () => {
          nav()?.place('center');
        }),
      ),
      commands.register(
        listCommand(MessageCommand.ToTop, 'Scroll focused message to the top', () => {
          nav()?.place('start');
        }),
      ),
      commands.register(
        listCommand(MessageCommand.ToBottom, 'Scroll focused message to the bottom', () => {
          nav()?.place('end');
        }),
      ),
      ...MESSAGE_ACTIONS.map(([id, title, action]) =>
        commands.register(
          listCommand(id, title, () => {
            nav()?.act(action);
          }),
        ),
      ),
    ];
    return () => {
      for (const dispose of disposers) dispose();
    };
  }, [app, commands, stores, chat]);
}
