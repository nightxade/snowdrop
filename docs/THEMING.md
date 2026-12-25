# Theming

Colours, sizes, shadows and durations are CSS variables named `--snowdrop-<token>`. A theme overrides
some of them (and may add CSS). Custom CSS is your own stylesheet on top, and beats themes and plugins.

- Theme, accent colour, font size, zoom and layout: **Settings → Appearance**.
- Import and export themes: **Settings → Themes**.
- Your own CSS: **Settings → Custom CSS**.

## Built-in themes

Dusk (default), Midnight (black), Linen (light) and High Contrast, plus 19 ported palettes: Rosé Pine
(3), Catppuccin (4), Gruvbox (2), Nord, Everforest (2), Tokyo Night (3), Dracula and Kanagawa (3). Text
contrast is at least 4.5:1 in all of them.

## Tokens

| Group       | Tokens                                                                                                                                                                                                                                                                                                                                                              |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Surfaces    | `bg-rail` `bg-sidebar` `bg-chat` `bg-elevated` `bg-floating` `bg-input` `bg-hover` `bg-active` `bg-selected` `bg-overlay` `border` `border-strong`                                                                                                                                                                                                                  |
| Text        | `text` `text-strong` `text-muted` `text-faint` `text-on-accent` `text-on-avatar` `text-on-danger` `text-link`                                                                                                                                                                                                                                                       |
| Accent      | `accent` `accent-hover` `accent-active` `accent-soft` `accent-text`                                                                                                                                                                                                                                                                                                 |
| Status      | `danger` `danger-strong` `danger-soft` `success` `warning` `info`                                                                                                                                                                                                                                                                                                   |
| Messages    | `mention-bg` `mention-bar` `mention-pill-bg` `mention-pill-text` `code-bg` `spoiler-bg` `highlight-bg` `focus-ring` `scrollbar-thumb`                                                                                                                                                                                                                               |
| Avatar hues | `avatar-1` `avatar-2` `avatar-3` `avatar-4` `avatar-5` `avatar-6` `avatar-7` `avatar-8` `avatar-9` `avatar-10` `avatar-11` `avatar-12`                                                                                                                                                                                                                              |
| Spacing     | `space-0` `space-1` `space-2` `space-3` `space-4` `space-5` `space-6` `space-7` `space-8` `space-9`                                                                                                                                                                                                                                                                 |
| Radii       | `radius-2xs` `radius-xs` `radius-tile` `radius-sm` `radius-md` `radius-lg` `radius-full`                                                                                                                                                                                                                                                                            |
| Layout      | `rail-width` `sidebar-width` `members-width` `header-height` `tile-size`                                                                                                                                                                                                                                                                                            |
| TUI panes   | `pane-border` `pane-border-focus` `pane-radius` `pane-title-color` `tui-gap` `tui-pad-x` `tui-pad-y` `tui-row` `tui-type-scale`                                                                                                                                                                                                                                     |
| Fonts       | `font-sans` `font-mono` `font-scale` `font-size-xs` `font-size-sm` `font-size-ui` `font-size-message` `font-size-header` `font-size-title` `font-size-display` `font-size-hero` `font-size-emoji-sm` `font-size-emoji` `line-height-message` `line-height-ui` `font-weight-regular` `font-weight-medium` `font-weight-semibold` `font-weight-bold` `tracking-label` |
| Shadows     | `shadow-menu` `shadow-popout` `shadow-modal`                                                                                                                                                                                                                                                                                                                        |
| Motion      | `ease` `duration-fast` `duration-base` `duration-slow`                                                                                                                                                                                                                                                                                                              |
| Other       | `saturation` `zoom` `qr-ink` `qr-paper`                                                                                                                                                                                                                                                                                                                             |

Default values are in [tokens.css](../src/ui/styles/tokens.css). `accent-text`, `font-scale`, `zoom` and
`saturation` are set by the app, so themes cannot set them. Picking an accent colour recalculates the
accent, mention and focus-ring tokens. Use `accent-text` for accent-coloured text, and hex values for
`accent` and surfaces so it can be calculated.

## Theme files

```json
{
  "name": "Seaglass",
  "kind": "dark",
  "tokens": { "bg-chat": "#132226", "text": "#e2eeee", "accent": "#3fb8a6" },
  "css": "[data-snowdrop='message'][data-mention] { box-shadow: inset 2px 0 0 var(--snowdrop-accent); }"
}
```

| Field    | Notes                                                                                         |
| -------- | --------------------------------------------------------------------------------------------- |
| `name`   | Required, up to 40 characters                                                                 |
| `tokens` | Required (may be empty). Names with or without `--snowdrop-`. Unset tokens keep Dusk's values |
| `id`     | Optional: lower-case letters, digits, dashes, up to 48. Built-in ids are reserved             |
| `kind`   | `dark` (default) or `light`                                                                   |
| `css`    | Optional, up to 100 kB                                                                        |

Files are limited to 200 kB. A file with unknown tokens or invalid values is rejected with a list of
problems. Token values may not contain `url(` and similar, `;`, braces, `@`, backslashes or comments. An
imported theme applies for 10 seconds with a "Keep this theme?" bar and reverts unless you keep it. A
light theme should set surfaces, borders and text.

On the desktop, every `*.json` in `~/.config/snowdrop/themes/` is a theme and `custom.css` beside it is
the Custom CSS; changes apply live.

## Match your wallpaper

On the desktop, Snowdrop can take its colours from your wallpaper and change with it, without a restart.

- **HyDE (wallbash):** copy one file and pick the Wallbash theme: [guide](integrations/hyde/README.md).
- **pywal:** copy one file, link another and pick the Pywal theme: [guide](integrations/pywal/README.md).
- **matugen and similar:** there is no ready-made template. Have the tool write a [theme file](#theme-files) into
  `~/.config/snowdrop/themes/`, or link one there, then pick it in **Settings → Appearance**. Snowdrop follows every
  later change to the file.

## Custom CSS

```css
[data-snowdrop='message'] {
  padding-block: 4px;
}
:root {
  --snowdrop-mention-bg: rgba(95, 191, 159, 0.06);
}
```

Class names change between builds. Target the hooks below.

**Regions: `[data-snowdrop='…']`.** Every value used in the app:

| Hook                    | Element                                                                                                     |
| ----------------------- | ----------------------------------------------------------------------------------------------------------- |
| `app`                   | The whole shell                                                                                             |
| `demo-banner`           | Persistent demo-mode banner above the shell                                                                 |
| `pane-area`             | TUI shell: the rail/sidebar/chat row of panes                                                               |
| `rail`                  | Spaces rail                                                                                                 |
| `drawer`                | Rail + sidebar slide-over on narrow screens                                                                 |
| `status-line`           | TUI shell status line at the bottom of the window                                                           |
| `sidebar`               | Conversation sidebar                                                                                        |
| `sidebar-header`        | Sidebar title bar                                                                                           |
| `conversation-list`     | Conversation list                                                                                           |
| `conversation-row`      | One conversation in the sidebar                                                                             |
| `section-header`        | Sidebar section / category header                                                                           |
| `user-panel`            | Your profile at the bottom of the sidebar                                                                   |
| `chat`                  | Chat column                                                                                                 |
| `chat-title-tag`        | TUI shell: the chat pane border's title (the open conversation)                                             |
| `chat-header`           | Chat title bar                                                                                              |
| `member-toggle`         | Member-list button in the chat header                                                                       |
| `connection-banner`     | Connection-problem banner above the chat                                                                    |
| `message-pane`          | Message area                                                                                                |
| `message-log`           | The message list                                                                                            |
| `conversation-intro`    | "Beginning of your conversation" block                                                                      |
| `history-skeleton`      | Loading placeholder rows                                                                                    |
| `day-divider`           | The date rule between days of messages                                                                      |
| `message`               | One message row (see attributes below)                                                                      |
| `message-body`          | The text of a message                                                                                       |
| `message-author`        | The author-name button in a message row                                                                     |
| `message-time`          | A message row's timestamp (has data-variant)                                                                |
| `message-status`        | Delivery/read mark after an outgoing message's meta (has data-status)                                       |
| `message-content`       | The name + body + trailing content of a message row                                                         |
| `message-quote`         | A message row's reply-to quote                                                                              |
| `sticker`               | A sticker message's image, placeholder or fallback chip                                                     |
| `poll`                  | A poll message's card: question, options and votes (has data-ended)                                         |
| `hover-bar`             | Message hover actions                                                                                       |
| `message-action-sheet`  | Long-press action sheet (touch)                                                                             |
| `system-message`        | Joined / renamed / timer lines                                                                              |
| `new-divider`           | The "New" line at the first unread message                                                                  |
| `new-messages-bar`      | "N new messages since …" bar                                                                                |
| `jump-to-present`       | Jump-to-present pill                                                                                        |
| `composer`              | Message composer                                                                                            |
| `composer-input`        | The composer's textarea                                                                                     |
| `message-request`       | Stands in for the composer on a message request, a blocked chat, a left group or an announcement-only group |
| `attachment-tray`       | Attachments waiting to be sent                                                                              |
| `reply-bar`             | "Replying to …" bar                                                                                         |
| `composer-link-preview` | The composer's own link-preview card                                                                        |
| `autocomplete`          | @ / : / slash suggestions                                                                                   |
| `sticker-picker`        | The composer's sticker picker (grid, header and pack tabs)                                                  |
| `sticker-cell`          | One sticker button in the picker's grid                                                                     |
| `sticker-pack`          | The sticker pack dialog opened from a received sticker                                                      |
| `poll-create`           | The form in the New poll dialog                                                                             |
| `forward-preview`       | The message being forwarded, at the top of the Forward dialog                                               |
| `custom-emoji-card`     | The “add to my emoji” card for an emoji someone else sent                                                   |
| `typing-line`           | "… is typing" strip                                                                                         |
| `drop-overlay`          | Drag-and-drop overlay                                                                                       |
| `search-panel`          | In-conversation search results                                                                              |
| `gallery-panel`         | The "Media, files & links" panel beside the conversation                                                    |
| `gallery-toggle`        | Media, files & links button in the chat header                                                              |
| `members`               | Member list                                                                                                 |
| `member-row`            | One member                                                                                                  |
| `pending-row`           | One person invited to, or asking to join, the group                                                         |
| `settings`              | Settings screen                                                                                             |
| `plugin-card`           | A plugin in Settings → Plugins                                                                              |
| `plugin-safe-mode`      | "Off in safe mode" on an enabled plugin's card                                                              |
| `welcome`               | Welcome / connection setup screens                                                                          |
| `link-device`           | Device-linking screen                                                                                       |
| `relink`                | Link again screen                                                                                           |
| `storage-setup`         | "Protect your data" encrypted-storage setup screen                                                          |
| `recovery-key`          | Recovery-key suggestion / creation screen                                                                   |
| `unlock`                | Encrypted-storage unlock screen                                                                             |
| `storage-unavailable`   | Encrypted-storage unavailable screen                                                                        |
| `restart-required`      | Restart-Snowdrop-to-finish screen, after an erase                                                           |
| `app-error`             | App-level error boundary's fallback card                                                                    |
| `area-error`            | In-place fallback when one area (chat, sidebar, a settings page) fails to render                            |
| `note-badge`            | Pronoun & Notes Badge plugin's badge                                                                        |
| `zoom-notice`           | The brief percentage shown after a zoom key (Ctrl+=, Ctrl+-, Ctrl+0)                                        |
| `vim-mode`              | Vim Mode plugin's mode pill                                                                                 |
| `vim-caret`             | Vim Mode plugin's block cursor                                                                              |
| `vim-caret-layer`       | Clipping layer that holds the block cursor                                                                  |

**Attributes:**

| Selector                                  | Attributes                                                                                                                           |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `[data-snowdrop='message']`               | `data-compact`, `data-continuation`, `data-mention`, `data-oneline`                                                                  |
| `[data-snowdrop='message-time']`          | `data-variant`: `header`, `gutter`, `compact`                                                                                        |
| `[data-snowdrop='message-status']`        | `data-status`: `pending`, `sent`, `delivered`, `read`                                                                                |
| `[data-snowdrop='poll']`                  | `data-ended`                                                                                                                         |
| `[data-snowdrop='message-request']`       | `data-state`: `request`, `blocked`, `announcement`, `left`                                                                           |
| Sidebar rows                              | `data-conversation-id`, `data-request`, `data-blocked`                                                                               |
| Icon buttons                              | `data-icon-button`                                                                                                                   |
| `[data-snowdrop='vim-mode']`, `vim-caret` | `data-vim-mode`; caret also `data-focused`                                                                                           |
| `<html>`                                  | `data-theme`, `data-theme-kind`, `data-shell="tui"`, `data-reduced-motion`, `data-saturation-adjusted`, `data-focus`, `data-targets` |

The Vim cursor colours are `--snowdrop-vim-caret` and `--snowdrop-vim-caret-text`. Plugin slots are
`[data-slot='…']`: `message.decorations`, `message.accessories`, `composer.accessories`,
`chat.header.buttons`, `status.items`.

## TUI layout

**Settings → Appearance → Layout: TUI** draws a terminal-style layout in the same colours. The `pane-*`
and `tui-*` tokens style it; `tui-type-scale` makes all its text bigger or smaller.

## No remote content

CSS and themes cannot load anything from the network. `@import` is removed, as is any declaration that
points to a remote URL (`data:` and `blob:` are kept), and the app's Content-Security-Policy blocks
remote requests as well.

## Safe mode

If a theme or CSS makes the app unusable, start with `snowdrop --safe` (desktop, after quitting) or add
`?safe=1` to the URL (browser). Imported themes, Custom CSS and plugins are skipped; nothing is changed,
so you can fix it in Settings.
