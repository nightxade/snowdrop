# Native Snowdrop: plan

A rewrite of Snowdrop in Rust with a GTK 4 interface, on the `native` branch. `main` keeps the Tauri app. The aim is
the same behaviour: [DECISIONS.md](../../docs/agents/DECISIONS.md) is the specification, and its rule numbers are cited
here as there. The TypeScript stays on this branch until the native app passes everything, because it is the oracle.

## Decisions

| #   | Decision                                                                                                                                      | Why                                                                                                                                                                                                                 | Rejected                                                                                                                                           |
| --- | --------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | **GTK 4 through gtk4-rs**, no libadwaita                                                                                                      | CSS themes with variables, screen readers, input methods, text editing and list recycling exist already                                                                                                             | GPUI and Iced (no CSS, accessibility immature); Slint (own style language, licence terms); Qt (C++/QML beside Rust); libadwaita (imposes its look) |
| 2   | **Plain gtk4-rs, not Relm4**                                                                                                                  | The stores and services already say where state lives; a second architecture on top would fight it                                                                                                                  | Relm4                                                                                                                                              |
| 3   | **Core without GTK**: `domain`, `core`, adapters, `view` (what is shown), `ui`                                                                | As today: everything but the view is tested without a window                                                                                                                                                        | One crate                                                                                                                                          |
| 4   | **Core runs on the UI thread** as local futures; database, crypto and network run on worker threads                                           | Keeps the ordering of today's event queues, which many rules rely on (R6)                                                                                                                                           | Shared state behind locks                                                                                                                          |
| 5   | **The TypeScript is the oracle**: it writes golden files that the Rust tests replay, and its tests are ported                                 | "Identical" is checked, not judged                                                                                                                                                                                  | Porting by eye                                                                                                                                     |
| 6   | **Text offsets stay UTF-16** in the model and on the wire, converted only where Rust or Pango needs bytes                                     | Signal's unit; converting at the edges would lose ranges                                                                                                                                                            | UTF-8 offsets in the model                                                                                                                         |
| 7   | **History in SQLite, each record encrypted by us**, chat ids blinded, times readable                                                          | The same promise as [ENCRYPTION.md](../../docs/agents/ENCRYPTION.md); the vault already uses this cipher                                                                                                            | SQLCipher (a second key scheme, C crypto)                                                                                                          |
| 8   | **Plugins are Rust modules** behind the same extension points                                                                                 | They are compiled in today too, so nothing is lost                                                                                                                                                                  | An embedded JavaScript engine                                                                                                                      |
| 9   | **Custom CSS is translated**: `[data-snowdrop='x']` and `[data-y]` become GTK classes. What GTK cannot do is reported, never dropped silently | Theme files keep working where GTK allows                                                                                                                                                                           | A new theme format                                                                                                                                 |
| 10  | **Its own data folder and app id** (`snowdrop-native`) until the switch-over                                                                  | Two apps on one signal-cli folder would corrupt it                                                                                                                                                                  | Sharing the folder                                                                                                                                 |
| 11  | **Tests press real keys on a private Broadway display**                                                                                       | As the journeys do now, and nobody sees a window                                                                                                                                                                    | Calling widget methods                                                                                                                             |
| 12  | **Our own chat list** (`crates/list`), placed by the row being read instead of a scroll offset                                                | Tried `GtkListView`: it makes 205 rows to show 7 (first frame 0.32 s), and slides 18 px when a message arrives at the end. Ours makes only the rows near the view, and C1, C5, C14 and C25 follow from how it works | `GtkListView`                                                                                                                                      |

Smaller ones made on the way are in [CHOICES.md](CHOICES.md), with the reasons in
[CHOICES-FULL.md](CHOICES-FULL.md). Linux is what is built and tested; no choice may shut out
Windows or macOS.

## Will not be identical

The small differences are in [DIFFERENCES.md](DIFFERENCES.md). The ones a user could miss:

- Custom CSS that uses web-only layout (grid, flex, `position`, `::before`).
- The browser build: the native app has none.
- Dates in some languages (German, Dutch, Japanese, Portuguese and others): the same words, but a different order or
  padding. English is identical. The list is `KNOWN_DIFFERENCES` in `crates/domain/tests/time.rs`.

## How the services work

- **One session, one owner.** What runs while connected (the event queue, timers, receipts on their way, background
  checks) belongs to a `Session` value. Stopping waits for the queue and briefly for receipts, then drops it, and
  dropping cancels. The TypeScript's generation counters are not ported: late work of an older session cannot exist.
- **One queue for events.** An event is finished, history included, before the next starts. Status, typing, contacts
  and the phone's privacy settings skip the queue. During the first sync the queue holds everything back.
- **Network calls never run in the queue.** Receipts have an ordered line of their own.
- **History runs on one worker thread.** A service hands it a closure and awaits the answer; reading and writing that
  belong together go in one closure. No store is borrowed across an `await`.
- **Order inside an event is behaviour.** What the user can see (window, preview, badge, notification) changes in the
  same order as in the TypeScript.
- **Proof.** Scenarios are recorded from the TypeScript: backend events, the user's actions and the clock moving, in
  random but repeatable order. After each step the visible state and every call to the backend are written down, and
  the Rust services must give the same. The TypeScript's own service tests are ported where a scenario misses a case.

## Milestones

Each ends with its tests passing. Nothing counts as done because it compiles.

- [x] **N1 Domain**: the pure rules (`src/core/domain`), checked against the oracle.
- [x] **N2 Core**: stores, services, persistence, demo backend, commands, and the app put together. Whole stories
      (`oracle/scenarios.golden.ts`) go the same in both, step by step.
- [x] **N3 Shell**: `src-tauri` without Tauri: vault, keys, signal-cli process, logs, tray, notifications. The program
      itself is `crates/program`; its journeys run it whole, on a session bus of their own, with a stand-in for
      signal-cli, and against the real snowdrop-daemon with a pretend Signal (`native/daemon.sh`).
      Every journey of the web app has its counterpart (`ported/journeys.txt`), and every unit test file (`ported/units.txt`). Tried by hand on a small Xfce desktop, on X11: the tray and its menu, notifications, GNOME's keyring, a video over the whole screen, the desktop's file dialog and a file dragged from another program. Not tried yet: a release build.
- [x] **N4 signal-cli adapter**, checked against the same fake daemon conversations. `crates/desktop` joins it to the
      shell: there the whole app, without its window, runs on a real process (`scripts/fake-signal-cli`).
- [x] **N5 Window**: themes, rail, sidebar, chat list, composer, on the demo backend; the journey driver.
      Done: themes and the user's CSS, icons and fonts, the rail, the sidebar, the account, going from chat to chat by
      key (`crates/ui`, drawn from `crates/view`), menus, row buttons, toasts, and the dialogs about spaces,
      folders, categories and blocking. In a narrow window the panels open over the
      chat (`crates/ui/src/{layout,sheet,room}.rs`). Then the chat and the composer. Of the chat, the rows are drawn
      (`crates/ui/src/chat`): text with links, mentions, code and spoilers, times, marks, quotes, system lines, failed
      messages; it opens at the new messages, pages, and marks what was read. Each message has its menu, the bar over
      it, its keys, its reactions, its pictures and files (decoded in `crates/pictures`), the viewer over the window, the emoji picker
      (`crates/ui/src/emoji`), and the dialogs to delete, pin and end a poll and with its details. Videos
      play in the viewer (`crates/player`). Voice notes play one after the other, with a bar over the chat. Polls, stickers with their packs, and the cards of links are there.
      Messages are written, with mentions, emoji, answers and drafts, edited in their place, forwarded, sent with a preview of their link, and requests are answered (`crates/view/src/compose`,
      `crates/ui/src/chat/foot`).
      The header tells about the chat and lists its pins and the user's mentions (`crates/view/src/{header,found}.rs`).
      The members of a group and the card of a person are `crates/view/src/{members,profile}.rs`.
      What was shared in a chat is `crates/view/src/gallery.rs` and `crates/ui/src/chat/gallery/`.
      Files are chosen, pasted or dropped, and wait above the text.
      The system's part of a drag, and its dialog, are tried by hand only (the display of the journeys has neither).
      Stickers, polls and voice notes are sent from the composer; recording
      is tested with a tone, never with a microphone.
- [x] **N6 Everything else on screen**: settings, groups, onboarding, Vim mode, TUI layout.
      Done: the plugins (`crates/plugins`), with Vim mode, whose keys on a text are `crates/vim`.
      The boxed (TUI) layout with its status line is there too.
      The quick switcher, which is the command palette too, the search over all chats, new message and the sheet of shortcuts.
      The dialogs about a group: a new one, its details, members, link and permissions, leaving, and what is asked about a
      member. Safety numbers: comparing one, and what to do when some changed.
      The settings, with all their pages, and signing out or leaving the demo. After that the app starts anew.
      Before there are chats (`snowdrop_view::setup`): the Welcome screen, linking, downloading or finding signal-cli,
      naming its account, linking again. The program must not call `Snowdrop::start` before `setup::is_chosen`, and has
      signal-cli first in its list of connections. The strips about the demo and the connection.
      Setting up and unlocking the storage: `GateWindow` over `snowdrop_view::gate::Gate`, whose `open` opens the app.
      The program must drop the `GateWindow` before it builds the app's window, and give both the same settings.
- [x] **N7 Moving over**: import of the old app's history and settings, tried on made-up data only.
      Reading them is `crates/moving`, out of the files WebKitGTK keeps for the web app, checked against storage that the
      web app's own code wrote there (`oracle/moving/make.py`, run by hand). The old app's key is `crates/shell/src/old_app.rs`,
      what becomes of the records `crates/app/src/old_app.rs`. `Gate` offers it before the app opens, until something is
      connected.
      The user decides which app keeps the link to the phone. Now this app is linked anew, beside the old one, and
      both go on. To take over the old link instead, signal-cli's folder or its vault would be copied, and the old app
      must never connect again after that.
- [ ] **N8 Switch-over**: only when the user says so. The TypeScript is removed then. If this comes to `main` before
      that: `npm run typecheck` fails on `native/oracle` (some 55 places), and
      `scripts/check.sh web` with it. Before any release: the
      full texts of the licences of what is built in, such as lucide's icons, emojibase's list, the fonts and the
      crates, in a file that the About page points to.

## Not seen yet

The display of the tests is not a real screen, and the desktop that was tried is one in a virtual machine. Menus and the
emoji picker line up there with what they open from. To look at once there is a real one: how sharp letters are, above
all on a screen with a scale of its own; the tray and notifications of other desktops than Xfce; recording with a real
microphone; and sound through real speakers.

## Rules for this code

- Edition 2024, `cargo fmt`, Clippy without warnings, no `unsafe` outside a crate that says why.
- No `unwrap` on anything that came from outside; errors are typed.
- States that cannot happen should not be expressible: enums over flags, newtypes for ids.
- Tests first, made-up data only, as in [CLAUDE.md](../../CLAUDE.md). How to write one that is not flaky: [TESTING.md](TESTING.md).

Run `native/check.sh` before every commit. It runs the journeys with the daemon where the daemon's repository is beside
this one and built, and says so where they were not run.
