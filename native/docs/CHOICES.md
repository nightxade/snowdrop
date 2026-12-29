# Choices to look over

What was decided for the native app without asking you, and the bugs found in the current app on the way. The reasons
for every choice are in [CHOICES-FULL.md](CHOICES-FULL.md).

## The big ones

| Chosen                                              | Instead of                                       |
| --------------------------------------------------- | ------------------------------------------------ |
| GTK 4, straight from Rust                           | GPUI, Iced, Slint, Qt, libadwaita, Relm4         |
| GStreamer for video, sound and recording            | libmpv, FFmpeg directly, GTK's own player        |
| Pictures decoded in Rust (no AVIF yet)              | GTK's loaders                                    |
| History in SQLite, each record encrypted            | SQLCipher                                        |
| Plugins are part of the program                     | WebAssembly, shared libraries, a script language |
| Your CSS is translated; what GTK can't do is listed | Dropping it silently, refusing the file          |
| Its own data folder, so both apps can be installed  | Sharing the current app's                        |
| Old data is read from the current app's files       | An export from it, loading again from the phone  |
| Our own list for the chat                           | GTK's, which made far too many rows              |
| Tested against the current app's own answers        | Judging by eye                                   |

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

- **A stranger's next voice note doesn't download or play by itself.** Now: it does.
- **A recording is kept if the message it answers is deleted.** Now: it is lost.
- **Files are read when you send**, so a file changed before that goes out changed. Instead of: copying it at once.
- **Pasting files has no extra limit.** Now: 16 files, 32 MB.
- **Downloads never overwrite** (`plan (1).pdf`), and only a failure is announced. Instead of: asking.
- **"@Sam" stays a mention when you type on after it.** Now: it can turn into text.
- **Copying text keeps custom emoji by name.** Instead of: leaving them out.
- **A crash closes the app.** Now: a page with a reload button.
- **With no tray running, closing quits.** Instead of: hiding the window.
- **Clicking a notification does nothing**, as now. Opening the chat would be small to add.
- **After something you pressed disappears, the keyboard goes to what is next to it.** Now: it is sometimes lost.
- **Dragging chats and spaces stays inside the window.** Instead of: the system's drag and drop.
- **Text can be selected in one message at a time.** Now: across several. The biggest thing still missing.

## Bugs found in the current app

Fixed:

- Closing the window hid it even with no tray running to bring it back from. (Opening Snowdrop again did.)
- Vim: `V` down to an empty last line left that line out of `d`, `c`, `p` and `J`.
- Keyword Alerts underlined the word only in the first message of a group.
- "My profile" said the profile is managed on your phone, though you can edit it there.
- Quick reactions: a new emoji could never get in once 24 were counted.

Not fixed, leaving out the tiny ones. All but the last two are already right in the native app:

- The viewer says "Loading attachment…" for ever on a stranger's picture that wasn't downloaded yet.
- A stranger's next voice note is downloaded and played by itself.
- Saving an edit slowly can close the editor you have opened on another message since.
- A voice note recorded as an answer is lost if that message is deleted meanwhile.
- The quick switcher drops a space typed after `>`, `@`, `#` or `*`.
- In the Custom CSS editor, Esc and then Shift+Tab doesn't leave it backwards.
- The Keybinds page warns about browser shortcuts in the desktop app, too.
- When signal-cli stops while starting, the reason can be missing.
- If setting up or unlocking the storage fails, the message can blame signal-cli.
- If leaving the demo fails, nothing says so.
- "Block" on a profile card should be red and isn't.
- The boxed layout has no unread counts on spaces, and cuts names at 14 letters.
- The log names the open chat when the app freezes, though made unreadable.
- `--start-in-tray` hides the window even if no tray is running. Opening Snowdrop again shows it.
- Clicking a notification does nothing.
- Reactions made on your phone don't count for the quick reactions.
