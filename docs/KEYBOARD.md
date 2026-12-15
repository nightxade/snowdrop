# Keyboard

Snowdrop is meant to be driven entirely from the keyboard. This page lists
everything: the default shortcuts (rebindable), the keys built into lists,
the composer and dialogs, and the optional **Vim mode** plugin.

`Mod` means **Ctrl** on Windows/Linux and **⌘** on macOS. Press
**Mod+/** at any time for the shortcut sheet; it reflects your own changes
(and Vim mode's keys while that plugin is on).

## Default shortcuts (rebindable)

Change or remove any of these in **Settings → Keybinds** (click a shortcut,
press the new keys; Esc or Tab cancels, Backspace or Delete removes it). A plain Enter, Space or
letter is refused (a short message says so): it would stop buttons activating and the typed
character starting a message; add Ctrl, Alt or Cmd.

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

**Zoom** steps through 67, 75, 80, 90, 100, 110, 125, 150, 175 and 200% (Settings → Appearance → Zoom is
the same list). The keys work everywhere: in the composer, over Settings and other dialogs, and in Vim
mode. **Mod++** and **Mod+Shift+=** also zoom in (other layouts, the numpad), unless you rebind Zoom in.
**Mod+wheel**, or a trackpad pinch, steps the zoom too. The new level shows briefly at the bottom of the window.

These have no default keys but are in the quick switcher (type `>`) and can
be bound in Settings → Keybinds: create a space, toggle compact mode, toggle
desktop notifications, open plugins / themes / appearance / keybinds,
**next / previous space** (focus in the sidebar or on the rail follows to the new space's list or
tile), **focus the composer**, **focus the message list**,
**open the command palette**, **sign out…** (also in the user panel's menu,
sidebar bottom-left, and Settings → Connection; docs/ENCRYPTION.md,
"Sign out"), and one **Theme: …** command per built-in theme (type `>theme`).

## Everywhere

- **Tab / Shift+Tab** move between regions; every list is a single tab stop.
- **Typing** a character while nothing text-like has focus starts a message
  in the composer (except with Vim mode's navigation keys on, where letters are
  commands; with only its composer editing on, the letter goes in at the end of
  the draft in Insert mode).
- **Esc** closes the topmost menu, popover or dialog first; dialogs return
  focus to whatever opened them.
- **Alt+T** moves focus into the toast list; **Esc** there returns focus to where it was before. When
  the focused toast expires or is dismissed, focus goes to the next toast, else back to where it was
  before, never the page. Focus that leaves the list another way (a shortcut, a click, Shift+Tab)
  stays where it went.
- A row that has focus and disappears (archived, deleted on the phone, a member
  removed) passes focus to the next row, else the one before; focus never falls
  to the page.
- While a dialog is open, the shortcuts above don't run: they would act on
  the app behind it. With a menu open (a dropdown, a context menu), a shortcut closes the menu
  first and then runs.
- A button that disables itself when you use it (Reset all, Save, Reset to defaults) keeps focus
  until you move away; inside Settings, a control that goes (a reset, the shortcut conflict
  prompt, Remove emoji, a plugin card filtered away) hands focus to the nearest control that stays.
- With the navigation drawer and the member drawer both open (narrow windows), a closing dialog
  returns focus inside the member drawer on top, not the drawer behind it.
- **Shift+F10**, the **Menu** key or **Mod+Enter** opens the context menu of
  the focused item (conversation, space, message, member, category). A member's **Profile** item
  opens the card with focus inside it.

## Lists (rail, sidebar, member list)

| Keys                       | Action                                |
| -------------------------- | ------------------------------------- |
| ↑ / ↓                      | Previous / next item                  |
| Home / End                 | First / last item                     |
| Enter / Space              | Open / activate                       |
| Shift+F10, Menu, Mod+Enter | Item menu (move, mute, pin, archive…) |

The sidebar is one tab stop: a row, or, when no row shows (every category collapsed with nothing
pinned, unread or open), the first section header, so a collapsed category can be expanded from the
keyboard. Section headers are otherwise reached with ↑ / ↓ from a row. Focus stays on the thing you
act on when it is replaced (a folder collapsing, a space filed into a folder, a chat moved to another
category) and goes to a neighbour when it leaves (a category deleted).

## Message list

The list is one tab stop (the newest message by default).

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

R, E, +, = and Delete are always the message's keys: when one is refused (E past the 24 hour
window says why; R or + in a chat you cannot write in; Delete on a failed message) nothing is typed
into the composer. In a chat that cannot send (a group you left, a blocked chat, an announcement
group) React, Edit, Pin and Delete for everyone are not offered on the bar, the menu or the keys.
Picking an emoji you already reacted with removes your reaction. Backspace on a message is still
the message's key (nothing is typed into the composer) but deletes nothing. Pin and Unpin always
ask first, from the menu, the touch sheet, the command and Vim's `p`: everyone in the chat sees a
pin at once.

Clicking a quoted message (or Enter on it) jumps to the original and focuses it.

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

**Quick reply and quick edit** work from the composer (in Vim mode's Insert and Normal mode too, and
with a reply or an edit already open), from the message list and from the inline editor; they are default
shortcuts, so they can be rebound under Settings → Keybinds. They do nothing in a dialog, a menu, a
picker, the switcher or search, or while a voice message is recording, and with Alt held (or the other
of Ctrl and Cmd) they don't match. In the composer they replace the field's own Mod+↑ / Mod+↓ (jump by
paragraph); Shift+↑ / Shift+↓ without Mod still select as usual.

- **Mod+↑** with no reply open starts replying to the newest message that can be replied to; each
  further **Mod+↑** moves the reply to the next older one and **Mod+↓** to the next newer one. **Mod+↓**
  past the newest cancels the reply (**Mod+↓** with no reply does nothing). Messages **R** refuses are
  skipped (system lines, deleted and failed messages, and every message in a chat you cannot write in,
  where the keys do nothing). **Mod+↑** at the oldest loaded message that can be replied to loads older
  history and stays there; press it again to continue. What you have typed stays and focus stays in the
  composer (from the message list, focus goes to the composer, as with R). The message is scrolled into
  view when it is off screen, and gets the same "replying to" bar and mark R gives.
- **Mod+Shift+↑** with no edit open starts editing your newest message that can be edited (the rules of
  **E**: 24 hours, has text, ten edits, note-to-self exempt); each further press moves the edit to your
  next older or, with **Mod+Shift+↓**, newer editable message, and **Mod+Shift+↓** past the newest closes
  the edit. **Mod+Shift+↑** at the oldest stays there. Moving off an edit with typed text, or closing it
  this way, keeps that text for when the message is edited again (unlike Esc, which cancels the edit and
  drops it). Closing from the inline editor sends focus to the composer, or to the message list with Vim
  mode's navigation keys on.
- In Vim mode both pairs work in Insert and Normal mode and never change the mode; they are not Vim
  keys there. From the message list with Vim's navigation keys on they work too.

The composer's buttons all sit to the right of the field: Stickers, Emoji and
**More options** (⋯) last. More options opens a menu with **Upload a file**,
**Poll** (groups only) and **Voice message** (shown while there is nothing to
send, with its Mod+Shift+Y shortcut beside it); the menu is a normal one
(↑ / ↓, Enter, Esc). Files can still be dragged or pasted into the field.

Inline message editor: Enter saves (same send-key setting), Esc cancels. Either way focus goes to the
composer (with Vim's navigation keys on, to the message list). Text typed in an editor is kept if you
switch chats or start editing another message, and come back.

## Quick switcher (Mod+K)

Type to search conversations, spaces and commands. Prefixes scope the
search: `>` commands, `@` direct messages, `#` groups, `*` spaces
(Backspace on an empty scoped query removes the scope). ↑ / ↓ move, Enter
opens, Esc closes.

## Search panel (Mod+F)

Enter opens the newest match; ↓ moves from the field into the results and
↑ / ↓ between them (↑ on the first goes back to the field). Esc closes the panel from anywhere in it
(text in the field included) and from the message Enter jumped to; focus goes to the composer (to the
message list in Vim mode, as after its close button).

## Search all chats (Mod+Shift+F)

Chats and people by name, then matching messages from every conversation
(history stored on this device). ↑ / ↓ move, Enter opens the chat or jumps to
the message, Esc closes. Signal Desktop puts this on Mod+F and the in-chat
search on Mod+Shift+F; Snowdrop keeps Mod+F for the open chat.

## Dialogs and other surfaces

- **Lightbox:** ← / → previous / next image, Esc closes.
- **Settings:** Esc closes; the search box filters every page.
- **Custom CSS editor:** Tab indents (two spaces), Shift+Tab outdents, Esc
  releases Tab so it moves focus again (the next Esc closes Settings).

---

## Vim mode

A built-in plugin, **off by default**. Turn it on in **Settings → Plugins →
Vim Mode** (or `>` in the quick switcher → _Open plugins_). A toast confirms
it once: _"Vim mode on — Esc for Normal mode, ? for keys"_.

Vim mode has two halves, each can be switched off in the plugin's settings:

1. **Navigation keys** — active whenever focus is _not_ in a text field
   (on the message list, a message, or nothing in particular) and from the
   composer's Normal mode for the app-level keys marked ◆ below. `i` `a` `I`
   `A` and `gi` also work from any other focusable control — a sidebar row,
   a rail tile, a header button — so you can always get to the composer.
2. **Modal editing in the composer** — Normal, Insert, Visual and Visual
   Line modes in the message box.

Opening a conversation — a sidebar click, `J`/`K`, `]u`/`[u`, `gt`/`gT`, the
switcher, a notification — always lands on the message list, never the
composer; the "Focus the message box when opening a conversation" setting
(Settings → Behaviour) is ignored. Use `i` `a` `I` `A` or `gi` to type.
Stepping from a focused sidebar row with `J`/`K` is the one exception: focus
follows to the new row instead, so you can keep stepping.

Counts work everywhere they make sense: `5j`, `3J`, `d2w`, `3x`, `2u`.
Multi-key sequences (`gg`, `]u`, `dd`, the leader) wait for the next key
for the _sequence timeout_ (default 1000 ms, adjustable); Esc clears them.
The keys typed so far show in the composer's mode pill, like Vim's showcmd.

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

The **leader** is Space by default (Comma, Backslash or Semicolon in the
plugin settings). Space stays native (scrolling) when it isn't the leader.
Other unmapped letters do nothing while Vim mode is on.

### Composer

The composer starts in **Insert mode** (setting: _Start the composer in
Insert mode_, on by default), so typing works as usual: suggestions, IME,
spellcheck and native undo are untouched. **Esc** or **Ctrl+[** switches to
Normal mode.

- **Normal mode:** **Enter sends** and **Shift+Enter** makes a new line, whatever the send-key
  setting says. **Esc** runs the composer's own Escape:
  it cancels a reply first; on an empty draft it marks the conversation read
  **and returns focus to the message list** (in Vim mode that move belongs to
  Normal-mode Esc, so a first Esc in Insert mode never marks anything read).
- **Suggestions** (`@` `:` `/`) appear only in Insert mode. While the list is
  open it owns Esc and the arrows, so Esc closes it and keeps you in Insert.
- **Quick reply / quick edit** (**Mod+↑ / Mod+↓**, **Mod+Shift+↑ / Mod+Shift+↓**, see Composer above)
  work in Insert and Normal mode alike and leave the mode as it is.
- **Mode pill:** `INSERT` (quiet), `NORMAL` (accent), `VISUAL` / `V-LINE`
  (highlight), inside the field next to the emoji button. The field's
  accessible description is the current mode ("Vim: Normal mode"), so it is
  read with the field on focus; mode changes are also announced politely.
- **IME input outside Insert mode** (Japanese, Chinese, Korean…): starting a
  composition switches to Insert mode at the cursor first, so the composed
  text is inserted rather than replacing the character under the block
  cursor, and it is one undo step (repeatable with `.`).
- **Counts on app keys** (`5J`, `3]u`) run one after another, each waiting
  for the previous one to finish.
- **Block cursor:** Normal and Visual modes always show an accent block one
  character cell wide, with the character drawn in the on-accent colour. It
  stays a block where there's no character under it (an empty composer, a
  blank line, the end of a line in Visual mode): an empty cell is 1ch wide.
  Visual modes keep the selection highlight and put the block on the moving
  end. Insert mode gets the native thin caret back. While the composer is
  unfocused the block turns hollow. It blinks (solid while moving) unless
  reduced motion is on, then it stays solid. Clicking moves the cursor;
  dragging a selection in Normal mode enters Visual mode.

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

**Visual mode:** motions and text objects extend the selection; `d` `x`
`c` `s` `y` delete / change / yank it, `>` `<` indent, `~` `u` `U` change
case, `r`char replaces, `J` joins, `p` replaces it with the register, `o`
jumps to the other end, `v` / `V` switch or leave, Esc leaves.

**Notes.** "Characters" are grapheme clusters: a ZWJ emoji family or a flag
is one character for `h` `l` `x` `r`. There is one unnamed register (shared
by `y` `d` `c` `x` `p`); it reaches the system clipboard only through `"+`
or `"*`. `u` uses Vim mode's own undo history (one step per change, a change
plus the text typed after it is one step); edits still go through the
browser, so native undo keeps working in Insert mode. Each conversation's
composer keeps its own mode and history for the session.

**Not supported:** Ex commands, search inside the draft (`/` opens the
conversation search instead), marks, macros, named registers (`"a` acts like
the unnamed one), Visual Block mode, `"+p` (paste with Ctrl+V in Insert
mode), rebinding individual Vim keys (the full list is read-only under
**Settings → From plugins → Vim keys**; the leader is configurable), and
Vim keys inside the inline message editor (it stays a normal text field: Esc
cancels the edit, emptied or not).
