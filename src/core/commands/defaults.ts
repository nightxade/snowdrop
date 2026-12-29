/**
 * Ids and default keybinds of the core commands. The app
 * registers the implementations; keeping ids here lets settings, docs and
 * plugins refer to them without importing UI code.
 */
export const CoreCommand = {
  QuickSwitcher: 'core.quickSwitcher',
  NewMessage: 'core.newMessage',
  PrevConversation: 'core.prevConversation',
  NextConversation: 'core.nextConversation',
  PrevUnread: 'core.prevUnread',
  NextUnread: 'core.nextUnread',
  MarkRead: 'core.markConversationRead',
  ToggleMemberList: 'core.toggleMemberList',
  OpenSettings: 'core.openSettings',
  SearchConversation: 'core.searchConversation',
  SearchAll: 'core.searchAll',
  JumpToPresent: 'core.jumpToPresent',
  ShortcutHelp: 'core.shortcutHelp',
  RecordVoiceNote: 'core.recordVoiceNote',
  QuickReplyOlder: 'core.quickReplyOlder',
  QuickReplyNewer: 'core.quickReplyNewer',
  QuickEditOlder: 'core.quickEditOlder',
  QuickEditNewer: 'core.quickEditNewer',
  ZoomIn: 'core.zoomIn',
  ZoomOut: 'core.zoomOut',
  ZoomReset: 'core.zoomReset',
} as const;

/**
 * Other ways of typing Zoom in that keep working beside its rebindable key: Ctrl++ (a layout where
 * plus is unshifted, the numpad) and Ctrl+Shift+= (plus on a US layout), as in every browser.
 */
export const ZOOM_IN_ALIASES: readonly string[] = ['Mod++', 'Mod+Shift++'];

export type CoreCommandId = (typeof CoreCommand)[keyof typeof CoreCommand];

export const DEFAULT_KEYBINDS: Readonly<Record<CoreCommandId, string>> = {
  [CoreCommand.QuickSwitcher]: 'Mod+K',
  // The same shortcut Signal Desktop uses for a new chat.
  [CoreCommand.NewMessage]: 'Mod+N',
  [CoreCommand.PrevConversation]: 'Alt+Up',
  [CoreCommand.NextConversation]: 'Alt+Down',
  [CoreCommand.PrevUnread]: 'Alt+Shift+Up',
  [CoreCommand.NextUnread]: 'Alt+Shift+Down',
  // Escape only marks read when the composer is empty; the composer handles that case.
  [CoreCommand.MarkRead]: 'Escape',
  [CoreCommand.ToggleMemberList]: 'Mod+Shift+M',
  [CoreCommand.OpenSettings]: 'Mod+,',
  [CoreCommand.SearchConversation]: 'Mod+F',
  // Signal Desktop binds Mod+F to the all-chats search and Mod+Shift+F to the
  // open chat; Snowdrop already had Mod+F in the chat, so only the all-chats
  // key is new and the pair is the other way round.
  [CoreCommand.SearchAll]: 'Mod+Shift+F',
  [CoreCommand.JumpToPresent]: 'Shift+PageDown',
  [CoreCommand.ShortcutHelp]: 'Mod+/',
  // The same shortcut Signal Desktop uses to start a voice message.
  [CoreCommand.RecordVoiceNote]: 'Mod+Shift+Y',
  // Reply to the previous / next message, and edit your previous / next message, from the
  // composer or the message list without leaving the keyboard.
  [CoreCommand.QuickReplyOlder]: 'Mod+Up',
  [CoreCommand.QuickReplyNewer]: 'Mod+Down',
  [CoreCommand.QuickEditOlder]: 'Mod+Shift+Up',
  [CoreCommand.QuickEditNewer]: 'Mod+Shift+Down',
  // Zoom, as in browsers and Electron apps; they work in text fields and over dialogs too.
  [CoreCommand.ZoomIn]: 'Mod+=',
  [CoreCommand.ZoomOut]: 'Mod+-',
  [CoreCommand.ZoomReset]: 'Mod+0',
};

/**
 * Navigation commands with no default keys: in the palette and bindable in
 * Settings → Keybinds, and driven by keyboard layers such as Vim mode.
 */
export const NavCommand = {
  FocusComposer: 'core.focusComposer',
  FocusMessages: 'core.focusMessages',
  NextSpace: 'core.nextSpace',
  PrevSpace: 'core.prevSpace',
  CommandPalette: 'core.commandPalette',
  /** Flags the open conversation unread (local only); the palette shows it when it applies. */
  MarkUnread: 'core.markConversationUnread',
  /** Opens (never closes) the in-conversation search panel; hidden. */
  OpenSearch: 'core.openSearch',
  /** Shows or hides the conversation's "Media, files & links" panel. */
  ToggleGallery: 'core.toggleGallery',
  /**
   * Leaves an empty composer for the newest message, scrolled into view —
   * always the newest, never the previous tab stop (unlike FocusMessages).
   * Hidden; driven by Vim mode's empty-draft Escape.
   */
  FocusLatestMessage: 'core.focusLatestMessage',
} as const;

/**
 * Actions on the message list and its focused message (the roving tab stop).
 * Hidden from the palette (they need a focused message) and unbound; Vim
 * mode and other key layers run them through the command registry.
 */
export const MessageCommand = {
  Next: 'chat.message.next',
  Prev: 'chat.message.prev',
  First: 'chat.message.first',
  Last: 'chat.message.last',
  HalfPageDown: 'chat.list.halfPageDown',
  HalfPageUp: 'chat.list.halfPageUp',
  LineDown: 'chat.list.lineDown',
  LineUp: 'chat.list.lineUp',
  Center: 'chat.message.center',
  ToTop: 'chat.list.toTop',
  ToBottom: 'chat.list.toBottom',
  Reply: 'chat.message.reply',
  Forward: 'chat.message.forward',
  Edit: 'chat.message.edit',
  React: 'chat.message.react',
  CopyText: 'chat.message.copyText',
  CopyMarkdown: 'chat.message.copyMarkdown',
  Delete: 'chat.message.delete',
  Pin: 'chat.message.pin',
  Open: 'chat.message.open',
} as const;

export type MessageCommandId = (typeof MessageCommand)[keyof typeof MessageCommand];
