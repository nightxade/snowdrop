//! The app's own commands and their default keys.

/// Commands of the app that have default keys.
pub mod core {
    pub const QUICK_SWITCHER: &str = "core.quickSwitcher";
    pub const NEW_MESSAGE: &str = "core.newMessage";
    pub const PREV_CONVERSATION: &str = "core.prevConversation";
    pub const NEXT_CONVERSATION: &str = "core.nextConversation";
    pub const PREV_UNREAD: &str = "core.prevUnread";
    pub const NEXT_UNREAD: &str = "core.nextUnread";
    pub const MARK_READ: &str = "core.markConversationRead";
    pub const TOGGLE_MEMBER_LIST: &str = "core.toggleMemberList";
    pub const OPEN_SETTINGS: &str = "core.openSettings";
    pub const SEARCH_CONVERSATION: &str = "core.searchConversation";
    pub const SEARCH_ALL: &str = "core.searchAll";
    pub const JUMP_TO_PRESENT: &str = "core.jumpToPresent";
    pub const SHORTCUT_HELP: &str = "core.shortcutHelp";
    pub const RECORD_VOICE_NOTE: &str = "core.recordVoiceNote";
    pub const QUICK_REPLY_OLDER: &str = "core.quickReplyOlder";
    pub const QUICK_REPLY_NEWER: &str = "core.quickReplyNewer";
    pub const QUICK_EDIT_OLDER: &str = "core.quickEditOlder";
    pub const QUICK_EDIT_NEWER: &str = "core.quickEditNewer";
    pub const ZOOM_IN: &str = "core.zoomIn";
    pub const ZOOM_OUT: &str = "core.zoomOut";
    pub const ZOOM_RESET: &str = "core.zoomReset";
}

/// Commands without default keys: in the palette, bindable in Settings, and what key layers such
/// as Vim mode are made of.
pub mod navigation {
    pub const FOCUS_COMPOSER: &str = "core.focusComposer";
    pub const FOCUS_MESSAGES: &str = "core.focusMessages";
    pub const NEXT_SPACE: &str = "core.nextSpace";
    pub const PREV_SPACE: &str = "core.prevSpace";
    pub const COMMAND_PALETTE: &str = "core.commandPalette";
    pub const MARK_UNREAD: &str = "core.markConversationUnread";
    /// Opens the search in the chat, never closes it. Hidden.
    pub const OPEN_SEARCH: &str = "core.openSearch";
    pub const TOGGLE_GALLERY: &str = "core.toggleGallery";
    /// Leaves an empty composer for the newest message, never for where the focus was before
    /// (unlike [`FOCUS_MESSAGES`]). Hidden.
    pub const FOCUS_LATEST_MESSAGE: &str = "core.focusLatestMessage";
}

/// Commands on the message list and its focused message. Hidden and without keys.
pub mod message {
    pub const NEXT: &str = "chat.message.next";
    pub const PREV: &str = "chat.message.prev";
    pub const FIRST: &str = "chat.message.first";
    pub const LAST: &str = "chat.message.last";
    pub const HALF_PAGE_DOWN: &str = "chat.list.halfPageDown";
    pub const HALF_PAGE_UP: &str = "chat.list.halfPageUp";
    pub const LINE_DOWN: &str = "chat.list.lineDown";
    pub const LINE_UP: &str = "chat.list.lineUp";
    pub const CENTER: &str = "chat.message.center";
    pub const TO_TOP: &str = "chat.list.toTop";
    pub const TO_BOTTOM: &str = "chat.list.toBottom";
    pub const REPLY: &str = "chat.message.reply";
    pub const FORWARD: &str = "chat.message.forward";
    pub const EDIT: &str = "chat.message.edit";
    pub const REACT: &str = "chat.message.react";
    pub const COPY_TEXT: &str = "chat.message.copyText";
    pub const COPY_MARKDOWN: &str = "chat.message.copyMarkdown";
    pub const DELETE: &str = "chat.message.delete";
    pub const PIN: &str = "chat.message.pin";
    pub const OPEN: &str = "chat.message.open";
}

pub const DEFAULT_KEYBINDS: [(&str, &str); 21] = [
    (core::QUICK_SWITCHER, "Mod+K"),
    // As in Signal Desktop.
    (core::NEW_MESSAGE, "Mod+N"),
    (core::PREV_CONVERSATION, "Alt+Up"),
    (core::NEXT_CONVERSATION, "Alt+Down"),
    (core::PREV_UNREAD, "Alt+Shift+Up"),
    (core::NEXT_UNREAD, "Alt+Shift+Down"),
    // Only with an empty composer, which sees to that itself.
    (core::MARK_READ, "Escape"),
    (core::TOGGLE_MEMBER_LIST, "Mod+Shift+M"),
    (core::OPEN_SETTINGS, "Mod+,"),
    // These two are the other way round in Signal Desktop.
    (core::SEARCH_CONVERSATION, "Mod+F"),
    (core::SEARCH_ALL, "Mod+Shift+F"),
    (core::JUMP_TO_PRESENT, "Shift+PageDown"),
    (core::SHORTCUT_HELP, "Mod+/"),
    // As in Signal Desktop.
    (core::RECORD_VOICE_NOTE, "Mod+Shift+Y"),
    (core::QUICK_REPLY_OLDER, "Mod+Up"),
    (core::QUICK_REPLY_NEWER, "Mod+Down"),
    (core::QUICK_EDIT_OLDER, "Mod+Shift+Up"),
    (core::QUICK_EDIT_NEWER, "Mod+Shift+Down"),
    // As in browsers.
    (core::ZOOM_IN, "Mod+="),
    (core::ZOOM_OUT, "Mod+-"),
    (core::ZOOM_RESET, "Mod+0"),
];

/// Other ways of typing Zoom in: where plus is unshifted or on the numpad, and where it is
/// shifted.
pub const ZOOM_IN_ALIASES: [&str; 2] = ["Mod++", "Mod+Shift++"];

pub fn default_keybind(command: &str) -> Option<&'static str> {
    let found = DEFAULT_KEYBINDS.iter().find(|(id, _)| *id == command);
    found.map(|(_, keys)| *keys)
}
