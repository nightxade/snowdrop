//! The stable `[data-snowdrop='…']` hooks Custom CSS and themes can target. Natively each is the
//! widget class `sd-<hook>`.

/// Hook name and the element it marks.
pub const STYLE_HOOKS: &[(&str, &str)] = &[
    ("app", "The whole shell"),
    ("demo-banner", "Persistent demo-mode banner above the shell"),
    ("pane-area", "TUI shell: the rail/sidebar/chat row of panes"),
    ("rail", "Spaces rail"),
    ("drawer", "Rail + sidebar slide-over on narrow screens"),
    (
        "status-line",
        "TUI shell status line at the bottom of the window",
    ),
    ("sidebar", "Conversation sidebar"),
    ("sidebar-header", "Sidebar title bar"),
    ("conversation-list", "Conversation list"),
    ("conversation-row", "One conversation in the sidebar"),
    ("section-header", "Sidebar section / category header"),
    ("user-panel", "Your profile at the bottom of the sidebar"),
    ("chat", "Chat column"),
    (
        "chat-title-tag",
        "TUI shell: the chat pane border’s title (the open conversation)",
    ),
    ("chat-header", "Chat title bar"),
    ("member-toggle", "Member-list button in the chat header"),
    (
        "connection-banner",
        "Connection-problem banner above the chat",
    ),
    ("message-pane", "Message area"),
    ("message-log", "The message list"),
    (
        "conversation-intro",
        "“Beginning of your conversation” block",
    ),
    ("history-skeleton", "Loading placeholder rows"),
    ("day-divider", "The date rule between days of messages"),
    (
        "message",
        "One message row (has data-oneline in the TUI shell, data-continuation, data-mention)",
    ),
    ("message-body", "The text of a message"),
    ("message-author", "The author-name button in a message row"),
    (
        "message-time",
        "A message row’s timestamp (has data-variant)",
    ),
    (
        "message-status",
        "Delivery/read mark after an outgoing message’s meta (has data-status)",
    ),
    (
        "message-content",
        "The name + body + trailing content of a message row",
    ),
    ("message-quote", "A message row’s reply-to quote"),
    (
        "sticker",
        "A sticker message’s image, placeholder or fallback chip",
    ),
    (
        "poll",
        "A poll message’s card: question, options and votes (has data-ended)",
    ),
    ("hover-bar", "Message hover actions"),
    ("message-action-sheet", "Long-press action sheet (touch)"),
    ("system-message", "Joined / renamed / timer lines"),
    ("new-divider", "The “New” line at the first unread message"),
    ("new-messages-bar", "“N new messages since …” bar"),
    ("jump-to-present", "Jump-to-present pill"),
    ("composer", "Message composer"),
    ("composer-input", "The composer’s textarea"),
    (
        "message-request",
        "The bar that stands in for the composer on a message request, a blocked chat, a left group or an announcement-only group",
    ),
    ("attachment-tray", "Attachments waiting to be sent"),
    ("reply-bar", "“Replying to …” bar"),
    (
        "composer-link-preview",
        "The composer’s own link-preview card",
    ),
    ("autocomplete", "@ / : / slash suggestions"),
    (
        "sticker-picker",
        "The composer’s sticker picker (grid, header and pack tabs)",
    ),
    ("sticker-cell", "One sticker button in the picker’s grid"),
    (
        "sticker-pack",
        "The sticker pack dialog opened from a received sticker",
    ),
    ("poll-create", "The form in the New poll dialog"),
    (
        "forward-preview",
        "The message being forwarded, at the top of the Forward dialog",
    ),
    (
        "custom-emoji-card",
        "The “add to my emoji” card for an emoji someone else sent",
    ),
    ("typing-line", "“… is typing” strip"),
    ("drop-overlay", "Drag-and-drop overlay"),
    ("search-panel", "In-conversation search results"),
    (
        "gallery-panel",
        "The “Media, files & links” panel beside the conversation",
    ),
    (
        "gallery-toggle",
        "Media, files & links button in the chat header",
    ),
    ("members", "Member list"),
    ("member-row", "One member"),
    (
        "pending-row",
        "One person invited to, or asking to join, the group",
    ),
    ("settings", "Settings screen"),
    ("plugin-card", "A plugin in Settings → Plugins"),
    (
        "plugin-safe-mode",
        "\"Off in safe mode\" on an enabled plugin's card",
    ),
    ("welcome", "Welcome / connection setup screens"),
    ("link-device", "Device-linking screen"),
    ("relink", "Link again screen"),
    (
        "storage-setup",
        "\"Protect your data\" encrypted-storage setup screen",
    ),
    ("recovery-key", "Recovery-key suggestion / creation screen"),
    ("unlock", "Encrypted-storage unlock screen"),
    (
        "storage-unavailable",
        "Encrypted-storage unavailable screen",
    ),
    (
        "restart-required",
        "Restart-Snowdrop-to-finish screen, after an erase",
    ),
    ("app-error", "App-level error boundary’s fallback card"),
    (
        "area-error",
        "In-place fallback when one area (chat, sidebar, a settings page) fails to render",
    ),
    ("note-badge", "Pronoun & Notes Badge plugin’s badge"),
    (
        "zoom-notice",
        "The brief percentage shown after a zoom key (Ctrl+=, Ctrl+-, Ctrl+0)",
    ),
    ("vim-mode", "Vim Mode plugin’s mode pill"),
    (
        "vim-caret",
        "Vim Mode plugin’s block cursor (has data-vim-mode, data-focused)",
    ),
    (
        "vim-caret-layer",
        "The clipping layer over the composer field that holds the block cursor",
    ),
];
