# Where the native app and the TypeScript differ

Everything not listed here is meant to behave the same. Add to it when porting shows something new.

## Kept, though it looks wrong

These are in both. Changing one is a decision of its own.

- **Rail**: a direct chat filed in a muted space still lights Home, though its own row shows no dot.
- **Safety**: a message that could not be decrypted names its sender as signal-cli does, without looking up who that is.
- **History**: one malformed number fails a whole archive page or directory. Group descriptions from the archive keep
  their bidirectional control characters.
- **Contacts**: an empty nickname shows as no name.
- **Requests**: an answer without a person is addressed to `dm:`.
- **Groups**: a group update that comes while the one before it is being applied can announce the earlier change twice.
- **Errors**: an unreadable answer to an edit, reaction or delete counts as "not sent", though it may have happened.
- **Sending**: a chat deleted in the instant before a message gets its number does not stop that message. Deleting asks
  first, so this cannot be hit by hand. A failure reason stays on a message until it is sent.
- **Import**: if refreshing a chat fails after its last page, the chat counts as done and the error is not reported. The
  count of imported messages includes pages that were taken twice.

## Better in Rust

- An unsent message that is edited sends the custom emoji of its new text; the TypeScript sends those of the old one.
- What a retry is to send is saved even if the message is not on screen.
- A message that could not be deleted on this device says so.
- A failed delete brings back which of a message's files could not be shown.
- A chat deleted while a message to it goes out keeps nothing of that message; in the TypeScript its row can stay.
- A message that was sent but could not be recorded counts as sent for everything that listens.
- Clearing the history stops an import at once, and a load that is no longer wanted drops its request.
- An edit of `config.json` made outside, in the instant before a change in the app is written, no longer undoes that
  change. A bad config file that the app has written over since is not reported.
- While old messages arrive, everything in the sidebar holds still from the same moment. In the TypeScript a row first
  shown meanwhile, after a change of space, holds what it finds then, and disagrees with its tile. Stepping through the
  chats also follows the held list when the sidebar is hidden.
- When signal-cli stops while starting, the message always has its reason. The TypeScript app's shell can leave it out when
  a request comes just as signal-cli exits, or when it was started again at once.

## Different by design

- Pictures and files are bytes, not object URLs. Dropping a future replaces abort signals.
- An external daemon counts as connected once its stream is open, not already when it was asked for.
- The transport retries the event stream, not the adapter. A connect that fails shows as an error, one that was called
  off as offline.
- Sticker packs are sorted by their title in lower case, not by the rules of the user's language.
- Retry after signing out connects again; in the TypeScript it does nothing. No button leads there.
- What is on screen at once, such as the badge, close-to-tray and the focus after a change of space, is the window's
  business. The look needs no copy for the time before unlocking: `config.json` can be read then.
- Data from before records had an account is moved by the import (N7), not at each start.
- Linux only: no Mac shortcuts, and no warning about shortcuts a browser keeps for itself.
- A click outside an open menu only closes it. On the web, one outside a right-click menu also does what it would do.
- What the emoji picker finds is shown from the top; on the web the grid stays scrolled as it was. Which emoji can be
  drawn is asked of the fonts here, so a newer or older font shows more or fewer.
- Pictures are decoded by Rust code alone (`crates/pictures`), within limits, since strangers send them. AVIF is not
  among them yet: such a picture says that it can't be displayed.
- A file is saved to the downloads folder under its own name, without what would lead out of the folder or hide the
  file, and with a number if the name is taken. If that fails, a toast says so.
- In the viewer, a stranger's picture that was not let in yet says so and offers the download. On the web it says that
  it is loading, for ever.
- A picture just sent stays on show as it is; on the web it is read back from the copy that was kept.
- A video has the app's own controls, not the web engine's. A click on it pauses it; the arrows go 5 seconds while it
  has the focus. A file without a picture in it can't be displayed; on the web it loads for ever.
- When a voice note ends, the next one of a stranger's does not start before the user has let it in; on the web it is
  fetched. The waveform is drawn for any note up to 15 minutes, however large. A sound file has the app's own controls.
- The bars of a poll jump to their new length; on the web they glide.
- An edit that is saved late no longer closes the editor the user opened on another message meanwhile.
- "@Sam" picked from the list stays a mention when more is typed after it, even where that spells another name.
- When a request can't be deleted, its dialog says so and stays open; on the web the dialog closes and the bar says it.
- Toasts stand in a plain column, not in a pile that opens under the pointer.
- There is no title bar. The tooltips are GTK's.
- The list of the quick switcher takes up to 52% of the window however long it is; on the web a very long one stops at
  380 px.
- "Block" on a person's card is red, as the web's own rule for it says; there another rule wins.
- The sheet of shortcuts scrolls with the arrow keys from the start; on the web only after Tab.
- In the list of chats a space can have, the headings scroll along with the rows.
- A name can have 40 characters; on the web an emoji counts as two or more of them.
- Text can be selected within one message, not across several: each message is a widget of its own. Copying leaves out
  what a spoiler hides.
- Letters are drawn without hinting, unless the desktop has font settings of its own: GTK cuts the tops off small
  hinted ones.
- Sent pictures are kept as small JPEG copies, or PNG where they are see-through, not WebP.
- With no tray running, closing the window ends the program. The TypeScript only asks whether the library for an icon is
  installed, and hides a window that no icon can bring back.
- Notifications: the TypeScript on Linux asks for no permission, and clicking a notification does nothing. So here, too.
- Esc that stops a recording always takes the keyboard to it. On the web that is so only from the recorder.
- A voice note that was just recorded is kept if the message it answers is gone; on the web it is lost. The waveform of
  one that was sent is worked out from the file again.
- Forwarding: a failed copy left in a chat is replaced by the next try, also after a try that stopped early.
- Narrow windows: the panels over the chat slide in, but close at once; a profile stays a card instead of a sheet from
  below.
- Vim mode: an empty line at the end of what `V` selected is deleted, changed or replaced with the rest; on the web it
  is left out.
- Keyword Alerts: the word is underlined with a line, not dots, which Pango does not have; and in every message that has
  it, not only in one with a name above it.
- A slash command that sends text keeps the mentions in it also where a name has characters that Markdown uses.
- Vim mode: in Normal mode a key never reaches an input method, so it can't begin a word there by itself; only what it
  puts together from dead keys begins Insert mode.
- In the quick switcher a space can be typed after `>`, `@`, `#` or `*`. In the current app the field drops it.
- Asking whether to reset a group's link takes the place of the link in the same dialog. On the web it is a dialog of its
  own, a little narrower.
- The choices of a group's permissions open as a list of GTK's. With the keyboard on one the arrows don't change it
  without opening it.
- Settings: any other accent colour is picked in GTK's colour dialog, and takes effect when that is confirmed. The web's
  picker changes the colour while it is dragged.
- Settings, Keybinds: no hint that the browser keeps a shortcut for itself, as there is no browser.
- Settings, Notifications: no step that asks for permission, as the desktop needs none.
- Settings, Plugins: no "failed to start" state, as the plugins are part of the program and starting one cannot fail.
  The question whether to reset a plugin's settings takes the place of its dialog while it is asked.
- Settings, My profile: "Saving…" is still there after a look at another page.
- Settings, Privacy & security: what stays on this device is said for a desktop app only, not for a browser.
- Settings, Custom CSS: what GTK has no counterpart for is listed below the editor, and likewise after a theme is
  imported. After Esc, Shift+Tab leaves the editor backwards; the TypeScript indents instead. Going back to the CSS
  that was kept can be undone with Ctrl+Z. The bar that asks whether to keep a look is always dark.
- Settings, Encryption: the recovery key is one text with dashes, not a box for each group. Copying it cannot fail, so
  nothing is said about that.
- Settings, Data & storage: how far an export is can still be seen after a look at another page, and room is also counted
  in TB.
- Settings, Connection: "Re-download" shows how it went also after a look at another page, and what is changed but not
  applied stays there too. No address of a proxy and no "Disconnect", which are for the browser only.
- Settings, About: the packages are those of the native app, and no file with all licence texts is linked yet.
- Setting up and unlocking: a failure to read or write is not said to be signal-cli's. A recovery key that could not be
  saved as a file is told below it, not in a corner of the window.
- Linking and downloading: a failure to save a choice is told on the screen where it was made, and one to leave the demo
  through its strip in a corner of the window; the web app says neither. If signal-cli was downloaded but does not
  start, the reason is told by its kind and not guessed from its text.
- The boxed layout: the chat's name is in the border only, so it cannot be reached with Tab.
  Its panes are up to a tenth wider and fit names like "Mireille Tanaka": their widths are in letters, which WebKitGTK
  takes to be a whole pixel wide each. The spaces show their unread counts, which have no room on the web.
- No sheet of actions for a long press with a finger: a message has its bar and its menu.
- A menu that is open keeps the entries it opened with. On the web those of a message change with the chat.
- The log says when the window froze, and on which kind of screen. The TypeScript also logs the id of the chat.
- A fault in the program ends it, and the log says where it was. On the web a part of the window can fail and be tried
  again, and there is a page to copy the details from.
