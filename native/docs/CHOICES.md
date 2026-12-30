# Choices to look over

What was decided for the native app without asking you, and the bugs found in the current app on the way. The reasons
for every choice are in [CHOICES-FULL.md](CHOICES-FULL.md).

## The big ones

| Chosen                                                | Instead of                                       |
| ----------------------------------------------------- | ------------------------------------------------ |
| GTK 4, straight from Rust                             | GPUI, Iced, Slint, Qt, libadwaita, Relm4         |
| GStreamer for video, sound and recording              | libmpv, FFmpeg directly, GTK's own player        |
| Pictures decoded in Rust (no AVIF yet)                | GTK's loaders                                    |
| History in SQLite, each record encrypted              | SQLCipher                                        |
| Plugins are part of the program                       | WebAssembly, shared libraries, a script language |
| Your CSS is translated; what GTK can't do is listed   | Dropping it silently, refusing the file          |
| Its own data folder, so both apps can be installed    | Sharing the current app's                        |
| Old data is read from the current app's files         | An export from it, loading again from the phone  |
| It is offered before the first connection, only then  | Mixing it with this app's own messages later     |
| How the old app was connected is never copied         | Taking over its link to the phone                |
| Our own list for the chat                             | GTK's, which made far too many rows              |
| Tested against the current app's own answers          | Judging by eye                                   |
| Time stands still in window tests, until they move it | Waiting a fixed time before looking              |

## Look

- **No title bar** (your choice). Instead of: GTK's, or one in the theme's colours.
- **Settings are inside the window.** Instead of: a window of their own.
- **Video has our own controls.** Instead of: GTK's, which ignore the theme.
- **Tooltips and the colour picker are GTK's.** Instead of: rebuilding the web's.
- **A jump to a message glides for 0.2 seconds.** Instead of: gliding all the way, or not at all.
- **Side panels slide in but close at once**, and a poll's bars jump. Instead of: gliding, as now.
- **A profile stays a card in a narrow window.** Instead of: a sheet from below, as now.
- **The "Keep this look?" bar has fixed colours**, so no theme can hide it. Instead of: the theme's.
- **The boxed layout is the same window with another stylesheet.** Instead of: a second layout.

## Behaviour

- **Files are read when you send**, so a file changed before that goes out changed. Instead of: copying it at once.
- **Pasting files has no extra limit.** Now: 16 files, 32 MB.
- **Downloads never overwrite** (`plan (1).pdf`), and only a failure is announced. Instead of: asking.
- **"@Sam" stays a mention when you type on after it.** Now: it can turn into text.
- **Copying text keeps custom emoji by name.** Instead of: leaving them out.
- **A crash closes the app.** Now: a page with a reload button.
- **With no tray running, closing quits.** Instead of: hiding the window.
- **Clicking a notification does nothing**, as you decided in October.
- **After something you pressed disappears, the keyboard goes to what is next to it.** Now: it is sometimes lost.
- **Dragging chats and spaces stays inside the window.** Instead of: the system's drag and drop.
- **Messages copied together say who wrote what**, as "Mia, Today at 9:41" above the words. Now: that too, but with every
  name and time twice and the reactions in between.

## Bugs found

All are fixed, in both apps where both had them. The current app's fixes are on GitHub.

Reported by you, trying the native demo:

- Paging down or up near a photo or a long message jumped back.
- With no chat open in a space, J and K did nothing, and "next unread" went to Home's chats first.
- `gg` loaded a long chat page by page. It now goes to the first message at once.
- The cursor never became a hand. (Native only.)

Found by looking at pictures of the app, and by the tests on a newer GTK (native only):

- Text selected in a message was copied, but nothing showed that it was selected.
- The emoji picker of "My profile" didn't open where there was too little room above and below its button.

Found while rewriting, in the current app:

- Closing the window hid it even with no tray running to bring it back from.
- `--start-in-tray` hid the window even with no tray. It now waits 5 seconds for one, then shows the window.
- A stranger's next voice note was downloaded and played by itself.
- The viewer said "Loading attachment…" for ever on a stranger's picture that wasn't downloaded yet.
- A slowly saved edit could close the editor opened on another message since.
- A voice note recorded as an answer was lost if that message was deleted meanwhile.
- After a jump into old messages, the list could run on to the newest ones by itself.
- Vim: `V` down to an empty last line left that line out of `d`, `c`, `p` and `J`.
- Quick reactions: a new emoji could never get in once 24 were counted, and those made on your phone didn't count.
- The quick switcher dropped a space typed after `>`, `@`, `#` or `*`.
- In the Custom CSS editor, Esc and then Shift+Tab didn't leave it backwards.
- Keyword Alerts underlined the word only in the first message of a group.
- "My profile" said the profile is managed on your phone, though you can edit it here.
- The Keybinds page warned about browser shortcuts in the desktop app, too.
- When signal-cli stopped while starting, the reason could be missing.
- A failure to set up or unlock the storage could blame signal-cli, and a failure to leave the demo said nothing.
- "Block" on a profile card wasn't red.
- The boxed layout had no unread counts on spaces, and cut names at 14 letters.
- The log named the open chat when the app froze, though made unreadable.

## What kinds of bugs, and how to have fewer

- **Two features that are right alone and fight together.** Paging moves the list, and giving a message the focus
  shows it whole: with a tall photo, the second undoes the first. Tests used one-line messages only. _Now:_ scrolling
  is also tested with messages taller than the window.
- **Nothing is selected yet.** A space with no chat open was never tested. _Now:_ it is, and new keys should be tried
  with nothing selected.
- **Keys that depend on where the focus happens to be.** J worked from a message but not from a space's tile. _Now:_
  a key says where it works, and the ones that move between chats work everywhere outside text.
- **Working on what is loaded, not on what there is.** `gg` meant "the first loaded message". _Now:_ it asks the
  history. Tests need chats longer than one page.
- **Something else happened meanwhile.** Slow edits, deleted messages, a tray that comes late. The rule: when an answer
  comes, check that what asked for it is still there.
- **What a browser gives for free.** GTK has no hand cursor. Only using the app finds these: worth a few minutes of
  your time after each large step.
- **Failures nobody hears of, or blamed on the wrong thing.** Every action that can fail needs a test of it failing.
