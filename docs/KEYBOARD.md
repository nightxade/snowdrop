# Keyboard

`Mod` is **Ctrl** on Windows and Linux, **Cmd** on macOS. **Mod+/** shows the shortcut list, including
your changes.

## Default shortcuts

Change or remove these in **Settings → Keybinds** (Esc or Tab cancels, Backspace or Delete removes).
A plain letter, Enter or Space needs Ctrl, Alt or Cmd.

| Action                               | Keys                               |
| ------------------------------------ | ---------------------------------- |
| Quick switcher                       | Mod+K                              |
| New message                          | Mod+N (as in Signal Desktop)       |
| Previous / next conversation         | Alt+↑ / Alt+↓                      |
| Previous / next unread conversation  | Alt+Shift+↑ / Alt+Shift+↓          |
| Mark conversation read               | Esc (when the composer is empty)   |
| Toggle member list                   | Mod+Shift+M                        |
| Settings                             | Mod+,                              |
| Search in conversation               | Mod+F                              |
| Search all chats                     | Mod+Shift+F                        |
| Jump to latest                       | Shift+PageDown                     |
| Keyboard shortcuts                   | Mod+/                              |
| Record a voice message               | Mod+Shift+Y (as in Signal Desktop) |
| Reply to the previous / next message | Mod+↑ / Mod+↓                      |
| Edit your previous / next message    | Mod+Shift+↑ / Mod+Shift+↓          |
| Zoom in / out / back to 100%         | Mod+= / Mod+- / Mod+0              |

Zoom goes from 67% to 200% and works everywhere. **Mod++**, **Mod+Shift+=**, **Mod+wheel** and pinch also
zoom.

With no default key, but in the quick switcher (type `>`) and bindable: create a space, toggle compact
mode, toggle TUI layout, toggle desktop notifications, open plugins, themes, appearance or keybinds,
next or previous space, focus the composer or message list, open the command palette, sign out, and
one theme command per built-in theme.

## Everywhere

| Keys                       | Action                                            |
| -------------------------- | ------------------------------------------------- |
| Tab / Shift+Tab            | Move between regions (each list is one stop)      |
| Any character              | Start a message (not with Vim navigation keys on) |
| Esc                        | Close the top menu, popover or dialog             |
| Alt+T                      | Go to notifications (toasts); Esc goes back       |
| Shift+F10, Menu, Mod+Enter | Context menu of the focused item                  |

Shortcuts do not run behind an open dialog.

## Lists (rail, sidebar, members)

| Keys                       | Action                                |
| -------------------------- | ------------------------------------- |
| ↑ / ↓                      | Previous / next item                  |
| Home / End                 | First / last item                     |
| Enter / Space              | Open / activate                       |
| Shift+F10, Menu, Mod+Enter | Item menu (move, mute, pin, archive…) |

## Message list

| Keys                       | Action                                                                          |
| -------------------------- | ------------------------------------------------------------------------------- |
| ↑ / ↓                      | Previous / next message (↑ at the top loads older history)                      |
| Enter                      | Step into the message: Tab then reaches its controls (hover bar first)          |
| Esc                        | Step back out of the message                                                    |
| R                          | Reply                                                                           |
| E                          | Edit (your own message)                                                         |
| + (or =)                   | Add a reaction                                                                  |
| Delete                     | Delete: for everyone on your own messages, for you on others' (asks first)      |
| Mod+Shift+Delete           | The same delete without asking (Shift alone still asks; Backspace does nothing) |
| Mod+Shift+S                | Forward (Signal Desktop's shortcut): pick up to five chats, edit, send          |
| Mod+↑ / Mod+↓              | Reply to the previous / next message (see Composer)                             |
| Mod+Shift+↑ / Mod+Shift+↓  | Edit your previous / next message (see Composer)                                |
| Shift+F10, Menu, Mod+Enter | Message menu (copy, copy as Markdown, pin, …)                                   |

Click a quote, or press Enter on it, to jump to the original. Delete for everyone and Edit are not
offered where the chat or message does not allow them. Pin and unpin always ask first. Backspace
deletes nothing.

## Composer

| Keys                        | Action                                                                                                                       |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Enter                       | Send (Shift+Enter: new line; swap them in Settings → Behaviour)                                                              |
| ↑ in an empty composer      | Edit your last message (on the one already open in the editor: back to it, with what you typed)                              |
| Esc                         | Close suggestions → cancel the reply → mark read (when empty and unread) → leave the field for the message list (draft kept) |
| Esc (while recording)       | Cancel the voice message and return to the field (with Vim mode on too)                                                      |
| Mod+↑ / Mod+↓               | Quick reply: reply to the previous / next message (below)                                                                    |
| Mod+Shift+↑ / Mod+Shift+↓   | Quick edit: edit your previous / next message (below)                                                                        |
| Mod+B / Mod+I / Mod+Shift+X | Bold / italic / strikethrough the selection                                                                                  |
| `@`, `:`, `/`               | Suggest members, emoji and slash commands                                                                                    |
| ↑ / ↓, Tab or Enter, Esc    | Move through / accept / dismiss suggestions                                                                                  |

- **Quick reply:** Mod+↑ replies to the newest message, then older ones; Mod+↓ goes newer and, past the
  newest, cancels. Your typed text stays.
- **Quick edit:** Mod+Shift+↑ / ↓ does the same through your own editable messages. Text you typed in an
  editor is kept when you move away this way; Esc discards it.
- Both work from the composer, message list and inline editor, in Vim mode too.
- In the inline editor, Enter saves and Esc cancels.

## Search and other surfaces

| Where                          | Keys                                                                                                                    |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| Quick switcher (Mod+K)         | ↑ / ↓, Enter, Esc. Start with `>` commands, `@` people, `#` groups, `*` spaces; Backspace on an empty search removes it |
| Search this chat (Mod+F)       | Enter opens the newest match; ↓ into results, ↑ / ↓ between; Esc closes                                                 |
| Search all chats (Mod+Shift+F) | ↑ / ↓, Enter opens or jumps, Esc closes                                                                                 |
| Image viewer                   | ← / → previous and next, Esc closes                                                                                     |
| Settings                       | Esc closes; the search box covers every page                                                                            |
| Custom CSS editor              | Tab and Shift+Tab indent; Esc releases Tab                                                                              |

## Vim mode

Off by default: **Settings → Plugins → Vim Mode**. It has navigation keys (when you are not typing). The
composer stays as it is; its settings have **Modal editing in the composer** for that. Counts work (`5j`, `d2w`). Opening a chat focuses the
message list; `i` `a` `I` `A` `gi` go to the composer. Keys marked ◆ also work from the composer's
Normal mode.

### Navigation

| Keys                  | Action                                                                                                                                  |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `j` / `k`             | Next / previous message (from outside the list, the first press lands on its tab stop: the newest message, or the last one you were on) |
| `gg` / `G`            | First loaded message (and load older) / latest message (jump to latest)                                                                 |
| `Ctrl+d` / `Ctrl+u` ◆ | Half a page down / up (focus follows)                                                                                                   |
| `Ctrl+e` / `Ctrl+y` ◆ | Scroll one line down / up                                                                                                               |
| `zz`                  | Centre the focused message                                                                                                              |
| `J` / `K`             | Next / previous conversation (as Alt+↓ / Alt+↑)                                                                                         |
| `]u` / `[u` ◆         | Next / previous unread conversation                                                                                                     |
| `gt` / `gT` ◆         | Next / previous space                                                                                                                   |
| `i` `a` `I` `A`       | Focus the composer in Insert mode (`A` at the end, `I` at the start)                                                                    |
| `gi`                  | "Go to insert": the composer, caret at the end of the draft — from anywhere, not just the list                                          |
| `Esc`                 | Clear a pending sequence (otherwise the usual Esc: close popovers, mark read)                                                           |

### Focused message

| Keys | Action                                                                    |
| ---- | ------------------------------------------------------------------------- |
| `r`  | Reply (the composer opens in Insert mode)                                 |
| `e`  | Edit (your own)                                                           |
| `+`  | React                                                                     |
| `o`  | Open the first image/video in the lightbox, or jump to the quoted message |
| `yy` | Copy text                                                                 |
| `Y`  | Copy as Markdown                                                          |
| `dd` | Delete (always through the confirm dialog)                                |
| `p`  | Pin / unpin (asks first; when the connection supports pins)               |

### App

| Keys          | Action                                            |
| ------------- | ------------------------------------------------- |
| `/` ◆         | Search in conversation                            |
| `:` ◆         | Command palette (the quick switcher in `>` scope) |
| `?` ◆         | Keyboard shortcut sheet                           |
| `m`           | Toggle member list                                |
| `<leader>s` ◆ | Settings                                          |
| `<leader>k` ◆ | Quick switcher                                    |
| `<leader>n` ◆ | Toggle desktop notifications                      |
| `<leader>p` ◆ | Plugins                                           |

The leader is Space; you can change it to Comma, Backslash or Semicolon.

### Composer

With modal editing switched on, the composer starts in Insert mode (a setting). **Esc** or **Ctrl+[**
goes to Normal mode. In Normal mode **Enter sends** and Shift+Enter adds a line, whatever your send key
is; Esc cancels a reply, then on an empty draft marks the chat read and returns to the list. Suggestions
(`@` `:` `/`) appear in Insert mode only.

| Keys                            | Action                                                                                  |
| ------------------------------- | --------------------------------------------------------------------------------------- |
| `i` `a` `I` `A` `o` `O`         | Insert before / after / at line start / line end / new line below / above               |
| `h` `j` `k` `l`, arrows         | Left / down / up / right (`j`/`k` over logical lines; they stop at the first/last line) |
| `w` `b` `e` `W` `B` `E`         | Word motions (`W`… = whitespace-separated words)                                        |
| `0` `^` `$`                     | Line start / first non-blank / line end                                                 |
| `gg` `G`                        | First / last line (`3G`: line 3)                                                        |
| `f` `F` `t` `T` + char, `;` `,` | Find a character on the line, repeat / reverse                                          |
| `%`                             | Matching bracket                                                                        |
| `d` `c` `y` `>` `<` + motion    | Delete / change / yank / indent / outdent                                               |
| text objects                    | `iw aw iW aW i" a" i' a' i\` a\` i( a( ib i[ a[ i{ a{ iB i< a<`                         |
| `dd` `cc` `yy` `>>` `<<`        | Whole line(s)                                                                           |
| `D` `C` `Y`                     | Delete to end / change to end / yank line                                               |
| `x` `X` `s` `S` `r`char         | Delete char / char before, substitute char / line, replace                              |
| `~` `J`                         | Toggle case / join lines                                                                |
| `p` `P`                         | Put after / before                                                                      |
| `u` `Ctrl+r` `.`                | Undo / redo / repeat last change                                                        |
| `"+y`, `"*y`                    | Yank to the system clipboard too                                                        |
| `v` `V`                         | Visual / Visual Line mode                                                               |

**Visual mode:** motions and text objects extend the selection; `d` `x` `c` `s` `y` delete, change or
yank; `>` `<` indent; `~` `u` `U` change case; `r` replaces; `J` joins; `p` pastes over; `o` jumps to
the other end; Esc leaves.

**Not supported:** Ex commands, search within the draft (`/` searches the chat), marks, macros, named
registers, Visual Block, `"+p` (use Ctrl+V in Insert mode), rebinding Vim keys, and Vim keys in the
inline message editor.
