# Decisions

This file lists the behaviour rules Snowdrop keeps, each with why it exists and the test that
fails if it stops being true. A rule here is something a user can see or feel: what the sidebar
shows while catching up, where focus goes after Esc, when a message may be edited. Internals
without a visible effect belong in [ARCHITECTURE.md](ARCHITECTURE.md), the shortcut list in
[KEYBOARD.md](KEYBOARD.md), and the build history in [PLAN.md](PLAN.md) §8.

## How to use it

- Change a rule only on purpose. When you do, update its entry and its test in the same commit, so
  the file keeps saying what the app does.
- Fixing a bug that breaks one of these rules means the test was missing or too weak. Fix the test
  first, see it fail, then fix the code.
- A new rule gets an entry with its test. An entry with no test says so (**Not pinned**) and what
  kind of test would pin it.
- Test paths are relative to `src/`, except those starting with `src-tauri/` or `journeys/`.

## How rules are pinned

- **Unit tests** (Vitest in happy-dom, and `cargo test` for `src-tauri`) pin the logic: stores,
  services, domain helpers and components against fakes. They are fast but have no layout, no real
  focus and no real input.
- **Journeys** (`journeys/test_*.py`, run with `npm run journeys`, see
  [ARCHITECTURE.md](ARCHITECTURE.md#journeys)) drive the production build in real WebKitGTK with
  real key, pointer and scroll events. A rule that depends on layout, scrolling, focus, timing or
  input should have a journey. Entries are written `journeys/<file>::<journey>`. A change to one
  area can run just its journeys (`npm run journeys -- --changed`, `--area <file>`).

Entries are grouped by area: **S** sidebar, rail and switcher; **C** chat list and scrolling;
**M** message actions and keyboard; **P** composer; **N** notifications and catch-up; **D** media
and avatars; **T** settings, themes and appearance; **V** privacy, requests and phone sync; **H**
desktop shell and startup; **G** signal-cli patches and their wire rules; **R** data integrity; **A**
accessibility.

---

## S. Sidebar, rail, spaces, switcher

### S1. Catch-up freeze

- **Rule**: While Snowdrop catches up with the server queue, the sidebar shows "Loading…" as every
  row's preview and holds row order and unread badges still, for the whole catch-up however long the
  pauses between messages. It updates all at once when catch-up ends. If the very first catch-up
  starts before any conversation has loaded, the order is frozen from the first conversations that
  load, not from an empty list. The hold belongs to the catch-up, not to the list on screen: when the
  sidebar moves into or out of the drawer (the window narrowed or widened) or a row is scrolled out
  and back, it still shows what it held, and nothing stays held once the catch-up ends. The hold is
  for what arrives live; what the user does here applies at once: Pin to top, Unpin, Archive,
  Unarchive and mute move a row to or from Pinned, or take it out of or back into the view, while
  recency order and badges stay held. A chat that comes back from the archive because something
  arrived in it stays held like any other arrival. The rail follows the same hold: a space's, a
  folder's and Home's tile do not light for what arrives while the held list shows nothing new, and
  light with it when the catch-up ends. Mark as read (a chat's menu, Mark all as read on a space or
  folder, the command, the new-messages bar) is the user's own action and applies at once: the
  chats marked have their held badges cleared immediately, on rows and rail alike, and what arrives
  in them afterwards is held like any other arrival.
- **Why**: Bug report: previews cycled through old messages on launch and again after waking from
  sleep; a mount during the catch-up took a new snapshot of the live order and badges. Own actions
  waiting for the end of the catch-up looked like they had not worked. The rail lit for chats the
  held list did not show.
- **Pinned by**: ui/features/sidebar/ConversationList.catchUp.test.tsx :: freezes order, badges and
  previews while catching up, then updates at once; freezes the order from the first conversations
  that load during the very first catch-up; ui/features/sidebar/ConversationList.collapsed.test.tsx ::
  holds still while catching up, then follows the live state; ui/features/sidebar/
  ConversationList.catchUp.test.tsx :: keeps the freeze when the list is unmounted and mounted again
  during the catch-up; journeys/test_catch_up.py :: catch_up_holds_the_sidebar (bursts, pauses, no
  caught-up for over 20 s); journeys/test_catch_up.py :: catch_up_keeps_the_order;
  journeys/test_catch_up.py :: catch_up_hold_survives_a_narrow_round_trip;
  ui/features/sidebar/ConversationList.catchUp.test.tsx :: applies what the user does here at once
  while catching up, and holds what arrives; journeys/test_sidebar.py ::
  archiving_a_chat_while_catching_up_takes_effect_at_once;
  ui/features/rail/useUnread.catchUp.test.tsx (both); core/stores/session.test.ts :: badges held for
  a catch-up; journeys/test_catch_up.py ::
  rail_tile_stays_dark_while_the_catch_up_holds_a_new_message,
  mark_as_read_during_the_catch_up_clears_the_held_badge_at_once.

### S2. One catch-up tracker for the sidebar and the notification hold

- **Rule**: A single tracker sets both the sidebar freeze (`session.catchingUp`) and the notification
  hold (`session.notificationsHeld`), so they start and end together. A catch-up ends on the
  backend's `caughtUp` (queued behind earlier messages), or after a quiet period when the backend
  cannot say, or at a ceiling: about 20 s, or 2 minutes with a backend that sends `catchingUp`. A
  failed start cannot leave the sidebar stuck on "Loading…".
- **Why**: Bug report: two trackers let the sidebar unfreeze mid-drain while notifications were still
  held, and previews cycled again.
- **Pinned by**: core/services/catchUp.test.ts :: with the capability the sidebar and the hold both
  last past the short ceiling, up to the long one; a capable backend that goes offline and comes back
  also gets the long ceiling, sidebar included; without the capability both end at the same short
  ceiling, as before; is strict, with the long ceiling, on a build that orders catchingUp, though the
  version is only known after connecting; core/services/CatchUpTracker.test.ts :: ends on the backend
  caught-up signal; falls back to a quiet period when the backend never reports caught-up; a hard
  ceiling ends it even with a steady stream of messages; app/createSnowdrop.faulty.test.ts :: ends
  catching up only after every message delivered before caughtUp is stored; core/services/
  services.test.ts :: reports failed initial sync as an error state; core/services/catchUp.test.ts
  :: describe "a failed start" (both flags were on during the start and are off after a failure at
  connect and after one later in the initial sync, with no timer turning them on again).
- **Not pinned**: nothing.

### S3. History import stays out of the sidebar

- **Rule**: The background history import pauses while catching up and never touches notifications or
  the sidebar. "Clear history" during an import ends that run (it writes and saves nothing more) and
  the next start begins from scratch. A conversation whose page does not move back (the same oldest
  cursor again while more is claimed) ends at once with a reported failure, never a loop; one that
  keeps failing (3 tries in a run) is skipped and the rest go on; the run then ends as failed, saying
  how many chats could not be imported, and `retry()` tries only what is not done.
- **Why**: The import must not cause sidebar churn or notifications for old messages.
- **Pinned by**: core/services/historyImport.test.ts :: pauses while catching up and resumes once it
  clears; does not touch stores other than session (no notifications, no sidebar churn); describe
  "reset() while a page is being fetched" (both); ends a conversation whose pages stop advancing with
  a reported failure, without looping; skips a conversation that keeps failing, imports the rest, and
  retries it on retry().

### S4. Combined Home list by default

- **Rule**: Direct messages and groups share one "Conversations" section. Settings > Appearance >
  "Separate groups and direct messages" restores the split layout.
- **Why**: User request: both lists stay in view however long either gets.
- **Pinned by**: ui/features/sidebar/model.test.ts :: by default lists DMs and groups together, pinned
  first, each by recency; splits DMs and groups, each pinned first, keeping recency order and
  skipping archived.

### S5. Pinned rows lead their section

- **Rule**: There is no separate Pinned section. Pinned rows sit first in their section (a space's
  category too, in the category's own order among themselves), stay visible when the section is
  collapsed, and carry a small pin icon that is announced as pinned.
- **Why**: User request.
- **Pinned by**: ui/features/sidebar/model.test.ts :: also shows the pinned rows of a collapsed
  section, even unselected and read; leads each category with its pinned rows, which stay visible
  when it is collapsed (S5); journeys/test_sidebar.py :: pinned_row_stays_when_its_category_collapses;
  ui/features/sidebar/ConversationRow.pinned.test.tsx :: carries a decorative pin icon, and the row
  announces "pinned" instead; an unpinned row has neither.

### S6. A collapsed section shows what its badges count

- **Rule**: A collapsed section still shows the open chat, unread rows, marked-unread rows and muted
  rows that mention you; muted unread rows hide. A chat the user marked unread by hand shows that
  mark even when muted (a dot, in the row's muted styling, and no count). One attention rule
  (`attentionOf`) drives row dots, collapsed sections, Alt+Shift+Up/Down, the switcher's dots and its
  Unread group, the space dot and mark-all-read.
- **Why**: Bug report: collapsed sections hid what the badge counted.
- **Pinned by**: ui/features/sidebar/model.test.ts :: shows the open and unread rows of a collapsed
  section only; keeps in step with the row: a muted unread row hides, a marked-unread one and a muted
  mention show; ui/features/sidebar/ConversationList.collapsed.test.tsx :: follows the row: muted
  unread hides, marked unread and muted mentions show; shows a mark set by hand on a muted chat, in
  the muted styling; core/stores/views.test.ts :: gives a muted chat no count and no dot, but keeps
  its mentions; shows a mark the user set by hand on a muted chat, with no count; lights the dot for a
  muted chat marked unread but adds no count; ui/features/switcher/model.test.ts :: puts a chat marked
  unread in the unread group with its dot, muted or not (S6); ui/features/sidebar/model.test.ts ::
  muted conversations only count when they mention you (a marked one does too).

### S7. Unread totals

- **Rule**: Muted chats add only their mentions; a chat marked unread counts as one (unless something
  in it is already unread; muted, it adds no count but still lights the dot); archived chats add
  nothing. The same total feeds the badge, the rail and the tray. A timed mute that ends changes the
  total with no store change: the tray, taskbar and title count is re-taken at the earliest end
  (`UnreadSync`'s expiry timer, re-armed on every change and cancelled on teardown). A draft
  keystroke, or a pin, never re-counts: only archived, muted and marked-unread changes do.
- **Why**: Signal parity and user request.
- **Pinned by**: core/stores/views.test.ts :: adds up what the rows show: muted adds mentions only,
  marked adds one, archived nothing; core/stores/conversations.test.ts :: counts nothing for an
  archived chat; counts a chat marked unread as one only when nothing in it is unread; app/
  unreadSync.test.ts :: re-counts when the earliest mute ends, with no store change; re-arms to the new
  earliest end when the mutes change, and stops with none left; is cancelled on dispose;
  unreadInputsChanged :: ignores draft keystrokes but sees archive, mute and mark-unread changes;
  core/stores/views.test.ts :: nextMuteEnd.
- **Also**: A message is counted into the badge once, however often it is applied (a replayed
  event), until it is removed (core/stores/conversations.test.ts :: counts the same message once,
  however often it is applied; counts a message again once it was removed and comes back). A removal takes it off once too (a replayed removal takes
  nothing more; takes a removal off the badge once, however often it is applied; takes off a message
  counted by a recount (before this session), once). Typing a
  draft changes no view: views carry no draft (read it with `localSelectors.draft`), a chat whose own
  state did not change keeps its view, and the sidebar model is not recomputed per keystroke
  (ui/features/sidebar/useSidebarModel.drafts.test.tsx; was one recompute per keystroke).

### S8. Mark as unread

- **Rule**: "Mark as unread" is in the conversation menu and the command palette. It is local only
  and sends nothing; opening the chat or marking it read clears it. On the open chat it holds until
  the reader interacts with that chat (the first scroll, key, typing or press inside it,
  `useReleaseMarkedUnread`) or reopens it: a message that arrives meanwhile does not clear it and is
  not auto-read (`SyncService.isViewing`, `useReadTracking`); once the hold ends, what arrived is read.
- **Why**: Signal Desktop parity; bug report (an arriving message cleared it at once).
- **Pinned by**: app/markUnread.test.tsx :: shows one menu item, whichever applies, flags the row and
  sends nothing; is cleared by opening the chat, and stays while the chat is open until it is
  reopened; lights the rail tile of its space; core/services/services.test.ts :: does not auto-read a
  chat the user marked unread, while it is open; ui/features/chat/useReleaseMarkedUnread.test.tsx;
  journeys/test_list.py :: marked_unread_open_chat_holds_until_the_reader_interacts,
  marked_unread_open_chat_is_cleared_by_reopening_it.

### S9. Mark all read covers archived chats

- **Rule**: Mark all read in a space also clears archived chats; the menu item is offered only when a
  chat that counts is unread.
- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/spaces/markSpaceRead.test.tsx :: clears every unread chat, archived ones
  too as Signal Desktop does, but is only offered for chats that count.

### S10. Archive

- **Rule**: An "Archived chats" entry at the bottom of each list opens that space's archive, with a
  way back (the entry takes focus again; when the last archived chat was unarchived from the view the
  entry is gone, so focus goes to the list's first row, else its tab stop, else the shared fallback,
  M15, never the page). The open archive survives the sidebar moving into the navigation drawer and
  back (S20), like the search text. Archiving says so in a toast with Undo, which restores the chat
  and its pin without opening it or moving focus; one toast stands for every chat archived while it
  is still showing ("N chats archived", Undo restores them all that are still archived), so archiving
  in a row never stacks toasts and one Undo undoes exactly what the toast names. Archiving unpins; a new message unarchives (pinned or
  muted or not; a read-state change or a system line does not). Archived chats add nothing to counts.
  Archive is local only, as signal-cli cannot write it. Chats archived on the phone start archived
  here unless Snowdrop already has local state for them.
- **Why**: Signal Desktop parity; the phone-archive rule came from a bug report.
- **Pinned by**: ui/features/sidebar/ConversationList.archive.test.tsx (all of it, the Archive toast
  and the emptied archive's Back included); test/shell.test.tsx :: the archive view opened in the
  drawer is still open when the sidebar comes back; journeys/test_sidebar.py ::
  back_from_an_emptied_archive_keeps_focus_off_the_page,
  the_archive_view_survives_the_sidebar_moving_into_the_drawer_and_back; core/services/
  services.test.ts :: a new message brings an archived chat back to the list, pinned or muted or not;
  read state and system lines do not; seeds the phone archived flag for a conversation with no local
  state yet; never overrides local state already set for a conversation archived on the phone;
  core/stores/local.test.ts :: archiving unpins, pinning unarchives, and new activity unarchives only
  an archived chat.

### S11. Which chats are listed

- **Rule**: Only chats with a real message are listed, as on the phone. A profile-sharing contact
  with no messages gets no empty DM; history chats holding only system entries (joined Signal, safety
  number, profile changes) are not listed; system lines never create or raise a chat; stale empty
  direct chats from the old rule are dropped except those that are open or have history-only
  messages.
- **Why**: Bug report: empty DMs appeared for people who only shared a group.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: never lists an empty
  profileSharing contact as a DM, however it got that flag; lists self, contacts and groups, and only
  shows a DM once it has activity; a timer change alone never announces (or lists) a DM with no other
  activity; core/services/ConversationDirectory.test.ts (all); core/services/services.test.ts ::
  drops an empty direct conversation, unless its messages are only in history or it is open;
  core/backend/signal-cli/history/archive.test.ts :: answers chatLatestMessageAt with undefined for a
  chat with only system entries.

### S12. Chat order

- **Rule**: Chats sort by the newest real message's sent time (live or history archive, whichever is
  later). History chats no longer sort at 0; decrypt failures, timer changes and other system lines
  do not raise a chat.
- **Why**: Bug report: history chats sat at the bottom.
- **Pinned by**: core/backend/signal-cli/history/archive.test.ts :: answers chatLatestMessageAt with
  the newest real message's own dateSent, skipping a newer system entry; core/stores/
  conversations.test.ts :: keeps the newest activity when the backend re-sends a conversation.

### S13. Sidebar preview content

- **Rule**: A preview is one line: author prefix in groups, "You" for your own messages, a poll's
  question with the chart marker, labels for stickers, attachments, deleted messages and system
  lines. Spoilers are never revealed in a preview, a screen-reader announcement, a reply quote or a
  notification, and bidi controls in the body text are dropped there. Search and keyword alerts
  match the text inside a spoiler (a hit can tell a word is there); every snippet and preview
  masks it.
- **Why**: Bug report: spoilers leaked into the preview, the announcer and quotes.
- **Pinned by**: ui/features/conversation/preview.test.ts (all five); ui/features/chat/list/
  LiveAnnouncer.test.tsx :: never reads a spoiler aloud; ui/features/chat/message/QuoteHeader.test.tsx
  :: never reveals a spoiler in the quoted text; core/services/NotificationService.test.ts :: hides
  text when previews are off and never reveals spoilers; ui/features/chat/message/
  messageWording.test.tsx (one table of bodies, plain, whitespace, spoiler, mention and bold, said
  the same by the preview, a notification, the announcer and a reply quote); core/domain/
  segments.test.ts :: strips bidi controls from the body text.

### S14. Preview fallback after removal

- **Rule**: When the previewed message is deleted, expires or is purged, the next newest takes over
  (or the preview clears). A preview that has already moved on is untouched.
- **Why**: Bug report.
- **Pinned by**: core/services/eventPipeline.test.ts :: falls back when the newest message expires;
  falls back, then empties, as the newest messages are deleted for me; leaves the preview alone when
  a message other than the newest goes. A delete for me synced from the phone also refreshes the
  preview: core/services/deleteSync.test.ts :: removes a named message from the window, the repository
  and the sidebar preview.

### S15. Preview around your own send

- **Rule**: A sync echo of an in-flight send does not take the preview. After a reply arrives during
  a send the preview does not go back to your older message; a settled send hands the preview to the
  stored newest; a message sent from the phone still moves it.
- **Why**: Bug report: the preview jumped back to the user's own message.
- **Pinned by**: core/services/sidebarPreviewOrder.test.ts (all four).

### S15a. Preview follows your own edits and deletes

- **Rule**: Editing or deleting for everyone the previewed message updates the preview at once, as
  an incoming edit or delete does; a failed edit or delete that reverts the message reverts the
  preview too, but only while it is still that message. Editing an older message leaves the preview
  alone. Every operation on a message (reaction, pin, vote) goes through the same step; only edits
  and deletes change what `previewText` shows.
- **Why**: Bug report: after your own edit or delete the preview kept the old text until restart.
- **Pinned by**: core/services/sidebarPreviewOwnOps.test.ts (all five: edit and delete with their
  rollbacks, an older message, a preview that moved on, an edit from the user's other device).

### S16. Previews that are not messages

- **Rule**: Message-request answers and profile-name lines never become a chat's preview, live or
  after a relaunch. A pin line may.
- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/timelineLines.test.ts :: keeps a request answer from becoming the
  preview, live and after a relaunch; keeps a profile-name line from becoming the preview; lets a pin
  line be the preview.

### S17. Message request rows

- **Rule**: A request row reads "Message request" instead of its preview; once accepted it shows the
  real preview; a blocked request shows "Blocked". A stranger's typing does not replace either (Signal
  shows no typing from a chat that is not accepted; the chat shows none either, as the request bar
  stands where the composer and its typing line would).
- **Why**: Signal parity.
- **Pinned by**: ui/features/sidebar/ConversationRow.request.test.tsx (all three, including a stranger
  typing does not replace "Message request" nor "Blocked").

### S18. Keyboard row navigation

- **Rule**: Alt+Up/Down walks the rendered sidebar rows (clamped at the ends); in the Archived chats
  view those are the archive's rows. Alt+Shift+Up/Down walks
  Home, then spaces in rail order, wrapping and switching space, stopping only at chats the row shows
  attention for (S6): unread and not muted, marked unread (muted or not) or mentioning you. Focus follows. During a held catch-up (S1) the walk still fires and goes by
  the real unread state and order, not the held badges: it is the user's own action, applied at once.
- **Why**: User request (keyboard-first).
- **Pinned by**: ui/features/sidebar/model.test.ts :: walks exactly the rendered rows and clamps at
  the ends; orders Home first, then spaces in rail order; wraps around, skips the current one and
  switches spaces; muted conversations only count when they mention you; test/shell.test.tsx ::
  Alt+↓ and Alt+Shift+↓ from the composer land on the new message list; Alt+Shift+↓ fires during a
  held catch-up and walks the real unread state, not the held badges; Alt+↓ from a sidebar row moves
  focus to the next row; app/App.test.tsx :: navigates by keyboard; ui/hooks/focusTargets.test.ts ::
  the "while the new view settles" tests (lands on the list once it exists, upgrading from the
  sidebar row; never taken from an input, a dialog or a trigger the user is still typing in; bounded
  frames); journeys/test_keyboard.py :: alt_arrow_from_the_composer_into_a_new_chat,
  alt_arrow_into_a_slow_loading_chat (a 2.5 s load); journeys/test_sidebar.py ::
  sidebar_keys_walk_on_from_a_click_and_from_keyboard_focus (Up after a click, Home, End, and Down and
  Up on from keyboard focus); ui/features/sidebar/ConversationList.archive.
  test.tsx :: Alt+Up/Down walk the archive rows while the archive is open, the list rows again after;
  journeys/test_sidebar.py :: archive_list_alt_arrows_stay_on_the_rows_shown. A list that remounts
  after the keys landed (see C11) hands focus on itself, so a slow load is covered.

### S19. Clicked conversation rows take focus (WebKitGTK)

- **Rule**: Clicking a row focuses it. In Vim mode, opening a conversation retries focus for a few
  frames while the list mounts and only targets rows inside the message scroller.
- **Why**: Bug: WebKitGTK does not focus an element on click.
- **Pinned by**: ui/hooks/focusTargets.test.ts :: retries a few frames before falling back, when the
  list has not rendered a row yet; a pointer open moves focus to the list once a policy is active;
  ui/features/sidebar/ConversationRow.focus.test.tsx (a click event leaves focus alone, as in
  WebKitGTK, and the row still ends up focused); journeys/test_sidebar.py ::
  arrow_keys_step_from_the_clicked_row (after a click, Down steps from that row).
- **Not pinned**: a real WebKitGTK click that leaves a button unfocused. The journey runner's
  synthetic click focuses buttons itself, so no journey can see the missing `focus()` call; the unit
  test does.

### S20. Narrow-window navigation

- **Rule**: Below 760 px the navigation is a drawer, open until a conversation is picked; picking the
  conversation that is already open closes it; focus then goes to the message list as opening by
  keyboard does (the composer with "Focus the message box…" on, T7), not back to the menu button
  (`Drawer`'s `closeTarget`). A window narrowed while focus is on a sidebar row (the drawer is closed
  and the row leaves) hands focus to the fallback, the composer (M15). Widening the window past 760 px closes it, so
  narrowing again never brings it back over the chat. Below 1100 px the member list is an overlay sheet
  that Esc closes. Every breakpoint (760 and 1100 here, and the smaller ones in the stylesheets) is
  measured on the page as laid out, so it follows Zoom: at 150% a 1000 px window counts as 667 px.
  The stylesheets ask this with root attributes (`:root[data-below-760]`, one per breakpoint, set by
  `useBreakpointAttributes` from the same window-limit-times-zoom queries; not `@container`, whose
  container on `body` changed how WebKit lays out the message list and so where a chat opens), the
  code with `belowBreakpoint` / `useBelowBreakpoint`; at 100% both equal the old window-width rules. The search text typed in the chat's search panel stays when it moves
  between the page and a sheet at either breakpoint, and so does the sidebar's open "Archived chats"
  view (S10): the drawer opens on it. Picking a result in the sheet (below 1100 px) closes it so the message is in view, with focus on that message; opening the search again shows the same query and results.
- **Why**: Responsive rules from the plan, plus bug reports (re-picking the open chat left the
  drawer up; at 150% zoom the wide layout was used in a window too narrow for it, so header buttons
  ran out of the window; narrowing the window emptied the search field).
- **Pinned by**: test/shell.test.tsx :: puts navigation in a drawer below 760px, open until a
  conversation is picked; navigation drawer: tapping the conversation that is already open closes it;
  navigation drawer across resizes (all); shows the member list as a modal sheet below 1100px;
  journeys/test_sidebar.py :: navigation_drawer_does_not_come_back_on_narrowing,
  search_text_survives_narrowing_below_1100, search_text_survives_narrowing_below_760;
  test/shell.test.tsx :: breakpoints follow the Zoom setting; ui/hooks/useMediaQuery.test.tsx ::
  belowBreakpoint; journeys/test_list.py :: scrolling_up_loads_older_messages_without_a_jump (a container on body broke it); ui/features/chat/SearchSlot.test.tsx (all); journeys/test_appearance.py ::
  zoomed_header_buttons_stay_inside_the_window; journeys/test_sidebar.py ::
  drawer_pick_lands_on_the_message_list, drawer_pick_lands_on_the_composer_when_that_is_the_setting,
  narrowing_hides_the_focused_sidebar_row_and_focus_goes_to_the_composer,
  the_archive_view_survives_the_sidebar_moving_into_the_drawer_and_back; ui/features/chat/SearchSlot.test.tsx (picking a result closes the sheet); journeys/test_sidebar.py :: picking_a_search_result_in_the_narrow_sheet_closes_it_and_focuses_the_message.
- **Not pinned**: the stylesheets' `data-below-*` rules themselves (only the 760 px rules show in the
  zoom journey); a drawer left open while zooming.

### S21. Quick switcher

- **Rule**: Mod+K opens it. Prefixes: `>` commands, `@` DMs, `#` groups, `*` spaces. An empty query
  shows unread chats (mentions first) then recent ones; "unread" is the sidebar row's own rule (S6),
  so a chat marked unread is in that group and has its dot, muted or not, while Recent stays by
  recency alone. Archived chats are findable but rank after
  live ones of equal score and are hidden from empty lists; weak tail matches (under 40% of the best)
  are dropped. Enter opens the chat and focuses the message list (it stays there when the list
  remounts as the chat's messages load, see C11); Escape returns focus.
- **Why**: User request; archived search added later.
- **Pinned by**: ui/features/switcher/model.test.ts (all; puts a chat marked unread in the unread
  group with its dot, muted or not); test/shell.test.tsx :: highlights matches,
  opens with Enter and focuses the message list; returns focus to where it was when dismissed;
  journeys/test_keyboard.py :: switcher_enter_into_a_new_chat, switcher_enter_into_a_slow_loading_chat.

### S22. Spaces and the rail

- **Rule**: Spaces are per-account local state: the demo's seeded spaces never appear in a real
  account; a chat lives in at most one space; DMs show in Home even when assigned, groups only when
  unassigned; deleting a space returns its chats to Home; a space the user deleted is not
  re-seeded. Dragging onto a tile merges into a folder only over the middle half. Dropping a chat
  on the tile of the space it is already in changes nothing (it keeps its category, no toast), and
  a chat already in Home dropped on Home likewise. A conversation that is deleted (on the phone, or
  as a message request) loses its space and category with it, so the counts a space tells the user
  (Delete space, the checklist) match what it lists, and a group that messages again starts in Home,
  not in its old space. Moving a chat out of a space and back puts it at the end of the first
  category. The one-space rule holds on every path: seeding (the first seed that lists a chat keeps
  it) and folding one scope's spaces into another (the scope's own placement wins; the incoming copy
  is dropped). Deleting a space also forgets the chat that was open there and its archive view. A
  space's rail indicator and "Mark all as read" count only the chats the sidebar lists, and the
  category-delete toast counts only those too. Editing a space saves membership as a diff against
  what the dialog showed: a chat filed in another space meanwhile is not moved back. Dropping a
  space on one already in its folder leaves the folder (name, colour) as it is. Removing a never
  counted message after a restart still lowers the unread count once (a per-id record prevents a
  double decrement); that is accepted, since every caller removes only counted or cursor-covered
  messages.
- **Why**: Bug report: demo spaces showed in a real account. A drop on the chat's own space sent it
  to the first category; a space counted chats the phone had deleted.
- **Pinned by**: app/createSnowdrop.signalCli.test.ts :: never shows the demo’s seeded spaces under a
  signal-cli scope; app/createSnowdrop.test.ts :: does not re-seed spaces the user deleted;
  core/stores/spaces.test.ts and spaces.p4.test.ts; ui/features/rail/railDrop.test.ts;
  app/dataScope.test.ts; core/services/messageRequests.test.ts :: delete drops where the chat was
  filed, so a group that comes back starts in Home; journeys/test_sidebar.py ::
  dropping_a_chat_on_its_own_space_leaves_it_in_its_category,
  dropping_a_group_on_home_while_already_in_home_does_nothing,
  delete_space_dialog_counts_only_the_chats_it_has; ui/features/spaces/useSpaceMenu.test.tsx ::
  moves a space one place along the rail, and the first cannot move up nor the last down (the menu's
  Move up / Move down); core/stores/spaces.test.ts :: one placement per chat;
  core/stores/spaces.p4.test.ts :: dropping a space on one already in its folder;
  ui/features/spaces/useSpaceMenu.test.tsx :: deleting a space; ui/features/rail/useUnread.test.tsx;
  ui/features/sidebar/CategoryHeaderMenu.test.tsx; ui/features/spaces/EditSpaceDialog.test.tsx.

### S23. Space tiles show unread and mention indicators

- **Rule**: Space tiles show unread and mention indicators; muting a space keeps mentions only. A
  chat in a muted space is muted everywhere it shows: sidebar rows (badge, muted marker, attention),
  Next unread, notifications, the switcher and the rail. A chat's local entry is kept even when
  set back to defaults: its existence means the user decided, and sync never lets the phone's archive
  flag override it. Folding one scope's local data into another merges per field (the scope's own
  `archived`, even false, wins; a pin or mute it left off is filled from the incoming side, so an
  explicit unmute loses to an incoming mute, unlike archive, which the incoming side never
  overrides; recorded, not changed);
  deleting a message request forgets the chat's organisation and unread reactions.
- **Pinned by (muted space and local data)**: ui/features/sidebar/ConversationRow.mutedSpace.test.tsx;
  core/stores/local.test.ts :: local organisation upkeep.
- **Why**: Plan (spaces).
- **Pinned by**: app/App.test.tsx :: shows unread and mention indicators on space tiles; muting keeps
  mentions only; ui/features/switcher/model.test.ts :: shows only mentions for a muted space, as the
  rail does.

### S24. Sidebar footer and skeleton

- **Rule**: The sidebar footer shows an unobtrusive progress indicator while history imports; list
  skeleton shimmer pauses while off screen. While the conversation list has not loaded the main
  pane is a quiet loading state (the mark, no words); "Pick a conversation" appears once the list is
  there, in the wide and the narrow layout alike.
- **Why**: Visible import progress; an idle-CPU bug (shimmer running off screen); the boot pane
  pointed at a list that was still a skeleton.
- **Pinned by**: ui/features/sidebar/UserPanel.test.tsx (three); ui/features/sidebar/
  ListSkeleton.test.tsx :: marks the shimmer off while not intersecting; ui/features/chat/list/
  HistorySkeleton.test.tsx; ui/features/chat/ChatColumn.loading.test.tsx.

### S25. The open chat and its space

- **Rule**: A chat opens in the space it lives in (Home for a direct chat and an unfiled group): from
  the Mentions inbox as from search, the switcher and a notification, and a new group, which lives in
  Home, opens in Home even when it was made while a space was shown. The open chat stays open when it
  is moved to another space or taken out of its space (the pane keeps showing it where the user is),
  and going to the space it now lives in (or Home) shows it selected there, not "Pick a
  conversation". Deleting the space that is shown keeps its open chat open, now in Home and selected.
- **Why**: The Mentions inbox opened a chat in a space that does not list it; a moved chat was gone
  from the pane's list and its new space showed nothing open.
- **Pinned by**: app/openChatFollowsSpace.test.ts (all three); journeys/test_sidebar.py ::
  mention_from_the_inbox_opens_the_chat_in_its_space,
  moving_the_open_chat_to_a_space_keeps_it_open_and_selected_there,
  deleting_the_viewed_space_keeps_its_open_chat_open_in_home; journeys/test_dialogs.py ::
  new_group_made_inside_a_space_opens_in_home.

---

### S26. A scrolled sidebar keeps the rows in view in place

- **Rule**: When the list is scrolled down and rows come, go or move above what is in view (a chat
  below the fold gets a message and jumps to the top), `scrollTop` follows in the same frame
  (`useScrollAnchor`, a layout effect: no flicker), so the rows the user sees stay where they are and
  a click lands on the row it was aimed at. The shift most of the rows in view share decides it, so a
  chat that was in view and jumps to the top does not drag the others; the first fully visible row
  breaks a tie. At the top (scrollTop 0) nothing is compensated, so a new top row shows. A change
  the user makes (collapsing a section, opening the archive) is left alone, and keyboard focus still
  scrolls its row into view as before. The navigation drawer's list is the same list.
- **Why**: Decision: without scroll anchoring the rows moved by a row under the pointer.
- **Pinned by**: ui/features/sidebar/useScrollAnchor.test.tsx (all); journeys/test_sidebar.py ::
  a_chat_jumping_to_the_top_leaves_the_rows_a_scrolled_sidebar_shows_in_place,
  a_chat_jumping_to_the_top_leaves_the_rows_the_drawer_shows_in_place.

## C. Chat list and scrolling

### C1. Follow slack

- **Rule**: A reader within half the list's visible height (at least 120 px) of the bottom follows a
  new message; one further up is never moved. The pin and the at-bottom threshold share that slack.
- **Why**: Bug reports: the chat did not follow; then "within one short message" was too tight.
- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: the slack is half the visible height, and
  never less than the minimum; a reader up to half a page away keeps following; past it, never moved;
  the slack boundary: at it the new message is followed, one px beyond it is not; journeys/
  test_scrolling.py :: receive_while_scrolled_up (scrolled well up: the view does not move; at the
  bottom: new messages are followed); journeys/test_list.py :: follow_boundary_is_half_a_page (10 px
  inside half the list's height: followed; 10 px outside: the view and the jump pill stay put).

### C2. Follow survives the list's own smooth scroll

- **Rule**: While the list follows, only the reader scrolling up releases the pin. The list's own
  smooth scroll never does, so later messages keep following.
- **Why**: Bug report: the chat stopped following after a message.
- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: the list's own scrolling does not release
  the pin, however far the new row put the bottom; the reader scrolling up during a follow takes the
  pin away; a long jump up right after a follow began still releases the pin.
- **Amended (not pinned note was stale)**: The journey runner's WebKitGTK does smooth-scroll the
  list (about 200 ms, with intermediate frames); journeys that need that run with `motion=True`. The
  guard in `BottomPin.onScroll` is still pinned only by the unit tests; the follow itself by
  journeys/test_scrolling.py :: receive_while_scrolled_up.

### C3. Your own send scrolls into view at once

- **Rule**: A message you send scrolls into view when its pending row appears, not after the network
  send, and does not scroll again when the row settles. A list detached from the present is left
  alone (the composer jumps to the present first).
- **Why**: Bug report.
- **Pinned by**: ui/features/chat/list/useFollowOwnSend.test.tsx (all); core/services/races.test.ts
  :: jumpToPresent during loadOlder still re-anchors, so a send is visible; journeys/test_send.py ::
  send_a_message (the sent message lands in view and the composer keeps focus).

- **Amended (a send ends in view, at any zoom, with a tall draft)**: The page Zoom setting is an
  html-level CSS `zoom`. In WebKitGTK `getBoundingClientRect` then returns zoomed px while
  `clientHeight`, `scrollTop` and `scrollHeight` are layout px; Virtuoso measures its viewport with
  the former, so every "scroll to the end" landed (zoom-1) x viewport / zoom short (122 px at 125%,
  the last messages under the fold; at 150% the last row never rendered). The list is now zoom
  neutral: the scroller is un-zoomed (`zoom: 1 / --snowdrop-zoom`), its rows, header and footer
  re-zoomed, so Virtuoso and the scroll positions share one unit. Second cause: a draft growing under
  a list at its end (Shift+Enter or a fast paste) moved the viewport before Virtuoso's own measure,
  so `scrollToIndex` was aimed with stale numbers and ended about 100 px short; `scrollToBottom` now
  re-aims for up to 12 frames while the list is still pinned and short of the end (a reader's input
  cancels it). Zoom 100% with no tall draft was never broken (those scenarios all passed), which is
  why the original journey missed it: no journey combined zoom or a growing composer with a send.
  Pinned by journeys/test_send.py :: sending_zoomed_in_a_quarter_shows_the_message,
  sending_zoomed_in_by_half_shows_the_message, sending_zoomed_out_shows_the_message,
  a_tall_draft_under_a_list_at_its_end_keeps_the_end_in_view_and_sends, plus the long-chat, little
  scrolled up, far up, image, several quickly and unread-divider sends (all with real smooth scroll);
  journeys/test_daemon_sending.py :: sending_in_a_long_daemon_chat_shows_the_message_with_no_further_input;
  journeys/test_list.py :: sending_after_a_jump_far_back_shows_the_new_message.
- **Constant end gap**: The gap under the newest message is one value (the footer, space-6 = 20 px)
  however the list got there: `scroll-padding-bottom` equals the footer, so focusing the newest row
  no longer leaves it flush against the composer (it was 0.1 px; every other way was 20 px). Measured
  19.7 to 20.3 px in all eight cases. Pinned by journeys/test_layout.py ::
  the_gap_under_the_newest_message_is_the_same_however_the_list_got_there (and its zoomed variant).
- **Amended (rows are fractional px: the list ended a few px short at several zooms)**: Virtuoso
  rounds each row it measures (`Math.round` of the rect). Rows are rarely whole px (line height x font
  size x zoom: 23.2 px at 125%, 20.4 px at 110%, 37.1 px for two lines at 100%), so every row that
  rounds down leaves the model's total short of the real height by its fraction; "scroll to the end"
  of 40 rows ended 9 px (125%) or 17 px (110%) short, which journeys saw as `sending_zoomed_in_a_quarter`
  and the gap journey failing. The list now measures rows exactly (`itemSize` in `MessageList`): the
  distances are 0 to 1 px at every step. Pinned by journeys/test_send.py :: at_zoom_<n>_arrivals_and_a_send_end_on_the_newest_message
  for 67, 75, 80, 90, 95, 100, 110, 125, 150, 175 and 200 % (arrivals followed, the gap 20 px, a send
  in view). The conversation "not opening" at 175 and 200 % was the narrow layout's sidebar drawer
  covering the row the journey clicked, not the app. At 100 % the same rounding left 60 two-line rows
  (37.1 px each) short of the end: journeys/test_send.py ::
  sending_after_many_two_line_messages_at_100_percent_ends_fully_in_view (seen failing with `itemSize`
  removed: "the arrivals were not followed to the very end"). Opening: a list opened at its end now keeps
  aiming at it like a send does (`scrollToBottom`: bounded frames, ended by the reader's input, and
  after two frames still short it goes to the scroller's real end). A chat left and opened again settled
  4 px short before (and 238 px short once under load): journeys/test_send.py ::
  a_chat_opened_again_ends_at_its_very_end (seen failing first).
- **Amended (a send answered slowly, as real signal-cli answers; not reproduced)**: A report said a
  send at 100 % zoom on the desktop app with real signal-cli did not scroll the list to the message.
  Everything the user's case could differ in was modelled and a send ended on its message, in full,
  above the composer, every time: the answer taking 120 ms, 1.2 s (`setSendDelay`); a history of long,
  short and picture rows (pictures with and without known dimensions, so rows settle late); a 400
  message stored chat with unloaded older pages and a slow history; a full-HD window and text sizes 13
  and 17 (fractional row heights; not kept as journeys, they passed); a picture, three sends in a row,
  a five-line draft (the composer shrinks on send) and a reply (its bar closes) each over a slow
  answer; a few unread messages (the New divider goes when the reply reads them); a reader who wheels
  up and back down first. The row keeps its key (the nonce) across the pending to sent swap, so the
  list sees an update, not a new row; signal-cli sends no sync echo to the device that sent. The "in
  view" check of these journeys now also requires the message to end above the composer's top, not
  only inside the list. Pinned by journeys/test_send.py ::
  a_send_answered_after_a_second_still_shows_the_message,
  a_send_answered_within_the_follow_scroll_still_shows_the_message,
  sending_in_a_realistic_history_after_a_slow_answer_shows_the_message,
  sending_in_a_long_stored_chat_over_a_slow_answer_shows_the_message,
  answering_a_few_unread_messages_over_a_slow_answer_shows_the_message,
  sending_after_reading_up_the_list_and_wheeling_back_down_shows_the_message,
  a_slow_send_with_a_picture_shows_the_message, several_slow_sends_end_on_the_last,
  a_tall_draft_sent_over_a_slow_answer_shows_the_message, a_slow_reply_shows_the_message. Seen while
  testing, under a loaded machine: a chat opened with a few unread messages once settled 238 px short
  of its end (the unread rows below the fold) and nothing re-aimed it; a send from there still lands
  (C3, "little scrolled up"), but opening has no re-aim loop like `scrollToBottom`'s. Not fixed here.

### C3a. A list left short of its end is recorded (temporary diagnostic)

- **Rule**: The list holds the end once it landed there or was sent there (own send, a followed arrival,
  jump to present, opened at the end), until reader input, a press that scrolls up, or a deliberate move.
  Holding it and more than 1 px short 400 ms after the last scroll or height change, it logs one
  `list-end-short` warning (`ui` scope) with the last 30 events, at most one per 10 s. It scrolls
  nothing. Numbers and fixed words only.
- **Why**: Bug report: a message sometimes ends up partly below the view. The cause is unknown (not
  reproduced), and correcting the position without knowing it was rejected.
- **Temporary**: Remove `endWatch.ts`, `useEndWatch.ts` and their calls once the cause is found.
- **Pinned by**: ui/features/chat/list/endWatch.test.ts; journeys/test_scrolling.py ::
  a_list_left_short_of_its_end_is_recorded_once, reading_and_a_normal_exchange_record_nothing.

### C4. Jump pill

- **Rule**: "Jump to latest" shows as soon as someone else's message arrives below a scrolled-up
  reader, never for your own send, never at the bottom, and hides on reaching the bottom or on a jump.
- **Why**: User request.
- **Pinned by**: ui/features/chat/list/useArrivalsBelow.test.tsx (all eight); journeys/
  test_scrolling.py :: receive_while_scrolled_up; ui/features/chat/list/JumpToPresent.test.tsx (the
  label: "Jump to latest", the count with its singular and plural, 99+).

### C5. Bottom pin while rows settle

- **Rule**: A list opened at the bottom stays pinned while images and fonts settle; one opened at the
  unread divider or a jump target does not, even when its end lies within the follow slack: until the
  reader moves it (wheel, touch, a key in the list, its scroll bar), reaches the very bottom or jumps
  there, it is held where it opened, and is not "at the bottom" for read tracking either (C7). A list
  held at the divider or a jump target (C14) also requests no older page (C6) until it is released: the divider is the first
  row of the loaded unread run, so an older page moves it, and putting the view back on it by
  scrolling lands wherever the unmeasured rows above happen to settle. It re-pins when the composer
  grows only if it was holding the bottom.
- **Why**: Plan (the newest message half hidden).
- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: a list opened at the bottom holds it while
  rows settle; a list opened at the unread divider or a jump target does not; opened at the divider
  with its end within the slack: settling rows do not pin it; a reader released from the divider
  within the slack follows again; a list held at the divider is released by reaching the very bottom,
  or by a jump there; re-pins when the composer grows only if it was holding the bottom; ui/features/
  chat/list/MessageListWiring.test.tsx :: reports the reader moving the list; journeys/test_list.py ::
  opened_at_the_bottom_stays_there (the newest row grows after it was measured, and the composer
  grows under the list: the end stays in view), opened_at_the_unread_divider_is_not_pulled_down (rows
  settling and a row below growing: the view stays at the divider, the messages stay unread);
  opened_at_the_unread_divider_stays_when_older_history_loads, ..._stays_with_compact_rows,
  opened_at_a_short_unread_run_stays_when_older_history_loads (the chat stays at its divider while
  the older page waits, and scrolling up then loads it); ui/features/chat/list/prefetch.test.ts ::
  defers the older page, rather than requesting it, while the list is held at the unread divider.
  journeys/test_list.py :: composer_growing_under_a_scrolled_up_reader_keeps_their_place (the message
  being read stays put and the list is not re-pinned).
- **Not pinned**: a late-loading image itself. Demo images reserve their box from the attachment's
  size, so nothing settles late by itself; the journeys grow a row from the page instead.

### C6. History prefetch

- **Rule**: Older pages (and, after a jump, newer ones) load when the rendered range is within 24
  rows of the loaded window's edge, not at the literal edge; never once history has run out or the
  window is anchored to the present.
- **Why**: Scroll stalls the user noticed.
- **Pinned by**: ui/features/chat/list/prefetch.test.ts (all six); ui/features/chat/list/
  MessageList.test.tsx :: requests the next page before the reader reaches the physical top,
  coalescing repeat triggers; journeys/test_list.py ::
  scrolling_up_loads_older_messages_without_a_jump (a 400-message history, three pages: each loads
  while the reader is still a screen or two from the top, and the message being read does not move
  when it arrives); journeys/test_list.py :: newer_pages_load_while_scrolling_down_after_a_jump (a
  jump to the oldest search result in a 400-message chat, then the wheel until the newest message).

### C7. Read tracking

- **Rule**: A chat is marked read only while its bottom is visible and the window is focused;
  arrivals while scrolled up stay unread. Within the follow slack of the end (C1) is close enough to
  auto-read an arrival, which is followed into view, but messages that are already unread wait until
  the newest message is wholly on screen (a reader who scrolled up and came back part of the way, or
  Esc from the composer scrolling a row into view, has not seen them). That is measured on the
  newest row, not the scroll end: the list's footer and the TUI shell's padding are not messages,
  and the list's own scroll to the end can stop short of them. A reaction or vote on your own
  message counts as news that is read only when the chat is on screen, and it too waits until the
  newest message is on screen.
- **Why**: Signal parity; plan.
- **Pinned by**: ui/features/chat/list/useReadTracking.test.tsx (all six); ui/features/chat/message/
  useHistoryRead.test.tsx :: waits for both focus and actual intersection, and ignores stale observer
  callbacks; ui/features/chat/list/useReadTracking.test.tsx :: waits for the newest message to be on
  screen, not just within the follow slack of the end; journeys/test_scrolling.py ::
  scrolled_part_way_back_stays_unread, arrivals_while_the_window_is_away_stay_unread (real window
  focus events); journeys/test_appearance.py :: tui_opening_an_unread_chat_reads_it.
- **Not pinned**: real IntersectionObserver for history pages (useHistoryRead).

### C8. Unread divider and "N new messages" bar

- **Rule**: The divider sits before the first unread message from others that is not deleted
  (deleting the unread messages leaves no divider, on screen or after reopening), ordered by arrival,
  not by the sender's clock. It is snapshotted when the chat opens, so later auto-read does not move
  it. A message read on arrival (the user was looking at the chat, N4) does not start a divider: while
  the marker sits at the newest message and nothing is unread, it follows such arrivals
  (`SyncService.followReadMarker`). Messages that arrive unread (scrolled up, window hidden, covered
  by Settings or the photo viewer) still get the divider above the first of them, and a divider shown
  stays where it is while they are read. The marker follows the read position when the user's own
  send marks the chat read (with nothing unread), so a reply that is read on arrival after your own
  message starts no divider either; messages replayed by a catch-up into a chat being viewed at the
  bottom are read on arrival with no divider, while a chat that is not viewed keeps its divider.
- **Why**: Plan (chat list behaviours); as in Discord and Signal Desktop, a message watched arriving
  is not "new"; a divider above deleted placeholders pointed at nothing.
- **Pinned by**: core/domain/groupMessages.test.ts :: places the new-messages divider before the first
  unread from others; orders the new-messages divider by arrival (seq), not the sender clock; puts the
  divider above the first unread message that is not deleted, or nowhere; core/stores/messages.test.ts
  :: moves the divider when the message it sits above is deleted, and drops it when none is left;
  core/services/services.test.ts :: snapshots the unread marker on open; core/services/readSync.test.ts
  :: a message read on arrival does not start a New divider: the marker follows it; a message that
  arrives unread keeps the marker, and what is read later does not move it; a reply read on arrival
  after your own message starts no New divider: the marker follows your send; a divider shown above
  unread messages stays where it is when you reply; messages replayed by a catch-up into the chat
  being viewed are read on arrival, with no divider; a chat not viewed keeps its divider; ui/features/chat/list/
  MessageListHooks.test.tsx :: reports a divider above the rendered range when its row is not mounted;
  ui/features/chat/lib/lib.test.ts :: counts a list sharing only a floating item as replaced (the
  divider moves with the loaded unread run, so it never anchors the list); journeys/test_list.py ::
  opened_at_the_unread_divider_stays_when_older_history_loads (C5).
  ui/features/chat/list/NewMessagesBar.test.tsx :: jumps to the divider when its count is pressed;
  is hidden while the divider is loaded and not above the view; Mark as read reads the chat and hides
  the bar, but keeps the divider marker where it was; brings the bar back for what arrives after Mark
  as read, and then jumps to the present.
- **Amended 2026-12-15: the marker is taken when the chat is selected.** The list picks where to open
  (the divider or the end) in the render that selects the chat; `HistoryService.open` runs from an effect
  after it, so the list used the previous visit's marker and a chat read to its end opened again at an
  old divider position, short of its end. `createSnowdrop` now snapshots the marker on selection
  (`HistoryService.snapshotUnreadMarker`). Tests: app/createSnowdrop.unreadMarker.test.ts;
  journeys/test_send.py :: a_chat_opened_again_ends_at_its_very_end.

### C9. Message grouping

- **Rule**: Consecutive messages from one author within 7 minutes group; day dividers and system
  messages break groups; replies get a full header.
- **Why**: Plan (message layout).
- **Pinned by**: core/domain/groupMessages.test.ts (all).

### C10. Ordering by arrival

- **Rule**: Messages are ordered by local arrival sequence, never by the sender's timestamp.
- **Why**: Bug: skewed sender clocks buried messages.
- **Pinned by**: core/stores/messages.test.ts :: orders by seq across pages and live appends;
  core/domain/groupMessages.test.ts :: orders the new-messages divider by arrival (seq), not the
  sender clock; core/stores/conversations.test.ts :: counts a message from a sender with a skewed
  clock.
  core/persistence/MessageRepository.test.ts :: backfills older history below existing seqs;
  core/stores/messages.test.ts :: puts a backfilled page below everything stored, whatever the
  senders' clocks say.
- **Not pinned**: nothing.

### C11. The tab stop follows the newest message

- **Rule**: The list is one tab stop. It is the newest message when the chat opens and follows newer
  messages until the user moves it, never while that row has focus. Leaving the composer with Esc
  lands on the newest message, not a row that has scrolled away. When a sent message replaces its
  pending row, the tab stop and focus move to the sent row, so Esc right after Enter still works;
  the row itself stays on the page through the swap (a row asked for an id the store has just
  dropped keeps showing the last message), so focus never falls to the page, not even for a frame.
  The same when the list remounts because its window was replaced (messages arriving in a chat that
  had none, a jump outside the window, a reload): if focus was in the list (a row or the scroller)
  and falls to the page, it goes to the new current row, else the scroller, for about 20 frames
  counted from the remount, and never when focus is anywhere else.
- **Why**: Bug reports: Esc from the composer scrolled then snapped back; Esc right after sending
  selected nothing; Alt+Up/Down or the switcher into a chat whose messages loaded late left focus on
  the page.
- **Pinned by**: ui/features/chat/list/MessageList.test.tsx :: an untouched tab stop follows new
  messages, so focus() lands on the newest; a tab stop the user moved stays put when a new message
  arrives; the focused newest row keeps its marker when a new message arrives; focusLatest() always
  lands on the newest message and scrolls it into view; ui/features/chat/list/
  MessageList.sendSwap.test.tsx :: keeps the tab stop and focus on the message when its id changes;
  ui/features/chat/message/MessageItem.swap.test.tsx :: stays on the page with its focus until it is
  given the new id;
  ui/features/chat/list/MessageList.remountFocus.test.tsx (focus follows a remount long after the
  list opened; not taken from another field); journeys/test_keyboard.py ::
  alt_arrow_into_a_slow_loading_chat;
  ui/plugins/vim/vim.integration.test.tsx :: returns to the newest message, not wherever the list was
  last left, when leaving an empty composer; journeys/test_keyboard.py :: esc_from_the_composer;
  journeys/test_keyboard.py :: esc_right_after_sending.

### C12. Current-message marker

- **Rule**: The keyboard or Vim current message carries a visible marker (`data-current`), safe in
  WebKitGTK (not `:focus-visible`), and the marker is on the right row, not the previous one.
- **Why**: Bug: WebKitGTK does not show `:focus-visible` on programmatic focus.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: marks the current row with a stable
  data-current attribute, not the previous one; journeys/test_keyboard.py :: esc_from_the_composer
  (checks `data-current` on the focused row, stays put, arrows move it), current_message_is_painted
  (the current row's computed accent bar and background, moving with the arrows, and a row focused by
  a mouse click, which is not `:focus-visible`, paints too).
- **Not pinned**: how the marker looks to the eye (a screenshot comparison would). In the runner's
  WebKitGTK 2.54 a script-focused row after a key does match `:focus-visible`, so only the
  click-focused row shows the original bug.

### C13. Hover and flash are exclusive across the list

- **Rule**: A row scrolled out from under a still pointer never leaves a stale hover. Keyboard focus
  also activates a row; a mouse click inside does not. The keyboard highlight goes out as soon as
  focus turns up anywhere else, even when WebKitGTK moved it off the row without a blur (a resize).
- **Why**: Plan bug (stale hover after scrolling).
- **Pinned by**: journeys/test_list.py :: hover_follows_a_pointer_the_list_scrolls_under (a still
  pointer, real wheel, then the hovered row carried out of the rendered range and back: one hover bar,
  on the row under the pointer), one_row_flashes_after_a_jump (a second quote click moves the flash:
  never two rows); ui/features/chat/message/
  MessageItem.focusLoss.test.tsx :: goes out when focus turns up elsewhere without the row being
  blurred; ui/features/chat/list/rowState.test.tsx (one hovered and one flashing row, a late leave
  ignored, only the rows whose own flag flips re-render).
- **Not pinned**: WebKitGTK sends the leave of a row that scrolls out from under the pointer, so the
  per-row flags this replaced are only caught once the row leaves the page and returns.

### C14. Jump to a quoted, pinned or found message

- **Rule**: Clicking a quote (or Enter on it) jumps to and focuses the original, and says so when it
  isn't stored locally. A second quick jump cancels the first pending focus; a stale failed jump
  never clears a newer one; the flash timer is cleared on unmount. The jump re-aims until the
  target is on screen and the list holds still, and a target not drawn yet is focused once it is,
  unless focus has moved meanwhile (MessageListHooks.test.tsx).
- **Why**: Plan; bug fixes for racing jumps.
- **Pinned by**: ui/features/chat/list/MessageList.test.tsx :: loads history around an old message
  and detaches from the present; a second quick "jump to" with focus cancels the first pending focus
  instead of landing on it; says so when the quoted message is not stored locally; ui/features/chat/
  list/MessageListHooks.test.tsx :: lets a stale request clear nothing once a newer target is set;
  releases the flash timer when the list unmounts; ui/features/chat/ChatController.test.ts (3).
- **Search results follow the chat**: the results of the chat search (Mod+F) are searched again
  whenever the chat's loaded messages change in a way that can alter them (a message added or
  removed, deleted, edited; not a receipt, status or reaction), without the loading skeleton: a message deleted for
  everyone, for you or expired leaves the list, a new match joins it, and the result you are on
  stays the same element. Pinned by ui/features/chat/header/SearchPanel.test.tsx :: follows the
  store: a message deleted for everyone leaves the results, a new match joins them; journeys/
  test_keyboard.py :: search_results_drop_a_message_deleted_for_everyone. Not pinned: a message
  outside the loaded window (an old one deleted on the phone) stays listed until the search runs
  again.
- **A jump target stays where the list opened**: a window opened around a quoted, pinned or found
  message (`HistoryService.jumpTo` replaces the window with a page around it; nothing between it and
  the present is loaded) is held there like the unread divider (C5): no older page is requested until
  the reader moves the list. A page prepended while the virtualiser is still settling on the target's
  index moved the index it landed on, so a far-back target (the second of two found messages) ended
  off screen, not flashed or focused. Pinned by ui/features/chat/list/MessageList.test.tsx :: a jump
  target stays where the list opened (C14); journeys/test_list.py ::
  second_far_back_search_result_is_reached.
- **What the searches match**: the message as displayed, a mention as `@name` (found with or without
  the `@`, in the chat and in all chats; the result marks the same text), case, diacritics and
  Unicode normal forms ignored ("cafe" finds "Café", an NFC query an NFD message and back; the
  result marks the original characters). The text is folded a code point at a time with a small
  cache (`core/domain/searchText.ts`). Pinned by core/domain/searchText.test.ts;
  core/persistence/MessageRepository.test.ts (mention, diacritics); ui/features/search/model.test.ts;
  journeys/test_keyboard.py :: search_finds_a_message_by_the_name_it_mentions.
- **Search all chats (Mod+Shift+F)**: matches chats by name including archived ones, marked
  "Archived" and ranked after live ones as in the quick switcher (S21); message results are newest
  first by the time sent (an imported or late message sorts by when it was sent, and the 50 results
  are the 50 most recent matches, which means the whole history is scanned, results streaming in as
  it goes); the results follow live changes (a message deleted or edited out of the match leaves, an
  edited one updates its snippet, a new match joins in sent-time order, cut to 50) from the
  messages the stores hold, with no new scan of storage (one scan per query; a result the stores do
  not hold stays as found unless it was deleted or expired: a message removed outside every loaded
  window of its chat still reaches `gone`, and a removal in a chat nobody has open (no window, so the
  messages store is left alone) is noted in the `removals` store, so its result leaves too; a dropped result is not replaced by a 51st match
  until the query changes), and the highlighted result moves to the next, else the previous, when it
  leaves. Retyping the same query after clearing keeps its earlier results on screen while the scan
  runs again (no blank flash; the scan's partial results do not replace them, only the final list
  does). A snippet never cuts a surrogate pair at either end. A long
  unbroken query wraps inside the "No results for" line. Pinned by ui/features/search/
  GlobalSearch.test.tsx (archived, live changes with no second search; a result deleted or expired in a
  chat never opened leaves; retyping the same query keeps the results); ui/features/search/model.test.ts :: followMemory, never cuts a surrogate pair
  in half; core/stores/messages.test.ts :: remembers an id removed outside every loaded window as
  gone; ui/features/switcher/model.test.ts ::
  searchConversations; core/persistence/MessageRepository.test.ts :: orders matches across
  conversations by the time sent; IdbMessageRepository.search.test.ts; journeys/test_dialogs.py ::
  global_search_no_results_text_stays_inside_the_dialog.
- **The chat search panel and focus**: a result with focus that leaves the results (deleted for
  everyone, edited out of the match) hands focus to the next result, else the previous, else the
  field, never the page (M15). The field takes focus when the user opens the search, not when the
  panel remounts between the page and a sheet (focus stays where it was; from inside the panel it
  moves to the same element). A long unbroken query wraps inside "No messages match". The search is
  the chat's own: another chat opening (sidebar, switcher, the open chat deleted) closes it and
  forgets what was typed, as in Signal Desktop. The panel's chunk is requested when the app is idle
  after boot, so the first Mod+F of a session opens it at once and keeps the keys typed after it.
  Pinned by ui/features/chat/header/SearchPanel.test.tsx (hand-off, opening vs moving);
  ui/features/chat/SearchSlot.preload.test.tsx; src/test/shell.test.tsx :: the chat search closes when
  another chat opens; journeys/test_keyboard.py :: search_result_with_focus_that_leaves_hands_focus_on,
  search_no_match_text_stays_inside_the_panel; journeys/test_sidebar.py ::
  narrowing_with_search_open_keeps_focus_in_the_composer.
- **The Pinned messages list follows the chat the same way** (`header/chatSignature.ts`, shared with
  the search): while the popover is open, a pin removed, a pinned message deleted for everyone or
  expired leaves the list and a new pin joins it, quietly (no loading skeleton). Pinned by
  ui/features/chat/header/PinnedPopover.test.tsx; journeys/test_keyboard.py ::
  pinned_list_drops_a_message_deleted_for_everyone. Not pinned: a message outside the loaded window
  stays listed until the popover is opened again.

### C15. Dates follow the system locale

- **Rule**: Day dividers, timestamps, relative dates and gallery months use the system locale; clock
  times follow the 12/24 h setting. Relative times refresh when the window regains focus.
- **Why**: User request.
- **Pinned by**: core/domain/misc.test.ts :: orders dates by the locale, not always day-first; formats
  12/24h clocks; core/domain/gallery.test.ts :: words month headings in the given locale;
  ui/hooks/useNow.test.tsx :: catches up when the window gets focus.

### C16. Jumbo emoji

- **Rule**: Emoji-only messages render large; a message of just digits, `#` or `*` does not;
  text-presentation symbols are not large unless they carry the emoji selector; keycaps and flags
  are; a custom emoji counts as one unit.
- **Why**: Bug reports.
- **Pinned by**: ui/features/chat/message/MessageBody.test.tsx :: detects emoji-only messages for
  jumbo display; never shows digits, # or * large on their own, but does show keycaps and flags; does
  not show text-presentation symbols large unless they carry the emoji selector; counts a resolvable
  custom emoji as one unit for jumbo display.
  journeys/test_list.py :: jumbo_exceptions_and_inline_custom_emoji (a heart with its selector is
  large; digits and plain text are not; a custom emoji in a sentence sits in the line at the text's
  size), jumbo_emoji_are_shown_large (a plain emoji is large in WebKitGTK too: `JUMBO_GRAPHEME` has no
  lookbehind, which JavaScriptCore does not match on a property escape after a surrogate pair).
- **Not pinned**: a custom emoji alone in a message (jumbo) in real layout.

### C17. Links

- **Rule**: http(s) URLs link safely. Bare domains link (https, text as typed) as in Signal Desktop;
  balanced closing brackets stay in the address, prose brackets don't; emails, IPs, file names and
  non-http schemes do not link; a domain split by a custom emoji, mention or formatting does not link;
  links stop at bidi controls and drop trailing curly quotes, CJK punctuation and ellipsis; a link
  inside a hidden spoiler is unreachable until revealed.
- **Why**: Signal Desktop parity and bug reports.
- **Pinned by**: ui/features/chat/lib/links.test.ts (all); ui/features/chat/message/
  MessageBody.test.tsx :: links bare domains and keeps balanced brackets, leaving prose brackets
  outside; never links a domain split by a custom emoji or by formatting; keeps a link inside a
  hidden spoiler out of reach until the spoiler is revealed.

### C18. Spoilers

- **Rule**: A spoiler is hidden until clicked or revealed from the keyboard, also inside or across
  monospace (code shows nested styles; a mention in it reads "@name"). Hidden text cannot be
  selected, so a drag-copy does not carry it; revealed text copies normally. The "Copy message
  text" and "Copy as Markdown" actions are the user's explicit choice and keep the spoiler's text.
- **Why**: Signal parity; a spoiler under monospace leaked. (Previews, announcements, quotes and
  notifications never reveal one: S13.)
- **Pinned by**: ui/features/chat/message/MessageBody.test.tsx :: hides spoilers until activated by
  click; reveals spoilers from the keyboard; MessageBody under monospace (all).

### C19. Stickers

- **Rule**: Stickers render as the image alone at 120 px (bubble up to 160 px) with a fixed-size
  placeholder and no hover zoom; they fall back to the history backup image, then an emoji chip;
  previews, notifications and quotes say "Sticker"; clicking opens the pack dialog.
- **Why**: User requests (120 px, drop the hover zoom).
- **Pinned by**: ui/features/chat/message/StickerBubble.test.tsx (all);
  ui/features/conversation/preview.test.ts :: describes a sticker, with its emoji when known;
  core/services/NotificationService.test.ts :: summarises a sticker, with its emoji when known.
- **Not pinned**: the 120 px size and no hover zoom (CSS); a journey measuring the rendered sticker
  would pin them.

### C20. Link preview cards

- **Rule**: Received previews render as cards only when the URL is in the text and http(s). The
  domain label drops "www."; wide images go full width, near-square ones become a thumbnail. In an
  unaccepted request the card is inert (no link, no image fetch).
- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/message/LinkPreviewCard.test.tsx (all six); ui/features/chat/
  message/messageRequestMedia.test.tsx :: shows the card without a link and without fetching its
  image.

### C21. Delivery marks

- **Rule**: Own messages show sent, delivered and read marks; a group row shows the highest status any
  recipient reached; failed sends show no mark; read marks are hidden when the phone has read receipts
  off; Message details lists who read, who was delivered to, who was only sent to and who was not
  delivered to.
- **Why**: Feature request; Signal parity.
- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: shows an accessible mark after the
  timestamp, reflecting the message status; shows no status mark for a failed send; is hidden when
  Settings → Privacy → "Show read receipts" is off; ui/features/chat/message/MessageDetails.test.tsx
  (all); core/services/services.test.ts :: a group row shows "read" once any one recipient has; core/
  stores/privacy.test.ts :: hides read marks while the phone has read receipts off.

### C22. Pending messages

- **Rule**: A pending message shows muted text and a "Sending" clock, not 60% opacity.
- **Why**: Accessibility polish (low-opacity text failed contrast).
- **Pinned by**: ui/features/chat/message/MessageItem.pending.test.tsx (the pending mark and the
  "Sending" clock, no fade, both gone once sent); journeys/test_list.py ::
  pending_message_is_muted_with_a_clock (the muted text colour, opacity 1, the clock, then the normal
  colour once sent).

### C23. Disappearing timers

- **Rule**: Incoming timers start when read (at the phone's read time for a read sync, never from the
  future); outgoing ones start at send time, not at acknowledgement; unread messages never expire
  however long they sit; purges recur after startup. A message goes at its own time, not at the next
  beat of the periodic purge (30 s): the purge is also scheduled for the earliest `expiresAt` of any
  stored message, re-armed after each purge and whenever an earlier one appears; the beat stays as a
  backstop. History never shows a message that is already past its expiry (after a restart, before
  the first purge ran): a page read, and a page backfilled from the archive, leaves it out and has it
  purged. The periodic purge handles every due message (500 at a time, yielding between batches),
  like startup; a message whose delete fails is skipped for that beat and does not stop the others,
  and the ones purged are always remembered (so the archive never brings them back). The countdown on a row follows
  the minute clock (a read-timer one does not). Stopping the sync (sign-out, account switch) ends a
  purge in flight too: it re-arms no timer and purges nothing more.
- **Why**: Signal parity; a user bug.
- **Pinned by**: core/services/activity.test.ts :: starts it when the phone reads the message; counts
  the timer from the phone’s read time, so a long-due message goes at once; is the conversation’s
  timer when the send goes out, not when it is acknowledged; purges on schedule long after the
  connection finished starting; core/services/ExpiryService.test.ts :: purges a message with a timer
  longer than the beat at its time, not at a later beat; does not re-arm a timer when stopped during
  a purge; purges nothing once stopped, whatever was in flight; arms the next expiry found in the repository
  after a purge; core/persistence/MessageRepository.test.ts :: reports the earliest expiry of any
  stored message; core/services/services.test.ts :: never shows a message already past its expiry,
  and has it purged; never shows a backfilled message already past its expiry, and has it purged;
  core/services/ExpiryService.test.ts :: tombstones the messages purged before one whose delete
  fails, and skips that one this beat; purges every due message on a beat, in batches;
  journeys/test_expiry.py :: a_message_with_a_long_timer_goes_when_its_time_is_up
  (slow tier); ui/features/chat/message/MessageMeta.test.tsx :: a disappearing
  countdown follows the clock, a read-timer one does not.

### C24. Unread reactions and votes

- **Rule**: Reactions and poll votes from others on your messages are tracked as unread news, never
  as a message; reading the chat sends a sync-only read for each target. A reaction that beat its
  message (an own message synced from the phone, or one of your sends not yet acknowledged) counts
  as news when the message turns up, the same either way; a poll vote or end that beat its poll
  does the same.
- **Why**: Signal parity.
- **Pinned by**: core/services/activity.test.ts :: reads a reaction at once while the chat is on
  screen, and syncs it as a read of the target; sends the reaction sync next to the receipts for
  unread messages, never as a receipt; only counts someone else’s reaction to the user’s own message,
  once per emoji; reads a vote at once on screen, and syncs it as a read of the poll; keeps a vote
  unread while away, and never counts it as a message; counts a reaction that beat the
  acknowledgement of a send as news, like a synced send.

### C25. A reader's place holds while rows above change size

- **Rule**: A reader scrolled up stays on the message they are reading when rows above the view
  change size: a reaction added or removed, an edit that makes a message taller or shorter, a delete,
  the history skeleton giving way to the start of the chat. The list keeps the first message in view
  at the same distance from the top of the list (`list/readingAnchor.ts`). It does nothing while the
  reader is scrolling (the virtualiser looks after the rows it measures then; a scroll event within
  100 ms; the scroll event of the list's own correction is not the reader's, so two changes less than
  100 ms apart are both corrected), while older history is being prepended (the virtualiser keeps the view, C6), for a list
  pinned to the bottom (C1, C5: its end stays in view) or held where it opened at the unread divider
  or a jump target (C5: until the reader moves it).
- **Why**: Bug found by exploring live events: the virtualiser compensates for a row changing size
  above the view only while the reader is scrolling up (its upward compensation ends 50 ms after the
  last scroll event), so a reaction on an older message pushed the message being read down by the
  height of the new row.
- **Pinned by**: ui/features/chat/list/readingAnchor.test.ts (including: does not take its own
  correction for the reader scrolling); journeys/test_list.py ::
  reaction_on_a_message_above_the_view_does_not_move_the_reader (reactions, two back to back, a tall
  edit and a delete on messages above a reader who scrolled up).
- **Density switch** (removed in H18, there is one layout now): changing every row's height was measured to keep the first message in view within a pixel, so the anchor already covers any such change. A reader within the follow slack of the end is pinned to it (C1), not anchored.
- **Not pinned**: a list held at the divider or a jump target is left to C5, so a row above it
  changing size there still moves the view. A composer growing under a scrolled-up reader is
  pinned by journeys/test_list.py :: composer_growing_under_a_scrolled_up_reader_keeps_their_place (C5).

---

## M. Message actions and keyboard

### M1. One permission table

- **Rule**: One pure rule set (`messagePermissions` / `MESSAGE_ACTIONS`) gates every action for the key
  handler, command handler, context menu, hover bar and ArrowUp. Reply needs a chat you can write in;
  Edit is hidden on failed or pending messages; failed sends offer only Retry and Discard.
  The actions that send something to the other side (React, Edit, Pin and Unpin, Delete for
  everyone, an admin's delete) follow whether the chat can send (`canCompose`: accepted, not blocked,
  not a group you left, not an announcement group you cannot write in), the same in all three
  states, on the bar, the menu, the keys and Vim; Copy, Delete for me, Message details, Forward and
  Reply where the chat allows it stay. Forward stays in a blocked chat (it sends elsewhere); it is
  off in a request, where media is held back.
- **Nothing is sent into a chat that cannot be sent to**: blocked, a group left, an announcement
  group the user may not write in (`sendRefusal`). Every `SendService` path that sends into a
  conversation (a message, sticker or poll, Retry and Send anyway, an edit, a reaction, a pin, Delete
  for everyone, an admin's delete, a poll vote, ending a poll, and a change queued on a message that
  was still sending) asks at the moment of sending and refuses: the sends and Retry reject with a
  user error that says why (the composer or a toast shows it, a failed message stays failed), the
  others return false (or `failed` for a vote) and change nothing. A message request is not refused:
  writing to it accepts it, and its author may still end their own poll. The UI follows the same
  rule: a failed message in such a chat loses Retry and Review safety number (and the hover bar's and
  menu's Retry), keeps Delete, and unblocking brings them back; ending your own poll goes. What
  closes with the permission is in M15. The disappearing-messages timer and group edits
  (`updateConversation`) are on the list too, refused in a blocked chat or a group left
  (`changeRefusal`; an announcement-only group doesn't refuse them, since who may edit its details is
  its own permission): nothing reaches the transport, the timer control is disabled in the
  conversation menu there, and a change that gets through anyway says the refusal's own words in a
  toast, not "check the connection".
- **Why**: Bug report: the surfaces disagreed about what was allowed; Retry, an open editor and a
  Delete for everyone question all sent into a chat blocked on the phone meanwhile.
- **Pinned by**: core/domain/messageActions.test.ts (all nine); ui/features/chat/message/
  actions.test.tsx :: drives the menu from the table entry, not from its own gate; ui/features/chat/
  message/MessageItem.rules.test.tsx :: offers reply from the key, the menu and the bar where there is
  a composer; does not edit a failed message from the key either (the menu never offered it);
  core/domain/messageActions.test.ts :: offers no sending action where the chat cannot send;
  ui/features/chat/message/MessageItem.refusals.test.tsx :: offers no reaction, edit, pin or delete
  for everyone where you cannot send; journeys/test_dialogs.py ::
  a_group_you_left_offers_no_sending_actions_on_a_message;
  core/domain/messageActions.test.ts :: what stays and what goes where the chat cannot be sent to (all
  four); core/services/sendRefusal.test.ts (all); ui/features/chat/message/actions.test.tsx ::
  a blocked chat keeps Forward (it sends elsewhere) but offers nothing that sends into it, nor Retry;
  ui/features/chat/message/MessageItem.blocked.test.tsx :: a failed message loses Retry and Review
  safety number, keeps Delete; unblocking brings them back; journeys/test_dialogs.py ::
  a_failed_send_offers_no_retry_once_the_chat_is_blocked;
  core/services/sendRefusal.test.ts :: refuses a disappearing-messages change in a blocked chat and in
  a group that was left; lets a member change the details of an announcement group whose details
  every member may edit; ui/features/conversation/timerRefusal.test.tsx (both).

### M2. Edit limits

- **Rule**: Own messages with text can be edited within 24 hours, up to 10 edits; note-to-self is
  exempt; stickers, polls and voice messages are not editable. The editor keeps its text and says why
  when refused; the Edit button disappears when the window closes while the row is on screen.
  E on a message that cannot be edited says why (a toast: "Messages can only be edited for 24
  hours.", "This message can't be edited.", "You can't edit messages in this chat.") and types
  nothing into the composer. The inline editor compares what is saved with the message as it is now,
  not as the editor opened it: after another device edits the message, text that differs from its
  current body is sent, text equal to it closes without sending. Incoming edits to messages older
  than 48 hours are dropped.
- **Why**: Signal parity.
- **Pinned by**: core/domain/editing.test.ts (all); ui/features/chat/message/MessageItem.rules.test.tsx
  :: stops offering Edit in the bar once the window closes while the row is on screen; says why when
  Edit is pressed on a stale row, and does not open the editor; core/services/services.test.ts ::
  refuses an edit once the 24 hour window has closed; drops an edit that reaches the server more than
  48 hours after its message; ui/features/chat/message/MessageItem.refusals.test.tsx :: says why E does
  nothing on your own message past the window, and types nothing; ui/features/chat/message/
  MessageEditor.test.tsx :: compares with the message as it is now; closes without sending when the text
  equals the message as it is now; journeys/test_keyboard.py ::
  an_edit_saved_after_another_device_edited_the_message_is_sent.

### M3. Delete

- **Rule**: Delete for everyone is offered only within 24 hours (never in note-to-self). Delete on
  your own message deletes for everyone, on someone else's deletes for you; it asks first with the
  destructive button focused. Ctrl+Shift (or Cmd+Shift) skips the question on the key
  (Ctrl+Shift+Delete, read from that key press, so it works on a clicked row too) and on the hover
  bar, which shows the quick delete while Ctrl+Shift is held and keeps it across messages after a
  delete. Shift alone never skips it, and Backspace no longer deletes (it stays the row's key, so
  nothing is typed). The message menu's Delete always asks. A message you
  delete for yourself that nobody has read also leaves the chat's unread count.
- **Why**: Signal parity; bug report: Shift reset after each delete. Later (2026-12-09) a message
  was deleted for everyone by accident, so one modifier and a key that is also used for editing
  text were too easy to hit.
- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: Delete asks first, with the
  destructive button focused so Enter confirms; ui/features/chat/message/MessageItem.rules.test.tsx ::
  offers delete for everyone only for 24 hours, where recipients still accept it; ui/features/chat/
  message/useQuickDeleteHeld.test.tsx (both); MessageItem.test.tsx :: Ctrl+Shift+Delete on a focused
  row deletes without asking, though no hover bar is listening for the keys; Shift+Delete alone asks
  first; Backspace no longer deletes; shows the trash button only while Ctrl+Shift is held;
  journeys/test_delete.py :: quick_delete_across_messages (three messages deleted in a row with
  Ctrl+Shift held, no dialog), quick_delete_on_a_message_focused_by_click, shift_delete_asks_first; core/services/deleteSync.test.ts :: takes a
  deleted unread message off the unread count, so reading the chat leaves none behind.
- **A deleted message stays deleted**: a message deleted for everyone takes no reaction and no pin
  that arrives afterwards (edits and poll votes were already refused). Pinned by core/services/
  services.test.ts :: ignores a reaction or a pin that arrives after the message was deleted for
  everyone.
- **A quote of a deleted message**: a reply whose quoted message was deleted for everyone stops
  showing the quoted text, also when the reply arrived (and stored the text) before the deletion: the
  quote shows what the deleted row shows ("This message was deleted."), with the author kept. It is
  resolved when the row renders, from the messages loaded in the chat; a quoted message outside the
  loaded window keeps showing its stored text until it is loaded. Pinned by ui/features/chat/message/
  MessageItem.refusals.test.tsx :: a quote of a message deleted for everyone.

### M4. Failed and unconfirmed sends

- **Rule**: A failed send says "Failed to send" with Retry and Discard. A send that timed out or
  whose answer couldn't be read (not JSON, not a JSON-RPC reply, a result that doesn't decode: the
  adapter says `maybe-sent` for any failure after a mutating request went out, except an explicit
  error reply) is "May have sent" with "Send again" and a warning on every retry surface. A send cut off by quit comes back as "May have sent" with its outbox entry kept. Retry is
  single-flight.
- **A change made to a message that is still sending**: if its send then fails, nothing went out.
  A delete discards the message (no row, no outbox entry, no failure dialog, no safety-number
  prompt); an edit rewrites what a retry will send, and the failed row shows the new text; a reaction
  is dropped, as there is nothing to react to. Pinned by core/services/services.test.ts :: changes
  queued on a message whose send then fails (all three); journeys/test_delete.py ::
  deleting_a_message_that_is_sending_discards_it_when_the_send_fails.
- **A change queued on a message that is still sending** (a reaction, an edit, a delete) joins, when
  the message gets its real id, the same order and the same follow-up of overlapping edits and
  deletes (M19) as the changes made on the real id afterwards: a reaction queued before goes out
  before one made after, and a failing queued edit never undoes a later edit that went through.
  Pinned by core/services/sendRaces.test.ts :: describe "changes made on a message that was still
  sending" (both).
- **A send that never reached the outbox** (the repository refused the write): the optimistic row
  goes, the error is reported and thrown (the composer puts the draft back, P5), and the preview
  moves off it. Discarding an unsent message, or its chat being deleted, while it is being written
  leaves nothing stored (no outbox entry to come back after a restart); a discard or a removed row
  also moves the sidebar preview off it.
- **Not done**: a user action (react, edit, delete) on a pending row in the instant between the
  backend's answer and the row becoming the real message returns false and does nothing.
- **A storage failure never contradicts what the chat shows**: when the repository cannot record
  a send's failure, or the pending state of a Retry, the chat's state wins (a failed message stays
  shown as failed, a retried one is sent), the write error is reported, and `send()` never rejects
  for it (so the composer does not put back a draft for a message that is in the chat); the
  safety-number dialog still opens.
- **A send cut off by a crash**: the stored row is marked when the backend call starts
  (`Message.sendStarted`, removed when the send ends), so a row found marked after a restart comes
  back as "May have sent" (`sendUnconfirmed`, with "Send again"), not as a plain failure. A row
  that never reached the backend comes back as a plain failure. A send the backend had acknowledged
  (a sent marker) is finished as sent, and its row no longer carries the mark either (pinned by
  core/services/sendRaces.test.ts :: describe "a send acknowledged but not recorded, finished after
  a restart").
- **A chat deleted or blocked mid-send**: a send whose chat was deleted never reports a
  safety-number stop, is released, and leaves nothing in the stores or the repository at any
  step, including while its commit runs. The block and group-left checks are made again right
  before the backend call (after the staging writes): a chat blocked meanwhile is not sent to and
  the message stays failed with the reason.
- **Why**: Data safety: never double-send silently.
- **Pinned by**: core/services/sendRaces.test.ts :: describe "recording a failed send when storage
  fails" (all), "a chat deleted while its send is on its way" (all), "a chat blocked while a send is
  being staged", "a send cut off by a crash" (all); core/services/races.test.ts :: describe "staging a send" (both), describe "the
  sidebar preview after an unsent message goes" (both); ui/features/chat/message/MessageNotes.test.tsx (all); core/services/services.test.ts
  :: a send that timed out is marked unconfirmed, and a retry clears that; marks a send aborted by
  shutdown as unconfirmed, not as a plain failure; core/services/races.test.ts :: two overlapping
  retry() calls send exactly once; app/DesktopBootedApp.quit.test.tsx :: records "may have sent"
  before the exit flush writes the repository; core/backend/signal-cli/rpc.test.ts :: says a mutating
  call whose reply cannot be decoded or validated may have been carried out; keeps an explicit
  JSON-RPC error reply to a mutating call not-sent; core/backend/signal-cli/SignalCliBackend.test.ts ::
  a send whose reply cannot be read.

### M5. Forward

- **Rule**: Forward is in the menu and on Ctrl/Cmd+Shift+S for the focused message. Up to five chats;
  an edit step only for a single text message; it carries text, styles, attachments, stickers and link
  previews and drops quotes, reactions and edit history. Polls, deleted, system and empty messages and
  unsent or failed own messages are not forwardable; stickers and voice messages are not editable
  when forwarded. Forwarding to a request accepts it (with a warning); retry sends only what didn't
  go; oversize or empty files are refused before sending. A chat that becomes unavailable after it was
  picked (a group left, blocked, announcement-only) is shown as unavailable in the footer while the
  dialog is open and is checked again at send (`forwardToTarget`): it is skipped, never sent to, and
  named in the result toast ("Forwarded to Ines. Not sent to Crux (You left this group)."); when
  nothing else went, the dialog stays open with the reason. A chat counts as forwarded to only once
  its send went through: a send the network refused is reported as not forwarded ("Couldn't send to
  Ines: Couldn't send."), the dialog stays, Send tries only those chats again and replaces the failed
  message there instead of adding a second one, and until then that message sits in its chat as a
  failed message with its own Retry (a send that may have gone out, "May have sent", counts as sent,
  as M4 treats it). A message being forwarded that is deleted
  for everyone or expires meanwhile closes the dialog with a "This message was deleted" toast (M15);
  nothing deleted is ever forwarded.
- **Picking and un-picking**: a picked chat always comes off again, also one that became unavailable
  since (the unavailable notice is only for picking one); a chat archived while the dialog is open
  stays pickable (archived chats are chats). Clicking a row picks it and leaves focus in the search
  field, so the next letters go on searching; this is the one shared list (`CommandPalette`), so
  the quick switcher, New message and search rows behave the same.
- **Edited meanwhile**: until the user changes the forward text it follows the message's current text
  (and its link preview, while its link is in the text); once they have changed it, their text is
  kept. Only the user's changes are held (text, files and preview taken out); everything else is read
  from the message.
- **Per file**: each attachment is a voice message or not on its own (a photo sent beside a voice
  message stays a photo). A view-once message (`viewOnce`, kept only as a note to open it on the
  phone) is not forwardable, so it is not offered on the bar, menu or keys.
- **Why**: Signal Desktop parity.
- **Pinned by**: core/domain/forward.test.ts; ui/features/forward/model.test.ts, media.test.ts and
  send.test.ts (including forwardToTarget re-checks the chat at send); ui/features/forward/
  ForwardDialog.test.tsx (all, including its message goes, its message is edited while it is open,
  taking a picked chat off again, Home and End, and does not say "Forwarded" for a send the network
  refused); ui/features/forward/send.test.ts :: does not count a send the network refuses, sending the
  item again from the dialog replaces the failed message, counts a sticker the network refuses as not
  sent too; ui/primitives/CommandPalette.test.tsx (all);
  core/domain/forward.test.ts :: refuses view-once messages; ui/features/forward/model.test.ts ::
  marks each attachment as a voice message on its own, puts only the user's changes on top of the
  message as it is now; ui/features/chat/message/MessageItem.forward.test.tsx (all);
  journeys/test_dialogs.py :: forward_closes_when_its_message_is_deleted_for_everyone,
  forward_does_not_send_to_a_group_left_after_it_was_picked,
  forward_can_unpick_a_chat_that_became_unavailable,
  forward_search_keeps_taking_typing_after_a_chat_is_clicked.

### M6. Message request actions

- **Rule**: Until a request is accepted you cannot reply, react, pin, vote or forward; the author can
  still end their own poll (in a blocked chat they cannot: it is sent into the chat, M1).
- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/message/messageRequestActions.test.ts (all four); ui/features/chat/
  message/actions.test.tsx :: offers no reply, react or forward in a message request.

### M7. Pins

- **Rule**: Pin and Unpin are in the message menu, and always ask first (a "Pin message" / "Unpin
  message" question with the message shown and "Everyone in the chat will see this message
  pinned/unpinned"), from the menu, the touch sheet, the `chat.message.pin` command and Vim's `p`;
  no modifier skips it. The question closes when the chat can no longer be sent into, the message is
  deleted, or it was already pinned (unpinned) as asked. The timeline says "You pinned a message" or "{name}
  pinned a message" with a "Go to message" button; unpinning writes nothing. When the pinned message
  is gone (expired, deleted for me or for everyone) the button says "Message no longer available"
  (`aria-disabled`, so focus on it stays) and does nothing.
- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/timelineLines.test.ts (pin cases); ui/features/chat/list/
  SystemRow.test.tsx :: has a keyboard-reachable Go to message button that reveals the pinned message;
  says the message is no longer available, and goes nowhere, when it has been purged; says so when
  the pinned message in view is deleted for everyone; ui/features/chat/message/MessageItem.test.tsx ::
  <MessageItem /> pin and unpin (asks first, closes when the message is deleted or pinned
  elsewhere); actions.test.tsx :: pin and unpin only ask; ui/plugins/vim/vim.integration.test.tsx ::
  p asks before pinning.

### M8. Default shortcuts

- **Rule**: The defaults are those in [KEYBOARD.md](KEYBOARD.md), all rebindable. Mod+F searches the
  chat and Mod+Shift+F searches all chats, the reverse of Signal Desktop, so existing bindings don't
  move. Tab, Shift+Tab or Esc cancels a keybind recording (Tab keeps moving focus either way);
  Backspace or Delete removes the binding. The
  recorder refuses an unmodified Enter, Space or printable key (Shift alone does not count) for any
  command, with a short message under the row: such a shortcut would stop buttons activating and the
  typed character starting a message. A command's own default is exempt (none of the shipped ones is
  a plain key but Esc, which cannot be recorded), and Vim mode's keys are a key layer, not bindings.
  The same message form refuses the bare navigation keys (arrows, Home, End, PageUp, PageDown) and
  Esc, which a global shortcut would take from lists, menus and dialogs; any modifier, Shift included,
  allows them, and function keys (F1 to F12) stay allowed, as in Discord.
- **Why**: User request; the Mod+F deviation was decided explicitly.
- **Pinned by**: core/commands/commands.test.ts :: parses every default keybind; ui/features/search/
  GlobalSearch.test.tsx :: opens from Mod+Shift+F with focus in the field, and leaves Mod+F for the
  chat; ui/features/newChat/NewMessageDialog.test.tsx :: opens from Ctrl+N; ui/features/settings/
  keybinds/record.test.ts (all, including that a global shortcut refuses unmodified Enter, Space and
  printable keys); journeys/test_dialogs.py :: the_shortcut_recorder_refuses_a_plain_enter_key;
  ui/features/settings/keybinds/KeybindRecorder.test.tsx :: lets Tab
  move focus on, ending the recording without a binding; lets Shift+Tab move focus back, ending the
  recording without a binding; ui/features/settings/keybinds/record.test.ts :: rejects unmodified
  navigation keys and Escape, except a command's own default; core/commands/commands.test.ts ::
  binds each default to the keys docs/KEYBOARD.md lists, and lists nothing else.

### M9. Message-list keys

- **Rule**: Up and Down move between messages. A message only selected this way (arrows, j/k) shows
  no hover bar, which would cover the message above it; the pointer, Enter or + bring it. Enter
  steps into a message (Tab reaches its controls, hover bar first), Esc steps out; R replies, E edits, + (or =) reacts; Shift+F10, the Menu key and
  Mod+Enter open the menu; Esc in a reaction picker opened with + returns to the message (one opened
  from the hover bar's button returns to that button). When the message you stepped into (or whose
  reaction picker you opened) is deleted for everyone meanwhile, its buttons go and focus goes back to
  the row, as Esc would, but only when focus was in the row or its picker until then (not after the
  reader clicked or tabbed elsewhere). A message open in the inline editor that is deleted for everyone closes the editor, with a
  "This message was deleted" toast (P4). When the focused message scrolls out of the
  rendered range (PageUp, the wheel), the list's scroller takes focus, unless focus went somewhere
  else, and the arrows continue from that message. A message row is an article labelled by author
  and time. The row's own keys (R, E, +, =, Delete, Backspace; Backspace deletes nothing) are always the row's: when the action
  is refused (a reply in a chat you cannot write in, a delete of a failed message, an edit past the
  window, which says why) the key is still consumed and never falls through to the composer as typed
  text. Picking the emoji you already reacted with (the picker, a quick reaction, the menu) removes
  your reaction, as in Signal Desktop and Discord.
- **Why**: User request (keyboard-first).
- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: a row only selected from the
  keyboard shows no hover bar; Enter brings it, Esc takes it away; is an article labelled by author and
  time, described by its body; keeps inner controls out of the tab order until the row is entered; R
  replies, E edits; + opens the reaction picker; journeys/test_keyboard.py :: reply_then_edit (arrows
  between messages, R from the keyboard), enter_steps_into_a_message_and_escape_out (Enter moves
  focus into the hover bar, Tab goes on, Esc puts it back on the row), message_menu_keys_open_the_menu
  (Shift+F10, the Menu key and Ctrl+Enter each open the menu; Esc returns focus to the row),
  reaction_picker_esc_returns_to_the_message, page_up_keeps_focus_on_the_list;
  ui/features/chat/message/MessageItem.test.tsx :: Esc closes a picker opened with + onto the message;
  one opened from the bar button returns to that button; keeps focus on the row when the message is
  deleted for everyone while it is stepped into, and leaves it alone after a click elsewhere (both); journeys/test_keyboard.py ::
  remote_delete_of_the_message_you_stepped_into_keeps_focus; journeys/test_delete.py ::
  edit_closes_when_its_message_is_deleted_on_another_device;
  ui/features/chat/message/MessageItem.refusals.test.tsx :: keeps R, Delete and + from falling through
  to the composer when they are refused, and picking the emoji you reacted with (removes your
  reaction); journeys/test_keyboard.py :: picking_the_emoji_you_reacted_with_removes_it.
  ui/primitives/menuKeys.test.tsx (the Menu key, Shift+F10, Ctrl+Enter and Cmd+Enter each open a row's
  context menu and a dropdown's menu, and F10 alone, Shift+F10 with Ctrl, Alt or Cmd, and Enter
  with Shift or with Ctrl+Alt do not): the journey cannot tell, because WebKitGTK turns Shift+F10 and
  the Menu key into a `contextmenu` event itself.
- **Not pinned**: nothing.

### M10. Vim mode is opt-in

- **Rule**: Vim mode is off by default and the app keeps its default keys; disabling it restores
  default behaviour completely; an intro toast shows once, also after Reset to defaults in the
  plugin's settings (hidden plugin state is not a setting to reset).
- **Why**: User request.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: is off by default and the app keeps its
  default keys; restores default behaviour completely when disabled; shows a one-time intro toast;
  journeys/test_dialogs.py :: resetting_vim_settings_does_not_bring_the_intro_toast_back.

### M11. Vim: opening a conversation never lands in the composer

- **Rule**: Every open path (sidebar click, J/K, ]u, gt, switcher, notification) lands on the message
  list. "Focus the message box" is ignored and type-to-focus is off; only i, a, I, A and gi focus the
  composer. J/K from a focused sidebar row follows to the new row. Outside Vim mode this is
  unchanged. With the navigation keys off and modal editing on, type-to-focus stays on (letters are
  not commands then): a letter typed away from a text field goes into the composer, which, if it
  would open in Normal mode, switches to Insert mode with the caret at the end of the draft first, so
  the letter is added after the draft and never replaces the character under the block cursor. A
  composer already in Insert mode takes the letter as it is. Saving or cancelling a message edit puts focus on the message list, not the composer (P4). So does `dd` (the message list, the message before the deleted one) and the search panel's close button (`ChatController.focusAfterPanel`); without Vim they keep going to the composer, and the fallback of M15 stands in the list for the composer likewise.
- **Why**: User request and bug report.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: a sidebar click with the composer focused
  lands on the message list, not the composer; J/K from the list lands on the list; J/K from a sidebar
  row stays on the sidebar; i focuses the composer from a sidebar row; gi focuses the composer with
  the caret at the end of the draft, from anywhere; outside Vim mode, a sidebar click leaves focus on
  the clicked row; outside Vim mode, type-to-focus still sends a stray letter to the composer;
  with only the composer half on, a letter typed from the list opens a Normal-mode composer in Insert
  mode at the end of the draft;
  ui/hooks/focusTargets.test.ts (all); journeys/test_vim.py :: vim_every_open_path_lands_on_the_list
  (a click from the composer, J, K, ]u, gt and gT, the switcher and a clicked notification, with
  "Focus the message box" on); journeys/test_vim.py ::
  vim_modal_editing_alone_keeps_the_draft_when_typing_from_the_list; journeys/test_vim.py ::
  vim_dd_lands_on_the_list_after_deleting_the_newest_message, vim_search_close_button_lands_on_the_list; journeys/test_vim.py ::
  vim_edit_ends_on_the_message_list; ui/features/chat/message/MessageEditor.test.tsx :: is the message list, not
  the composer, with Vim navigation on (M11).
- **Not pinned**: nothing.

### M12. Vim: Esc returns to the message list

- **Rule**: From any sidebar row, rail tile, header button or empty text field, Esc focuses the
  message list so j/k and J/K work. A non-empty field clears first (not the chat search panel's field:
  the panel owns Esc and closes, see M15); with no conversation open it
  blurs. In the composer's Normal mode Esc cancels a reply, then (empty draft) marks read and returns
  to the list; the first Esc in Insert mode never marks anything read. Where the app gives Esc a
  meaning of its own, that comes first: in the inline message editor (also when its text was cleared)
  Esc cancels the edit, and while a voice message is being recorded Esc cancels it, wherever focus is.
- **Why**: Bug report; Vim's Esc was consumed ahead of the editor's cancel and the recorder's.
- **Pinned by**: ui/plugins/vim/VimController.test.ts :: runs FocusMessages on Esc from an empty input
  field; leaves Esc to a non-empty input field; blurs to the document body when no conversation is
  open; ui/plugins/vim/vim.integration.test.tsx :: keeps Escape-marks-read for Normal mode on an empty
  draft, and returns to the messages; ui/plugins/vim/VimController.test.ts :: leaves Esc to what the
  app marked as owning it; ui/hooks/textSurfaces.test.ts :: describeFocus escapeOwned (all);
  journeys/test_vim.py :: vim_escape_returns_to_the_list (the search panel part: Esc closes it),
  vim_escape_in_an_emptied_message_editor_cancels_the_edit, vim_escape_cancels_a_voice_recording.
- **Not pinned**: nothing.

### M13. Vim: composer

- **Rule**: The composer starts in Insert mode (setting); suggestions show only in Insert; IME input in
  Normal mode switches to Insert as one undo step; the Normal and Visual caret is an always-visible
  block (hollow when unfocused); a mode pill and accessible description show the mode; the mode
  survives a voice recording; the mode shows on the TUI status line. In Normal mode Enter sends and
  Shift+Enter makes a new line before the character under the cursor (one undo step, still Normal
  mode), whatever the send-key setting says: the swap in Settings is for the Insert-mode field.
- **Why**: User request.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: starts in Insert mode; turns IME input in
  Normal mode into one Insert change; enters Insert mode on the IME keydown (keyCode 229) before
  compositionstart; shows a block in an empty composer; turns hollow while the composer is
  unfocused; shows its NORMAL/INSERT mode on the TUI shell status line; ui/plugins/vim/caret/
  caretCell.test.ts (all); ui/features/chat/composer/Composer.voice.test.tsx :: keeps key layers (Vim
  mode) attached to the text field across a recording; journeys/test_vim.py ::
  vim_composer_modes_and_caret (the block's painted pixel), vim_mode_shows_on_the_tui_status_line,
  vim_normal_mode_enter_sends_and_shift_enter_makes_a_new_line,
  vim_normal_mode_enter_sends_whatever_the_send_key_setting; ui/plugins/vim/engine/engine.test.ts :: makes a new
  line on Shift+Enter in Normal mode, sending nothing and staying put; ui/plugins/vim/vim.integration.test.tsx ::
  sends on Enter and makes a new line on Shift+Enter in Normal mode, whatever the send key.
- **Not pinned**: IME input in WebKitGTK (the runner cannot compose).

### M14. Vim counts and sequences

- **Rule**: `5j`, `3J` and `d2w` work; a sequence waits for the sequence timeout (1000 ms default);
  Esc clears it; counts on app keys run one after another; Space and Enter are never swallowed on
  buttons; letters are inert in plain text inputs. In the composer's Normal mode the leader key runs
  the leader sequences (`<leader>s` ...) even when it is `;` or `,`, as long as the engine has
  nothing pending (no operator, count, register or find in progress); with such a leader that key no
  longer repeats a find (the setting's help says so).
- **Why**: User request.
- **Pinned by**: ui/plugins/vim/VimController.test.ts (all); core/commands/keyLayer.test.ts (all);
  ui/plugins/vim/vim.integration.test.tsx :: clears a pending sequence with Esc and drops it after the
  timeout; never blocks Space or Enter on a focused button; ui/plugins/vim/VimController.test.ts ::
  the leader in the composer's Normal mode (all); journeys/test_vim.py ::
  vim_semicolon_leader_opens_settings_from_the_composers_normal_mode.

### M15. Dialogs return focus to their opener

- **Rule**: One mechanism gives focus back when a Modal, full-screen dialog, drawer or lightbox
  closes. A dialog replaced by another keeps the chain's opener; the fallback is what had focus before
  a palette or menu, then the menu trigger, then the composer; the chain is followed whenever the
  opener is gone and focus is on the page body, nothing or inside the closing dialog (focus the user
  put elsewhere stays; the menu's trigger is forgotten when the menu closes), whatever opened the dialog (`fallbackFocus` in `primitives/openerFocus.tsx`: a
  request bar that the phone answered under its question, a member removed under their profile
  card). A dialog whose subject disappears closes: the delete-for-everyone question and Message
  details of a message deleted for everyone meanwhile (the inline editor is a separate decision). The
  same for a chat that stops taking what is sent into it (blocked on the phone, a group left): the
  delete-for-everyone question, the end-poll question, the reaction picker, the Safety Number Changes
  dialog (its Send anyway retries into the chat) and an open inline editor close, do not come back
  when the chat is unblocked, and focus in them goes on to the message list or the row, never the
  page (the editor through `ConversationArea`'s hand-off, as the composer it replaces does). Dialogs with a hidden header have no invisible Close; a drawer takes one Esc from any
  descendant. A panel closed by its shortcut with focus inside hands focus on as its own close does:
  the search panel (a second Mod+F) to the composer, the wide member column (Mod+Shift+M) to its
  header toggle. Back from the Archived chats view (S10) hands focus to the "Archived chats" entry, or
  with the archive emptied meanwhile to the list's first row, else its tab stop, else the fallback
  (ui/features/sidebar/ConversationList.archive.test.tsx; journeys/test_sidebar.py ::
  back_from_an_emptied_archive_keeps_focus_off_the_page; journeys/test_sidebar.py ::
  archived_focused_row_in_the_navigation_drawer_hands_focus_on_inside_it, a row's focus handed on
  inside the open navigation drawer).
- **Focus in a surface opened from a message row is the row's** (`PortalOwnerProvider`, one place
  in `MessageList`'s hand-off): a message menu, the reaction picker or any other menu or popover
  portalled out of a row stamps its owner (`usePortalOwnerAttrs`), so the message list hands focus on
  to the next row, else the previous, else its tab stop, when the row goes under it: expired, deleted
  for me, removed on another device. A dialog opened from a row (Message details, the delete-for-me
  question, a photo viewer) whose message went does the same when it closes (`heirOfGoneRow` in
  `primitives/openerFocus.tsx`), not to the chat's sidebar row from before the chat was opened.
  Pinned by ui/features/chat/list/MessageList.rowGone.test.tsx (the menu with the message expired,
  with it deleted for me, and Message details with it deleted for me);
  journeys/test_expiry.py :: message_menu_open_when_the_message_expires_keeps_focus_off_the_page,
  reaction_picker_open_when_the_message_expires_keeps_focus_off_the_page.
- **A focused thing that leaves hands focus on**: a row with focus that disappears (a chat archived
  or deleted on the phone, a member removed, a message deleted for me on the phone or expired) gives
  focus to the next row of the same list, else the previous, else the list's own tab stop, else the
  fallback (`useHandOffRow` / `useHandOffWhenGone`; the message list does the same by data,
  `neighbourOf`); the fallback is what had focus before, the menu trigger, the composer (the message
  list while Vim's navigation keys are on, M11), the message list, the conversation list's tab stop,
  never the page. The same for a pane that leaves: the open chat deleted on the phone is unselected
  (the pane shows what it shows with nothing open), the sidebar leaving for the closed drawer below
  760 px (S20), and Settings' nav narrowed below 760 px (focus goes to the page's heading). Only focus
  that was on the thing that left moves; focus the user put elsewhere is never taken. The same
  mechanism covers a row whose menu had focus (a menu opened from a row by Shift+F10 or a right
  click: Archive, Move to space, Remove from space, Move to category): focus in the menu counts as
  focus on the row it was opened from, and the hand-off acts once the menu has closed; a thing that
  stays but is mounted anew (a row filed under another category, a rail tile that goes into or out
  of a folder, a folder tile that collapses or expands) gets focus back on its new element. A
  category deleted from its header menu hands focus to the next category's header, else the
  previous, else the list's tab stop. While the navigation drawer is open, the fallback stays inside
  it (its rail or list), never on the header button behind it: a space deleted in the drawer leaves
  focus there.
- **What had focus at the bottom of the chat is replaced** (`ConversationArea`): a request bar's
  button taken away (the request answered on the phone under a focused Accept or Block, Accept
  taken away by the composer, Block by the blocked bar) hands focus to the composer if one now
  shows, else the message list; the composer replaced by a notice or a bar (the group made
  admins-only, left, the chat blocked on the phone) hands focus to the message list, not to the
  bar's own buttons (nothing takes focus by itself there, so a stray Enter can't answer it).
  Confirming Delete on a request from its bar goes to the row next to the chat's own in the
  conversation list, as a phone-side delete does (`ChatColumn`: the next row, else the previous,
  else the fallback).
- **Behind an open modal dialog the fallback stays inside it** (Settings, a confirmation): the
  fallback chain (`fallbackFocus`) only offers places inside the topmost open layer (`topLayer`: the
  topmost modal dialog, else the topmost open drawer: the member drawer over the navigation drawer
  at narrow width, never the drawer behind it), and a closing dialog does not move focus that already
  sits inside another open dialog. Unblocking in Settings >
  Privacy hands focus to the next entry's Unblock, else the previous, else the empty state, never a
  row of the list behind Settings.
- **An answer that finishes after the user moved on takes no focus**: Accept and Unblock on the
  request bar finish some time after the click, and the composer that replaces the bar takes focus
  only if focus is still on the bar's button (or nowhere because the bar went) and the same chat is
  still the open one (`focusComposerIfLeftHere`). A user who opened another chat or focused something
  else meanwhile keeps their place.
- **A working button keeps focus**: `Button` takes `busy` (`aria-disabled` and `aria-busy`, ignoring
  activation) instead of `disabled` for a button that is working, since WebKit drops focus to the
  page when the focused button becomes `disabled`; the dialogs' buttons (`ConfirmDialog`, Safety
  Number, Safety Number Changes, sign-out, the request bar) keep focus while busy and after a failure.
  The same for a button or switch that goes inert by its own action (Keybinds' Reset all, Save and
  Discard on My profile, a plugin's Reset to defaults, a setting switch while its change is pending):
  `Button` and `Switch` stay focusable, `aria-disabled` and ignoring activation, while they are
  disabled and have focus, and become `disabled` once focus leaves (`useSoftDisabled`). A disabled
  one without focus is `disabled` as ever.
- **A working text field keeps focus**: a field whose form is saving is `readOnly` with `aria-busy`
  (`TextInput`'s `busy`; a plain `textarea` takes the same two attributes), never `disabled`, which
  would drop its focus to the page. New group's name, Edit group's name and description, Settings >
  My profile's three fields, Add members' search, the Forward editor and the erase-everything
  confirmation keep focus while they work and after a failure, so Enter tries again. Pinned by
  ui/primitives/primitives.test.tsx :: TextInput busy; ui/features/groups/groups.test.tsx :: describe
  "a form that is working keeps focus (M15)" (all three); ui/features/settings/pages/
  ProfilePage.test.tsx :: keeps focus in the field while it saves and after it fails; journeys/
  test_dialogs.py :: new_group_failing_to_create_keeps_focus_in_the_dialog,
  edit_group_failing_to_save_keeps_focus_in_the_dialog, my_profile_failing_to_save_keeps_focus_in_settings.
- **A group dialog whose action became impossible closes** with a short toast ("You can no longer
  change this group.", "You are no longer in this group." for Leave group), focus handed on as for
  any closing dialog: Edit group, Add members, Permissions, Group link and a member action after
  you were demoted or left on another device (`useCloseWhenImpossible`). A dialog opened read-only
  (a plain member's Group link) stays, and leaving from the Leave dialog itself closes it without
  the notice.
- **The connection banner's Retry**: activating it takes the button away (the banner turns to
  "Reconnecting"); focus goes to what had it before, else the composer, never the page. Pinned by
  ui/features/chat/ConnectionBanner.test.tsx :: hands focus on, never to the page, when Retry is
  taken away.
- **A popover opened from the composer is the composer** (`ConversationArea`'s hand-off, in one
  place): focus in the sticker picker, the emoji picker or the "More options" menu counts as focus in
  the composer, so a chat blocked or left on the phone under one hands focus to the message list, not
  the page. The trigger of an open Radix surface names it in `aria-controls`, so no popover has to
  say it belongs to the composer. Pinned by ui/features/chat/ConversationArea.blocked.test.tsx ::
  hands focus on, not to the page, when the chat is blocked under an open sticker picker;
  journeys/test_dialogs.py :: chat_blocked_on_the_phone_under_an_open_sticker_picker.
- **The mini player going hands focus on**: closing it (or the note ending) with focus in it puts
  focus on the voice note's own message row if that is on the page, else the composer (else the usual
  fallback), never the page. Pinned by ui/features/chat/voice/MiniPlayer.test.tsx :: hands focus to the
  note’s own message row...; hands focus to the composer when the note’s row is not on the page...;
  leaves focus the user put elsewhere alone...; journeys/test_dialogs.py ::
  closing_the_mini_player_keeps_focus_off_the_page.
- **A received emoji's card keeps focus when its button goes**: "Add to my emoji" (or the rename
  form's Add) takes the card to its "Added" view, which has no control, and focus goes to the card
  itself (it is focusable), never the page. Pinned by ui/features/chat/message/CustomEmojiCard.test.tsx
  :: keeps focus on the card when the button that had it goes (M15); keeps focus on the card when the
  rename form is added from its button (M15); journeys/test_dialogs.py ::
  adding_a_received_emoji_keeps_focus_off_the_page.
- **The end-poll question closes when the poll was ended elsewhere** (another device or member), like
  any question that no longer applies, and does not come back. Pinned by
  ui/features/chat/message/MessageItem.poll.test.tsx :: closes the end question when the poll was
  ended elsewhere, and does not bring it back.
- **The toast list** (Alt+T moves focus into it): Esc returns focus to where it was before Alt+T;
  when the focused toast expires or is dismissed, focus goes to the next toast, else back to where it
  was before (the fallback when that is gone), never the page (`primitives/toastFocus.ts`). Focus
  that leaves the list any other way (a shortcut that opens a dialog, a click, Shift+Tab) stays where
  it went: sonner would give the element from before Alt+T focus back whatever took it, so it is never
  told where that was. Pinned by
  ui/features/shell/ToastFocus.test.tsx (all); journeys/test_keyboard.py ::
  esc_in_the_toast_list_returns_focus_to_where_it_was,
  esc_in_the_toast_list_never_leaves_focus_on_the_page,
  a_focused_toast_that_goes_hands_focus_to_the_next_toast_else_back,
  a_dialog_opened_from_the_toast_list_takes_focus. The fallback skips toasts: it is never a toast the
  user has left.
- **Next / Previous space by a bound key** (`stepSpace`, `followSpaceFocus`): focus that was in the
  sidebar (a row, New message, a heading) goes to the new space's list tab stop, focus on the rail to
  the new space's tile, and focus that would fall to the page lands on the list's tab stop; focus
  elsewhere stays. Outside Vim too; with Vim's navigation keys on, its own landing wins (M11).
  Pinned by ui/hooks/focusTargets.test.ts :: describe "followSpaceFocus"; journeys/test_keyboard.py ::
  next_space_key_from_a_sidebar_row_keeps_focus_off_the_page.
- **A control that goes inside Settings hands focus to the nearest one that stays**
  (`settings/keepFocusOnPage.ts`, on the pages' region): a "Reset to default" that has nothing left to
  reset, Reassign or Cancel in the conflict prompt, "Remove emoji", a plugin card filtered away.
  Within the closest ancestor that still holds a control: one marked as the row's anchor (the
  shortcut button), else one of the same kind (a button for a button, a switch for a switch), else the
  closest in DOM order, the one before on a tie; none left near it, focus stays where it fell
  (the dialog). Focus the user put elsewhere is never taken. Pinned by
  ui/features/settings/keepFocusOnPage.test.tsx (all); journeys/test_dialogs.py ::
  a_keybind_reset_or_conflict_prompt_hands_focus_to_the_recorder.
- **A member menu's Profile item moves focus into the card**, as a click or Enter on the row does:
  the row is clicked once the menu has closed and handed focus back (`afterMenusClosed`), so the
  menu's focus return no longer lands after the card's. Pinned by journeys/test_dialogs.py ::
  a_member_menus_profile_item_moves_focus_into_the_card.
- **The search panel owns Esc**: Esc anywhere in it closes it, a field with text and a result
  included, and so does Esc on the message that Enter (or a click on a result) moved focus to, until
  focus goes elsewhere; focus then goes to the composer (the list in Vim mode).
- **Shortcuts behind a menu**: a global shortcut pressed with a menu open (a dropdown, a context
  menu, a submenu) closes the menu first, the way Esc does, then runs once the menu has handed focus
  back to its trigger, so the command's own focus is the last word (`primitives/menuClose.ts`,
  `shell/useKeyboard.ts`; the dispatcher's `defer`). A dialog it opens therefore never sits over a
  menu, and Esc on it returns focus to the menu's trigger. Pinned by ui/primitives/menuClose.test.tsx
  (all); core/commands/commands.test.ts :: hands a matched command to the context's defer;
  journeys/test_dialogs.py :: dialog_opened_over_a_dropdown_menu_leaves_no_menu_open_behind_focus,
  a_shortcut_pressed_with_a_dropdown_menu_open_closes_it_and_acts.
- **Shortcuts behind a dialog**: while a Modal, full-screen dialog or lightbox is open, none of the
  global shortcuts run (`primitives/modalOpen.ts`, `shell/useKeyboard.ts`): every one acts on the app
  behind the dialog (switching chats, toggling panels) or opens another dialog over it, and none is
  needed inside one. The dialog's own keys and Esc still work; drawers and popovers don't count.
  Vim's layer decides by its own focus context.
- **A reaction pill that leaves hands focus on**: removing your reaction (or another's going) while its
  pill has focus gives focus to the next pill, else the previous, else the message row
  (`Reactions`, `useHandOffRow`). Pinned by ui/features/chat/message/Reactions.test.tsx (both);
  journeys/test_keyboard.py :: removing_your_only_reaction_with_its_pill_keeps_focus_off_the_page.
- **The hover bar holds focus**: the bar stays while focus is inside it (a clicked button, its More
  menu), whatever the pointer does; when it does go (the message changes under it) focus goes to the
  row, unless the user put it elsewhere. Pinned by ui/features/chat/message/
  MessageItem.refusals.test.tsx :: the hover bar while focus is inside it; journeys/test_keyboard.py ::
  hover_bar_button_clicked_then_pointer_leaves_keeps_focus_off_the_page.
- **Why**: Bug reports: focus was lost to the page body.
- **Pinned by**: ui/features/shell/ModalHost.focus.test.tsx (all); ui/primitives/Modal.test.tsx (all
  seven, and describe "the layer that owns focus"); ui/primitives/Button.test.tsx (disabled while it
  has focus, a Switch that goes inert); journeys/test_dialogs.py ::
  reset_all_keybinds_keeps_focus_off_the_page, saving_the_profile_keeps_focus_off_the_page,
  resetting_plugin_settings_keeps_focus_off_the_page,
  dialog_closing_over_two_drawers_keeps_focus_in_the_top_one; ui/features/shell/ModalHost.suspense.test.tsx; journeys/test_dialogs.py ::
  dialog_returns_focus_to_its_button (New message and Settings, closed with Esc),
  replaced_dialog_returns_focus_to_the_first_opener (New message, then New group, then Esc: back on
  the New message button), palette_command_dialog_returns_focus_to_what_had_it (a message, Ctrl+K,
  Open settings, Esc: back on that message), alt_arrow_in_settings_leaves_the_open_chat;
  test/shell.test.tsx :: panels closed by their shortcut keep focus (both); Alt+Up/Down,
  Ctrl+Shift+M, Ctrl+K and Ctrl+F do nothing behind Settings; they work again once it closes;
  journeys/test_keyboard.py :: second_search_shortcut_keeps_focus, member_panel_shortcut_keeps_focus,
  removed_member_with_focus_hands_it_to_the_next_member_else_the_previous,
  message_removed_on_the_phone_hands_focus_to_the_next_message_else_the_previous,
  search_esc_closes_the_panel_with_text_in_the_field_and_on_a_result,
  search_esc_closes_the_panel_after_enter_moved_focus_to_the_match; journeys/test_sidebar.py ::
  archived_focused_row_hands_focus_to_the_next_row_else_the_previous,
  deleted_on_the_phone_open_chat_is_unselected, folder_collapse_by_keyboard_keeps_focus_off_the_page,
  folder_menu_actions_keep_focus_on_the_tiles, deleting_a_category_keeps_focus_off_the_page,
  row_menu_move_to_space_keeps_focus_off_the_page, row_menu_archive_keeps_focus_off_the_page,
  row_menu_remove_from_space_keeps_focus_off_the_page,
  row_menu_move_to_category_keeps_focus_on_the_chat,
  deleting_a_space_in_the_drawer_keeps_focus_in_the_drawer; ui/hooks/useHandOffWhenGone.test.tsx ::
  a row whose menu had focus (both), a thing that stays but is mounted anew (both);
  journeys/test_dialogs.py ::
  settings_nav_item_with_focus_hides_when_the_window_narrows; ui/hooks/useHandOffWhenGone.test.tsx;
  ui/primitives/Modal.test.tsx :: modalDialogOpen; when its opener went with it, falls back to what
  had focus before, then to the composer; a popover whose trigger is removed under it hands focus to
  the fallback; when its opener went with it, leaves focus where the user put it; ui/primitives/
  menuReturn.test.tsx :: forgets what a menu was opened from once the menu closes; ui/features/chat/message/MessageItem.test.tsx :: closes the delete confirmation when
  the message is deleted for everyone meanwhile; closes Message details when the message is deleted
  for everyone meanwhile; journeys/test_dialogs.py :: request_answered_on_the_phone_under_an_open_dialog,
  dialogs_of_a_message_close_when_it_is_deleted_for_everyone,
  request_accepted_on_the_phone_under_its_focused_accept_button,
  request_blocked_on_the_phone_under_its_focused_block_button,
  edit_closes_when_the_chat_is_blocked_on_the_phone,
  delete_for_everyone_question_closes_when_the_chat_is_blocked_on_the_phone,
  reaction_picker_closes_when_the_chat_is_blocked_on_the_phone,
  accepting_a_request_then_opening_another_chat_does_not_take_focus (the answer delayed by
  `__journey.setAnswerDelay`); ui/features/chat/message/MessageItem.blocked.test.tsx (all four);
  ui/features/chat/ConversationArea.blocked.test.tsx; ui/features/chat/request/MessageRequestBar.test.tsx
  :: an Accept that finishes after the user has moved on takes no focus (all three);
  journeys/test_dialogs.py :: deleting_a_request_from_its_bar_keeps_focus_off_the_page,
  group_made_admin_only_under_a_focused_composer,
  group_left_on_another_device_under_a_focused_composer,
  chat_blocked_on_the_phone_under_a_focused_composer,
  marking_verified_keeps_focus_in_the_safety_number_dialog,
  unblocking_in_settings_keeps_focus_inside_settings,
  edit_group_closes_when_you_lose_the_right_to_change_it,
  leave_group_closes_when_you_already_left_on_the_phone; ui/features/chat/request/
  MessageRequestBar.test.tsx :: what had focus at the bottom of the chat is replaced (all five);
  ui/primitives/Button.test.tsx (all three); ui/primitives/Modal.test.tsx :: fallbackFocus behind an
  open modal dialog; ui/features/settings/pages/BlockedList.test.tsx :: unblocking inside an open
  dialog; ui/features/groups/groups.test.tsx :: a group dialog whose action became impossible. The fallbacks overlap (the recorded opener, then the
  focus history), so the replaced-dialog journey fails only when the whole restore breaks, not when
  one layer does.
- **Menu items**: a dialog opened from a menu item (Delete for me, Message details) does not
  remember the item as its opener, which is gone when the dialog closes: it uses what the menu was
  opened from (`primitives/menuReturn.ts`; a dropdown's trigger, or what had focus when a context
  menu opened), so focus returns to the message or button. Pinned by primitives/menuReturn.test.tsx
  and journeys/test_dialogs.py :: message_menu_dialog_returns_focus_to_the_message.
- **A message row is not rebuilt when the window crosses 760 px**: the row is always inside its
  context menu, which is switched off on touch (`ContextMenu` `disabled`), so a photo viewer open from
  the row stays open and a focused row keeps focus when the window narrows (the sidebar, which does
  become a drawer, is the separate S20 rule). Pinned by journeys/test_dialogs.py ::
  photo_viewer_stays_open_when_the_window_narrows_below_760; a_focused_message_keeps_focus_when_the_window_narrows_below_760.
- **Settings' search in a narrow window**: below 760 px typing in the search field keeps the field
  on screen with its focus, the results as the screen under it (the nav's list steps aside), so the
  rest of the query lands in the field. Pinned by ui/features/settings/SettingsOverlay.search.test.tsx
  :: keeps the field and its focus, with the results as the screen below it; journeys/test_dialogs.py
  :: typing_in_the_settings_search_of_a_narrow_window_keeps_the_field.
- **Esc in a search field that holds text clears it first**, inside any dialog (`SearchInput` marks
  itself `data-owns-escape` while it has text, which `Modal`, `FullScreenDialog` and `Drawer` honour
  before Radix closes the dialog); the next Esc closes. Pinned by ui/primitives/
  SearchInput.dialog.test.tsx :: clears a field that holds text first, and only the next Escape closes
  (Modal and full-screen dialog); journeys/test_dialogs.py ::
  esc_in_the_settings_search_clears_the_field_first.
- **A full-screen dialog closes only by Esc or its own buttons**: a click beside it (the 8 px margin
  the TUI shell leaves around Settings) does not close it. The lightbox and drawers keep their
  click-outside close. Pinned by ui/primitives/SearchInput.dialog.test.tsx :: stays open when the page
  beside it is clicked.
- **Closing Settings in a narrow window with no chat open** hands focus to the header's navigation
  button, the control that opens the list; never the page. Pinned by ui/primitives/Modal.test.tsx ::
  lands on the header button that opens the navigation, never the page; journeys/test_dialogs.py ::
  closing_settings_in_a_narrow_window_with_no_chat_open_keeps_focus_off_the_page.
- **Not pinned**: drawers in real WebKitGTK.

### M16. Menus and lists

- **Rule**: Menu entries keep submenus, checks and disabled state in the profile card and the action
  sheet. Shift+F10, the Menu key and Mod+Enter open the focused item's menu. Every list is one tab
  stop; in the sidebar it is a row, or, when no row shows (every category collapsed with nothing
  pinned, unread or open), the first section header, so the category can be expanded by keyboard. Long pickers (over 80 rows) are windowed and Enter always picks the highlighted row, even
  after it scrolls out; member lists keep one tab stop on a mounted row.
- **Why**: Bug report (long lists) and plan.
- **Pinned by**: ui/features/newChat/longLists.test.tsx (all); ui/features/groups/
  ContactChecklist.test.tsx; ui/features/members/MemberList.test.tsx (all); ui/features/members/
  MenuEntryButtons.test.tsx; ui/features/chat/message/MessageActionSheet.test.tsx;
  ui/features/sidebar/ConversationList.collapsed.test.tsx :: has its first heading as the one tab
  stop while no row shows; journeys/test_sidebar.py ::
  collapsed_category_with_nothing_showing_can_be_reached_by_tab.
- **A message menu follows its data while open**: entries that depend on the chat's state (Pin,
  Reply, React and Forward need it accepted, which comes from contacts and accepted chats that load
  after the first paint) appear in a menu that is already open once that data arrives. Pinned by
  ui/features/chat/message/MessageItem.refusals.test.tsx :: an open menu follows the data it was
  built from.

### M17. "Message" in a profile card focuses the opened chat

- **Rule**: Choosing "Message" in a profile card focuses the opened chat, not the member row.
- **Why**: Bug report.
- **Pinned by**: ui/features/members/ProfileTrigger.test.tsx (the Message tests).
- **The card is open for a person, not for a row**: the member list owns whose card is open, so a
  member promoted or demoted (their row is rebuilt under the other heading) keeps the card open, as
  a rename does; it closes when they leave the group and does not come back if they rejoin. In the
  bottom sheet, as in the popout, opening focuses the card's primary action ("Message"), never the
  private note. Every text line of the card (name, profile name, about, role, number) wraps
  anywhere, so a long unbroken name stays inside it. Pinned by ui/features/members/
  MemberList.rows.test.tsx :: keeps the card open when its member is made an admin; ... demoted;
  closes the card when its member leaves the group, and does not bring it back;
  ProfileTrigger.test.tsx :: focuses the Message button when the sheet opens, not the private note;
  journeys/test_dialogs.py :: profile_card_stays_open_when_its_member_is_made_admin,
  a_long_unbroken_profile_name_stays_inside_the_card.
- **A member we have no contact for is listed** as "Unknown contact" (as a request or invite is), so
  the section counts match the header's count. Counts read "1 member", not "1 members" (group
  details, the space picker). Names in accessible labels ("... options", "...'s profile", "Remove
  ...") have bidi controls stripped, like every other label built from a name. Pinned by
  src/test/shell.test.tsx :: buildMemberSections; MemberList.rows.test.tsx :: shows them as "Unknown
  contact", so the section counts add up; leaves bidi controls out of the card label and the row
  menu label; ui/features/groups/groups.test.tsx :: says "1 member" for a group of one.
- **Requests and invites hand focus on like member rows** (M15), in the member list's one hand-off
  (`useHandOffRow`): a request or invite row with focus that goes (answered on the phone, revoked)
  hands focus to the next row's control, else the previous, else the list's tab stop; a request that
  became a member goes to that member's row when no row follows it. Approve or Deny through their
  dialog, and Revoke, hand focus the same way once the dialog has closed (next request or invite,
  else the approved person's row, else the tab stop), never to the sidebar's open conversation.
  Cancel still returns to the button that opened the question. Pinned by
  MemberList.rows.test.tsx (the requests and invites tests); groups.test.tsx :: puts focus back in
  the member list after a request is approved, not on the sidebar; journeys/test_dialogs.py ::
  request_answered_on_the_phone_under_a_focused_approve_button.
- **Add members: a contact who joins meanwhile**: their checkbox, if it has focus, stays focusable
  while inert (`aria-disabled`, ignoring clicks, `useSoftDisabled` as `Button` and `Switch` do) and
  turns `disabled` once focus leaves; they are dropped from the picks, so the count and the button
  are right. Pinned by groups.test.tsx :: keeps focus on the checkbox, and drops them from the picks;
  journeys/test_dialogs.py :: contact_added_on_the_phone_under_a_focused_add_members_checkbox.
- **A member action question closes when it no longer applies** (M15: a dialog whose subject
  disappears), with a short toast: Remove, Make admin and Remove admin when the person is no longer
  a member (or the role already is the one asked), Approve and Deny when the request is gone, Revoke
  when the invite is gone. A question whose own answer is running stays. Pinned by groups.test.tsx
  :: a member action whose subject went (all); journeys/test_dialogs.py ::
  make_admin_question_closes_when_its_member_leaves_the_group.
- **My profile follows what is stored**: only the fields the user has edited are kept in the editor;
  the others follow the stored profile (a name changed on the phone shows), and Save is on only when
  the draft differs from what is stored now, so it never writes an old value back. Saving clears the
  edits. Pinned by ui/features/settings/pages/ProfilePage.test.tsx :: follows a change made
  elsewhere in the fields that were not edited, and keeps an edit; leaves Save off when nothing was
  edited and the profile changed elsewhere; turns Save off when the stored profile catches up with
  the edit; journeys/test_dialogs.py :: my_profile_follows_a_name_changed_on_the_phone. Whether the
  phone's profile edit reaches the app depends on signal-cli forwarding it (a contacts or directory
  sync event refreshes self through the contact list); the app does not poll for it.

### M18. Delete for me syncs with your other devices

- **Rule**: A message you delete for yourself here is also removed on the phone and your other linked
  devices (local first; a failed sync never brings it back and reports no error; unsent messages and
  system lines are not synced). Deletes made on the phone are applied here: a single message by
  author and sent time (or the latest edit's time, as Signal matches revisions), and a chat delete up
  to the newest message the phone still had, with a full delete clearing what is left only when no
  real message remains. Unsent messages are kept. Deleted messages are remembered so a replay after a
  reconnect cannot bring them back, and an open chat updates once per synced delete. Only deletes
  from your own other devices count. The local delete is stored first, like every other removal:
  when storage refuses it (reported, not thrown) nothing else changes (the message, unread count,
  sidebar preview and the remembered deletes all stay as they were; pinned by
  core/services/sendRaces.test.ts :: describe "deleting a message for me when storage fails"). The phone's history archive never brings a deleted message
  back: what you delete for yourself (here, on another device, or by a purge of a disappearing
  message) is kept in an encrypted per-account record (single messages by author and sent time,
  newest 7 500, the ids of messages that expired in a separate list of the newest 2 500, so a busy
  disappearing-messages chat cannot push the user's own deletes out, and the ids a chat delete
  removed in a third list of the newest 2 500, so a few big chat deletes cannot push them out either;
  a chat delete as one "cleared up to" sent time per conversation), and neither the
  older-history paging, the background import nor the first-sight seed writes a message it names. A
  delete from the phone for a message or chat not imported yet is kept too, so the later import
  skips it. A live message is checked against the per-message entries of the record only (a replay after a
  restart of a message deleted for me or expired does not come back, and an edit or a reaction naming
  one stays dropped); a chat's cleared time is not applied to it, as that time is the sent time of
  one sender's message and another sender's clock can sit below it, so a live message is compared with
  it only by the time the Signal server received it (`serverReceivedTimestamp`, never the sender's
  clock): one the server received at or before the mark is a replay and is dropped, a new message
  with an old sent time but a new server time shows; with no server time only the per-message entries
  apply. A chat delete (from the phone, or a deleted request here) also records the ids of the
  messages it removed (the newest 1 000 per delete, in their own list of the newest 2 500; a deleted
  request here uses that list too, not the per-message one), so a
  replay of exactly those after a restart stays gone. The cleared time is never trusted past when the
  delete happened: it is the sent time of a message on a sender's clock, so it is recorded as the
  smaller of that and the time the delete happened (the delete sync's server receive time; with none,
  this device's now), is stored with that write time, and is clamped again on load to its write time
  (an older record without one gets one); a sender dated an hour or a century
  ahead can never hide a message that reaches the server after the delete. This device's clock never
  lowers a mark once written: a slow clock at write (with a server time) or at load keeps it, even
  days behind (a dead clock battery, a resumed VM), because a mark with a write time is only ever
  clamped to that write time. Only an older record without a write time falls back to this clock: a
  mark more than a day past it, which no real delete leaves, is clamped to now and gets a write time,
  so it is never re-clamped (marks an earlier version already clamped stay as stored). Recorded, not changed: the anchor message of a
  synced clear whose sender's clock ran fast has a sent time above the mark, so the archive cannot
  tell it from a later message; it is covered by its own tombstone (the ids of what the delete
  removed), not by the mark. Every reader of the mark
  goes through the clamped value: the live comparison above, `keep` and `isDeleted` (the archive,
  the background import, the first-sight seed) and the older-history paging in `HistoryService`. The
  archive paths, which only replay history, keep the cleared time. Sign-out and erasing local data remove the record with the rest.
  Deleting a single attachment on the phone is applied too: the attachment goes from the message here
  (matched by its client uuid, else the digest of its encrypted blob; no match changes nothing) and
  the message stays. A message left with no text, attachment, sticker, poll, preview, custom emoji
  or quote is removed like a deleted message (and remembered for the archive); a partial delete
  leaves no mark. The app never sends one (no UI deletes a single attachment).
  Once a message has left the app for good (deleted for me here or on another device, deleted for
  everyone by someone else or by a group admin, expired, its message request or chat deleted, or an
  attachment deleted on the phone), signal-cli is told to remove what it keeps for the attachments:
  the downloaded file, its preview, the stored key and any pending re-download request. It runs in
  the background and never delays or undoes the removal, a failure is only logged (no toast), an
  attachment another stored message still shows is left alone, and an older signal-cli simply skips
  it. What counts as the message's attachments includes the files nothing shows: the thumbnails of
  its quote and the avatars of contacts it shares (signal-cli downloads them; the message keeps their
  ids unrendered, so they go with it and never while another message still names them). An id the
  desktop shell would refuse (a path, `..`, a control character, over 512 bytes) is dropped and
  reported, never sent, so it cannot stop the rest; a batch that fails does not stop the next, and
  its ids are tried again on the next release or connect (a few times, a bounded number of ids,
  kept in memory only). A try is spent only when signal-cli answered with an error for the batch:
  while it cannot be reached (offline, restarting, not connected, a timeout) nothing is spent, so
  ids are never given up on just because the backend was down. signal-cli deletes a file stored under any plain name, including ones an
  older build made from a sender's raw file extension, and counts an id as deleted only when its
  file went (or it had none and its pointer went); a removal and a download or backfill answer for
  the same id never interleave, and a late backfill answer for one of several requested attachments
  skips only the forgotten one. Stories are not received at all (`--ignore-stories`), as Snowdrop
  shows none. Not covered: the user's own delete for everyone, "clear history" (the archive is
  re-imported after it), view-once media (never kept as an attachment of the message, so no id is
  held for it), a quote's thumbnails when the message shows nothing else of it (the message is not
  stored), and the ids waiting to be retried when the app closes. History archive messages hold no
  such ids: signal-cli never downloads an archive's quote thumbnails or contact avatars.
- **Why**: User request (a delete made on one device should show on the others).
- **Pinned by**: core/services/deleteSync.test.ts (all groups: outgoing, incoming messages, incoming
  chat deletes, edited messages, tombstones, one store update, other chats and authors);
  core/services/deletedMessages.test.ts (the record, its bound and erase; a deleted oldest message
  stays gone when paging older, also after a restart; the import, the first-sight seed and a purged
  message skip what is deleted; a synced delete or chat delete for what is not imported yet is kept;
  a message after a chat delete still shows; a live message is checked by id only; a slow local
  clock never lowers a mark, at write or at load, also a clock more than a day behind, and a mark far
  past it is still clamped);
  core/services/messageRequests.test.ts :: the ids of a deleted request go to the chat-delete budget;
  core/services/syncReplay.test.ts :: describe "a replay
  after a restart" (deleted for me, expired, a live message under a chat's cleared mark still shows, edit of a deleted message),
  describe "a chat deleted on the phone" (a replay of a removed message after a restart stays gone; a
  slow sender clock keeps a new message, a server time at or below the mark drops a replay; a named
  message dated an hour ahead or in 2100 keeps later messages; the mark is the arrival time when the
  sync has no server time; a replay after a restart stays hidden with the mark clamped);
  core/services/deletedMessages.test.ts :: never lets a mark be later than when it was written;
  clamps a stored mark on load; keeps chat-delete tombstones in a budget of their own;
  normalise.test.ts (the sync's server time reaches the event);
  app/dataScope.test.ts :: includes the record of
  deleted messages; core/services/deletedMessages.test.ts :: stays small once sealed at its bound, so
  it cannot crowd out the other stored keys (all three lists full, 917 KB, under 950 KB); keeps expired ids apart:
  filling their list never drops a delete the user made; reads a version 1 record; core/backend/
  signal-cli/SignalCliBackend.test.ts :: describe "SignalCliBackend: delete for me sync" (sends the
  chat and each message as author and sent time; reports a deleteForMe from the user’s own device as a
  backend event); core/backend/signal-cli/normalise/normalise.test.ts :: describe "normaliseReceive:
  delete for me synced from the phone"; core/backend/signal-cli/capabilities.test.ts :: describe
  "supportsDeleteSync"; core/services/attachmentCleanup.test.ts (a synced attachment delete by client
  uuid or digest, no match, an emptied message, text kept; no try spent while signal-cli is unreachable, a try spent for an answered error; the files dropped after a delete for me
  and a delete for everyone, an attachment another message shows left alone, no feature, a failure
  reported); core/persistence/MessageRepository.attachmentsInUse.test.ts; SignalCliBackend.test.ts ::
  describe "SignalCliBackend: deleteAttachments"; normalise.test.ts (attachment deletes and the
  identifiers a received attachment carries); capabilities.test.ts :: describe
  "supportsAttachmentDelete".
- **Not pinned**: the Java side in signal-cli patches 0027, 0028 and 0029 and signal-service-java 0004 and
  0005 (they run in `scripts/build-signal-cli.sh --test`, not in Vitest). Past 7 500 deleted
  messages the oldest entries are dropped, and a message that old comes back if something pages the
  archive that far (the same for the 2 500 expired ids). The record stays one localStorage value
  (rewritten whole on each change), so the bounds keep it near 730 KB sealed with the two older lists full (920 KB with the chat-delete list too) instead of crowding out the other keys in the origin's
  roughly 5 MB quota; no existing encrypted IndexedDB store could hold it without a database version
  bump and an async read path. A send never uses signal-cli's file of a received attachment (a forward
  reads the bytes first and sends them), so the cleanup scan cannot take a file from a send in flight. With the encrypted vault on, an attachment whose file was already evicted from
  the runtime directory when it was deleted keeps its encrypted copy in the vault (docs/ENCRYPTION.md,
  "Attachment budget"); the pointer, and with it the key signal-cli holds, is gone either way.

### M19. A reaction or pin that fails says so

- **Rule**: A reaction, taking one back, a pin or an unpin that cannot be sent is taken back on the
  message and says so in an error toast, as a failed delete, vote or edit does: "Couldn't send your
  reaction", "Couldn't remove your reaction", "Couldn't pin that message", "Couldn't unpin that
  message".
- **A failed reaction undoes only itself**: if your reaction has since become another one (a later
  click that went through), that stays; the failed one restores what it replaced.
- **Reactions to one message go out in order**: each is shown at once, but they reach the backend
  one after the other in the order they were made, so adding then removing one ends with it removed
  for everyone, not only on screen. When a call gets no answer at all (the daemon is unreachable,
  the connection is lost or it stays silent), the reactions queued behind it for that message fail
  at once and are taken back, instead of each waiting its own timeout; a call the daemon answered
  with a refusal does not fail the ones behind it. Pinned by core/services/sendRaces.test.ts ::
  describe "reactions to one message during an outage" (both).
- **Overlapping edits and deletes of one message**: a failed earlier edit or delete never undoes a
  later one that went through; only the newest unfinished one may undo itself, and it goes back to
  what the backend last accepted, not to a change that was still unconfirmed.
- **Why**: Decided with the connection fixes: it used to vanish without a word.
- **Pinned by**: ui/features/chat/message/actions.test.tsx :: describe "a reaction or pin that could
  not be sent" (all four); core/services/races.test.ts :: describe "overlapping reactions" (both);
  core/services/sendRaces.test.ts :: describe "reactions to the same message", describe
  "overlapping edits and deletes of one message" (all four).

### M20. Quick reply and quick edit keys

- **Rule**: Mod+↑ / Mod+↓ reply to the previous / next message, and Mod+Shift+↑ / Mod+Shift+↓ edit
  your previous / next message. They are ordinary default shortcuts (rebindable and listed in
  Settings → Keybinds; Mod is Cmd on macOS; with Alt, or the other of Ctrl and Cmd, held they do not
  match). They work wherever focus is in the open chat: the composer (also in Vim mode's Insert and
  Normal mode, and with a reply or an edit already open), the message list, a message's controls and
  the inline editor; and nowhere else: a dialog, a menu, a picker, the composer's suggestions, the
  switcher, search, Settings or a voice message being recorded leaves them to their own meaning. In
  the composer they replace the field's own paragraph jump. **Reply**: with none pending Mod+↑ starts
  one to the newest message R would accept; each further Mod+↑ moves it to the next older one that R
  accepts, Mod+↓ to the next newer one, and Mod+↓ past the newest cancels it (with none pending it
  does nothing). Mod+↑ at the oldest loaded message asks for older history, as ↑ on the list does,
  and stays; a chat with no message R accepts (one you cannot write in) does nothing. What is typed
  stays; focus stays in the composer, and from the message list goes to the composer, as with R. The
  message is scrolled into view only when it is off screen and gets the reply bar and mark R gives.
  **Edit**: Mod+Shift+↑ starts editing your newest message E accepts (24 hours, has text, ten edits,
  note-to-self exempt), then steps to older or, with Mod+Shift+↓, newer ones, stays on the oldest, and
  closes the edit past the newest. Leaving an edit that way, to another message or to close it, keeps
  its typed text for when that message is edited again (Esc still cancels and drops it). Closing
  from the inline editor puts focus in the composer, or on the message list with Vim's navigation
  keys on. The keys never change Vim's mode and are not Vim keys.
- **Why**: User request (reply to and edit messages from the keyboard without leaving the field,
  also with Vim mode on).
- **Pinned by**: core/commands/commands.test.ts :: binds each default to the keys docs/KEYBOARD.md
  lists, and lists nothing else; core/stores/ui.test.ts :: closes an edit keeping its typed text, and
  just closes one with none; ui/features/chat/quickKeys.test.tsx (all: the reply walk, skipping what
  R refuses, the oldest message, from the list, a chat you cannot write in; the edit walk, the oldest,
  typed text kept, from the inline editor, Mod+↑ is not "edit the last message"; Alt and the wrong Mod,
  a dialog, a menu or recording, focus outside the chat; rebinding); ui/plugins/vim/vim.integration.test.tsx
  :: describe "Vim mode: quick reply and edit keys" (Insert, Normal, from the list);
  journeys/test_keyboard.py :: quick_reply_keys_step_and_cancel; journeys/test_vim.py ::
  vim_normal_mode_quick_edit_key_opens_the_edit.

---

## P. Composer

### P1. Esc always makes progress

- **Rule**: Each Esc in the composer takes the next step: close suggestions, cancel the reply, mark
  read (empty draft with something unread), otherwise move focus to the message list keeping the
  draft; it blurs if there is no list. Esc on the reply bar's Cancel button cancels the reply. While
  recording, Esc cancels the voice message (with Vim mode on as well) and focus goes to the composer,
  as the recorder's Cancel button does. Esc right after
  sending works too: the newest message becomes current.
- **Why**: Bug report: Esc did nothing with text typed and focus got trapped.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: goes autocomplete, reply, mark read,
  then leaves; moves focus to the message list and keeps the draft; leaves from an empty draft with
  nothing unread, without marking read; blurs the field when there is no message list to focus;
  Esc on the reply bar's Cancel button cancels the reply and returns to the field;
  ui/features/chat/composer/Composer.voice.test.tsx :: Cancel and Escape discard the recording and
  turn the microphone off, Escape too leaves focus in the composer; journeys/test_vim.py ::
  vim_escape_cancels_a_voice_recording; journeys/test_composer.py ::
  esc_on_the_cancel_reply_button_cancels_the_reply; journeys/test_keyboard.py :: esc_from_the_composer; journeys/
  test_keyboard.py :: esc_right_after_sending.

### P2. Composer buttons sit right of the field

- **Rule**: In order: Stickers, Emoji, then one "More options" menu last (Upload a file, Poll in groups
  only, Voice message with its shortcut shown only while nothing is staged). Nothing sits left of the
  field in either shell. Files can still be dragged or pasted.
- **Why**: Bug report: the mic button sat left of the field in the TUI shell.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: puts every button after the text field:
  Stickers, Emoji, then More options last; offers a file, a poll and a voice message in a group;
  offers no poll in a one-to-one chat, where Signal Desktop has none; leaves out the voice message
  while there is a draft to send; ui/features/chat/composer/StickerPicker.test.tsx :: puts the sticker
  button right before the emoji button; journeys/test_composer.py ::
  composer_buttons_sit_right_of_the_field, composer_buttons_sit_right_of_the_field_in_tui (by
  bounding boxes).
- **Not pinned**: nothing.

### P3. Enter sends

- **Rule**: Enter sends and Shift+Enter inserts a newline (swappable in settings); Enter is ignored
  during IME composition. The text is sent without its leading and trailing blanks and empty lines
  (an edit is saved the same way); a body that is only blanks sends no text, so it goes out with
  staged files and with nothing staged does nothing (the field is left as it was). Vim's Normal mode
  is not swapped by the setting (M13).
- **Why**: Signal parity and user request.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: sends on Enter and inserts a newline on
  Shift+Enter; swaps Enter and Shift+Enter with the setting; ignores Enter while an IME is composing
  (isComposing or keyCode 229); ui/features/chat/composer/Composer.test.tsx :: sends the text without its leading and
  trailing blanks and empty lines; sends no text with files when the body is only blanks, and nothing with
  neither; ui/features/chat/message/MessageEditor.test.tsx :: sends the edit without leading and trailing
  blanks and empty lines; closes without sending when only blanks were added.

### P4. Up in an empty composer edits your newest editable message

- **Rule**: Up in an empty composer edits your newest editable message, skipping stickers and
  messages past the window; it does nothing if all are past, or if there is text. A message still
  sending is skipped too, so Up edits the one before it.
  Up on the message that is already open in the editor goes back to it with what was typed. Text typed in
  an editor survives switching chats: coming back reopens the editor with it (only until the app
  closes; an editor nothing was typed in is simply closed). Saving or cancelling an edit puts focus in
  the composer, as Discord and Signal Desktop do (with Vim's navigation keys on, on the message list:
  M11). An edit open on a message that is deleted for everyone (here or from another device) closes
  with a "This message was deleted" toast; focus moves only if it was in the editor, to the message's
  row (a deleted message keeps its row), or to the composer when the row went too. Starting an edit of
  another message parks the first editor's typed text the way a chat switch does (`parkedDrafts`):
  editing the first message again reopens it with that text.
- **Why**: Signal parity, except for the sending message: Desktop opens the editor on it; here a
  message can't be edited until it has been sent (decided against matching Desktop). The rest: user
  decisions.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: edits the last own message with Up in
  an empty composer; opens the newest message that can be edited, skipping stickers and ones too old;
  opens nothing on ArrowUp when every own message is past the window; does not start editing when
  there is text; journeys/test_keyboard.py :: reply_then_edit (reply, then Up to edit it);
  edit_the_same_message_twice (the editor takes focus every time, also for the same message);
  core/stores/ui.test.ts :: gives every edit of the same message a session of its own;
  ui/features/chat/message/MessageEditor.test.tsx :: takes focus each time the same message is
  edited again; ui/features/chat/composer/Composer.test.tsx :: keeps the text typed in its editor (Up on the
  message being edited); closes, saying so, when it is deleted for everyone; closes, and focuses the
  composer, when the message is removed under the editor; core/stores/ui.test.ts :: comes back with its
  text when its chat is opened again; is dropped when nothing was typed, and stays when the same chat is
  opened again; ui/features/chat/message/MessageEditor.test.tsx :: is the composer after a save and after a
  cancel; journeys/test_keyboard.py :: saving_or_cancelling_an_edit_returns_focus_to_the_composer,
  unsaved_edit_text_survives_a_chat_switch, up_on_the_message_being_edited_keeps_its_text;
  journeys/test_delete.py :: edit_closes_when_its_message_is_deleted_on_another_device;
  core/stores/ui.test.ts :: keeps the typed text of an edit that gives way to the edit of another
  message; journeys/test_keyboard.py :: starting_another_edit_keeps_the_first_editors_text.
  ui/features/chat/composer/Composer.test.tsx :: skips a message still sending: Up opens the newest
  one that has been sent.
- **Not pinned**: where focus lands in a restored edit (the editor reopens, but opening a chat moves
  focus as it always does); the "row went" focus is a unit test only.

### P5. A failed send restores the draft

- **Rule**: Words, files and reply come back when a send throws before staging (and for a sticker
  send); text typed meanwhile is not overwritten, even when the chat was left and reopened (a new
  composer) before the send failed: the stored draft decides. If the send fails after staging, the failed message
  stays instead of a restored draft.
- **Why**: Data safety; bug reports.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: puts the words, the files and the reply
  back when a send throws; does not overwrite what was typed while a failing send was out; leaves the
  failed message, not a restored draft, when the send fails after staging it; does not overwrite a
  newer draft when the composer was reopened before the send failed; ui/features/chat/
  composer/StickerPicker.test.tsx :: puts the reply back when the sticker send throws before anything
  is staged.

### P5a. A reply follows its message

- **Rule**: A reply ends when its message is deleted (for you, for everyone, expired, here or from
  another device): the bar goes, the draft stays. A message that only leaves the loaded window
  (scrolled far away, or its chat's window closed) keeps the reply and its quote: the bar and the
  quote use the copy kept when the reply began. A reply is never sent without its quote while the bar
  shows one; if the message is gone at send time, nothing is sent, the reply is cancelled and the
  draft stays.
- **Why**: Bug report: "Replying to Unknown contact", and the reply went out with no quote.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: cancels the reply, and keeps the draft,
  when its message is removed; cancels the reply when its message is deleted for everyone; keeps the
  reply, and its quote, when its message only leaves the loaded window; never sends without its quote
  while the bar shows a reply.
- **Not pinned**: a message deleted on another device while its chat's window is closed (nothing here
  sees that delete; the reply stays and sends its kept quote).

### P6. Suggestions

- **Rule**: `@` suggests members, `:` emoji, `/` commands. Tab or Enter accepts, but Ctrl+Tab does not.
  An accepted emoji (standard, image `:name:` or text emoticon) inserts no trailing space; a mention
  or command still adds one. So `:` suggestions also open right after an emoji or a `:name:` custom
  emoji (`😭:so`, `:wave::so`), besides the start, a space, a bracket or a quote; never after a
  letter or digit ("10:30", "http://"). Esc dismisses and it stays closed while typing on; in Vim mode suggestions show only in Insert.
  They open only from the user's own typing or caret move in the focused field (the composer and the
  inline editor alike): never for text that was already there, such as a restored draft ending in
  `@`, and they close when the field loses focus, staying shut until the next typing or caret move.
  Clicking an option does not count as leaving.
- **Why**: Bug report.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: accepts a member mention with Tab and
  sends it as a mention range; does not accept a suggestion on Ctrl+Tab, only on a plain Tab; dismisses
  autocomplete with Escape and keeps it closed while typing on; suggests slash commands from the
  registry; closes when focus leaves the field, and waits for typing or the caret before reopening;
  stays shut for a draft that ends in a trigger until the user types; accepts a standard emoji with
  Enter without adding a space after it; ui/features/chat/lib/lib.test.ts :: opens emoji suggestions
  right after an emoji or a :name: custom emoji, ignores lookalikes; ui/features/chat/message/
  MessageEditor.test.tsx :: opens suggestions only from typing in the focused field; journeys/
  test_composer.py :: suggestions_close_when_focus_leaves_the_composer;
  suggestions_stay_shut_when_a_draft_comes_back; ui/features/chat/composer/Composer.test.tsx ::
  does not accept a suggestion on Enter with { ctrlKey / metaKey / altKey } held.

### P7. Drafts

- **Rule**: Drafts persist per conversation. Staged files are part of the draft: they are still there
  when the user switches chats and comes back, and go out when it is sent. Text and the mentions
  picked for it are saved on the device and survive a restart; files are kept in memory for the session
  only (a File cannot be stored with the text), so a restart drops them. A staged file's preview stays
  valid while the chat is away; sending or removing the file releases it. Removing a staged file puts
  focus in the composer. A dismissed link preview stays dismissed for that URL while composing and
  returns when the URL leaves the text and is pasted again. The draft of a chat the user deletes (a
  message request) or leaves (Leave group, or Block, which leaves a group) is dropped at that moment,
  and only once the action went through; absence from a list that is still loading never prunes one.
  The staged files of a chat that is deleted or left go with it, their previews released. An empty
  placeholder chat the list drops because nothing was ever written in it (opened from a contact, then
  left) is not a delete: its staged files and its unread count and read position stay with the id,
  for the chat that appears under it when a message arrives.
- **Why**: Plan; bug report.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: persists the draft per conversation;
  ui/features/chat/composer/chatSmallFixes.test.tsx :: forgets a dismissed link once it is out of the
  text, so pasting it again previews it; ui/features/chat/composer/ComposerLinkPreview.test.tsx ::
  dismisses the card, which stays hidden for that url while composing; core/stores/local.test.ts ::
  drops the draft, with its mentions, of a chat the user deleted; core/services/messageRequests.test.ts
  :: delete drops the draft that was typed for the chat; blocking a group drops the draft of the group
  it left; test/groupService.test.ts :: drops the draft of a group the user leaves, and only a
  successful leave does; ui/features/chat/composer/Composer.test.tsx :: keeps staged files when the user leaves the chat
  and comes back; puts focus in the composer when a staged file is removed; ui/features/chat/composer/
  useAttachments.test.ts :: keeps what is staged for the chat while it is away, previews still valid;
  drops what is staged for a conversation when it is deleted, releasing the previews; keeps what is staged for a placeholder conversation that is only dropped from the list; core/services/ConversationDirectory.test.ts :: keeps the unread count of a dropped placeholder for the conversation that comes back;
  journeys/test_composer.py :: staged_file_survives_a_chat_switch,
  staged_image_keeps_its_preview_across_a_chat_switch, a_staged_file_is_sent_once_and_not_staged_again,
  removing_a_staged_file_puts_focus_in_the_composer.
- **Not pinned**: files across an app restart (dropped by design).

### P8. Link previews when sending

- **Rule**: On by default (including existing installs). The desktop fetches the first link's title,
  description and image as you type and sends it. Nothing is fetched when the phone has previews off
  (even if the local setting is on) or while the phone's value is still being read; no preview on
  messages with files; edits carry the preview, refreshed or dropped when the link changes.
- **Fetches are aborted**: a fetch still running when its link is dismissed, edited away or changed,
  when the composer goes away or when previews are turned off is aborted through the signal the fetch
  function takes, not only ignored. The desktop command itself cannot be cancelled (nothing on the
  Rust side takes a cancellation), so there the answer is dropped and its picture released.
- **Why**: Signal parity; an old default was wrong.
- **Pinned by**: ui/features/chat/composer/ComposerLinkPreview.test.tsx (all); core/stores/
  settings.test.ts :: defaults linkPreviews to on; migrates v3 settings to v4, turning linkPreviews
  on; core/services/services.test.ts :: drops the preview, for everyone, when the edit removes its
  link; ui/features/chat/message/MessageEditor.test.tsx (preview cases).

### P9. Attachment limits

- **Rule**: The limit is 100 MB. Oversize or empty files are refused when attached (a mixed drop keeps
  the valid ones) and again before forwarding or staging, with a message naming up to three files.
- **Count**: at most 32 files in one message, as in Signal Desktop's composer (it refuses the 33rd
  with a "maximum attachments" toast). The composer keeps the files that fit, in order, and refuses
  the rest with a message in the same style ("isn't added: a message has at most 32 files"); the
  send service refuses more than 32 too.
- **Your own file stays a file**: every file sent gets a local URL for its row, not only images, so
  while it is pending or after a failed send the row shows the file normally (name, size, Download)
  instead of "Not available on this device"; Retry sends the original bytes again.
- **Local URLs have one owner**: the object URLs the composer or forwarding makes for a send belong to
  the send service from the moment `send` is called. They are released once when the send is refused,
  cannot be staged, is abandoned (its chat deleted, deleted while sending) or its failed message is
  discarded or replaced; the composer releases them itself if `send` is never reached. A message that
  shows one (no URL of its own from the transport) keeps it for the session only: no `blob:` URL is ever
  written to storage (messages, link-preview pictures, outbox entries), because it is dead after a
  restart.
- **Memory**: the files of one send are read and encoded two at a time, not all at once. There is no
  total size cap beyond the per-file one.
- **The tray**: an image the webview cannot decode (HEIC) shows the file tile, not a broken picture.
- **Why**: Bug: rows and blobs were stored for files that could never go out; preview URLs leaked;
  dead `blob:` URLs were stored and shown after a restart; many large files were held in memory at once.
- **Pinned by**: core/services/sendLocalMedia.test.ts (all); core/persistence/
  MessageRepository.localUrls.test.ts :: never stores a blob: URL (both repositories); ui/features/chat/
  composer/Composer.test.tsx :: releases the local URLs it made for a send that never started;
  ui/features/forward/send.test.ts :: releases the local pictures of a forwarded file when its failed
  message is replaced; ui/features/chat/composer/AttachmentTray.test.tsx (both); core/backend/
  signal-cli/SignalCliBackend.test.ts :: prepares the files of one send two at a time; core/lib/
  mapLimit.test.ts; ui/features/chat/composer/useAttachments.test.ts :: keeps the files that fit under the
  per-message limit; Composer.test.tsx :: gives every sent file, not only images, a local URL;
  services.test.ts :: a retry sends the failed message again with its file; journeys/test_composer.py ::
  a_failed_send_of_a_file_still_shows_the_file_and_retry_sends_it_again;
  core/domain/limits.test.ts (all); ui/features/chat/composer/Composer.test.tsx ::
  refuses a too-large file with a message and keeps the rest of the drop; adds no attachment for an
  empty file, and counts many refused files; core/services/services.test.ts :: refuses an oversize or
  empty file before staging anything.

### P10. Paste

- **Rule**: Ordinary text paste is left to the browser. Web links stay text even when the clipboard
  advertises a URI list. Files paste only from a native gesture (Linux native read), never twice;
  native clipboard errors surface without attachments. Pasting with an ownerless clipboard does not
  crash the app.
- **Why**: Security audit; a crash bug.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: does not read the native clipboard for
  ordinary text; keeps copied web links as text even when they advertise a URI list; surfaces native
  clipboard errors without adding attachments; does not attach a file twice when both clipboard lists
  expose it; src-tauri/src/paste_gate.rs :: closed_until_a_gesture_opens_it; src-tauri/src/
  gtk_clipboard_guard.rs :: a_failed_request_reaches_the_caller_as_no_targets.
- **Not pinned**: the real WebKitGTK crash end to end (only the guard function is tested).

### P11. Stickers in the composer

- **Rule**: The sticker button opens a picker (Recent first, then installed packs). Clicking sends at
  once (optimistic, outbox, retry), honours an active reply and leaves the draft. It is hidden when
  the backend cannot list packs; a received sticker's pack dialog can install the pack; recent stickers
  are stored as identifiers only. PageDown and PageUp in the grid show the next or previous pack and
  keep focus in the picker, on the cell at the same position of the new pack (else its first; on the
  pack's tab when it has no stickers), never on the page (M15).
- **Why**: Feature request.
- **Pinned by**: ui/features/chat/composer/StickerPicker.test.tsx (all); ui/features/chat/message/
  StickerPackDialog.test.tsx (all); core/stores/local.test.ts :: keeps the most recent stickers first,
  once each, capped; journeys/test_composer.py :: sticker_picker_page_keys_keep_focus_in_the_picker.

### P12. Polls

- **Rule**: Create from More options in groups only (not 1:1); 2 to 10 options, question up to 100
  characters, option up to 100 UTF-16 units; Send disabled until typed. Vote and end are optimistic
  with rollback; only the author ends a poll (after asking); the latest vote wins by `voteCount`; a
  half-written poll is kept per chat while the app runs (when the dialog closes, and across a switch
  to another chat and back, like text drafts and staged files) and forgotten once sent; Ctrl+Enter
  sends. A vote clicked while another is on its way is never dropped: it shows at once and sends are
  serialised, the newest waiting answer replacing older waiting ones (a vote carries the whole set of
  choices); a failure puts the answer back to what the server last accepted, with the one toast. The
  end question closes when the poll was ended elsewhere (M15). An end carries its time: a vote sent
  before the end (by its sent time) still counts when it arrives after it, one sent later never does.
  A vote is news (notification, unread) only when that voter's set of choices changes: the same set
  re-sent with a higher count is not. Votes are applied from whoever signal-cli delivers them for,
  with no membership check of our own (a removed member's earlier vote can arrive late).
- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/chat/composer/PollCreateDialog.test.tsx (all); ui/features/chat/
  composer/pollDraft.test.ts (all); core/domain/poll.test.ts (all); core/services/polls.test.ts (all);
  ui/features/chat/message/PollCard.test.tsx; ui/features/chat/message/MessageItem.poll.test.tsx
  (:: applies votes clicked while one is on its way at once, and sends the newest after it; puts the
  answer back to what the server last accepted when a later vote fails; closes the end question when
  the poll was ended elsewhere); ui/features/chat/composer/Composer.test.tsx :: keeps a half-written
  poll per chat across a chat switch, and forgets it once sent (P12); core/services/polls.test.ts ::
  describe "votes and ends that beat their poll".

### P13. Voice notes

- **Rule**: The mic in an empty composer (and Mod+Shift+Y) records a mono MP3 (96 kbit/s, LAME wasm)
  with a timer, live levels and Cancel/Send, up to one hour; Esc cancels; the microphone is released
  on stop, cancel or leaving. Losing window focus keeps the recording as a draft; it sends as a Signal
  voice message; a file next to a voice draft is refused.
- **Too short**: a recording under one second, or with no audio at all, is thrown away as Cancel does
  (nothing is sent or kept, the microphone is off), with no message. This is our rule (not read from
  Signal Desktop): a tap and release is not a note.
- **A broken encoder**: an encoder error while recording stops the recording, turns the microphone off
  and shows the recorder's "stopped working" error; it never stays in "recording".
- **Waveforms**: a note that is read but cannot be decoded is remembered as having no waveform (same
  bound as the others), so it is not decoded again on every render; a failed read is tried again.
- **Why**: Signal parity; a tap-and-release sent an empty note; an encoder error left a stuck state.
- **Pinned by**: ui/features/chat/composer/Composer.voice.test.tsx (all); ui/features/chat/voice/
  recorder.test.ts :: stops cleanly and reports it when the encoder throws; useVoiceRecorder.test.tsx
  :: throws away a recording under one second, throws away a recording that has no audio, reports an
  encoder failure mid-recording; waveformCache.test.ts :: loadWaveform (all three); mp3Encoder.test.ts.
  journeys/test_composer.py :: voice_message_waits_for_the_permission_and_cancels (the recorder's
  starting state, Send off, Esc cancels), voice_message_refused_microphone_says_so (a denied
  permission, from the shortcut and the menu).
- **Not pinned**: a real recording (the runner has no microphone) and the AudioWorklet at runtime;
  `src-tauri/src/mic_gate.rs` has unit tests for the gate only.

### P14. Custom emoji and emoticons

- **Rule**: `:name:` autocompletes, inserts as `:name:` and renders inline (jumbo when alone). Text
  emoticons insert their text; a hand-typed `:name:` expands at send before markdown and mention
  ranges. Other Snowdrop users get the emoji through a hidden field (official apps see `:name:`).
  Received custom emoji can be added ("Add to my emoji") with name-clash rename and duplicate
  detection, never overwriting; the 32-entry cap is shared. A message you sent keeps the emoji it was
  sent with: `Message.sentEmoji` holds only `{ name, image }` references, `image` being the SHA-256 of
  the emoji's data URI, and each image is kept once under that key in the message repository
  (`putEmojiImage` / `readEmojiImage`: the encrypted IndexedDB store `emojiImages`, DB version 8, beside
  the history, never the local store), written at send time if not there yet (on the same write queue as the history, so clearing it
  also removes an image whose write was still pending; an image that can no longer be read is
  replaced by the next put and reads as missing). Removing or replacing an
  emoji later changes neither the message nor the stored image (it is never deleted with an emoji or a
  message; the store is bounded by the distinct images ever sent, each at most 256 KB) and wiping the
  history (sign-out, Leave demo, clear) wipes it. A name a message was not sent with stays text. A
  message stored before this was kept has none and still resolves against the collection; an edit
  keeps the emoji the message already had.
- **Why**: User request.
- **Pinned by**: core/stores/customEmoji.test.ts (all); ui/features/chat/composer/
  CustomEmojiPanel.test.tsx (all four); ui/features/chat/message/CustomEmojiCard.test.tsx (all);
  core/services/services.test.ts :: includes the sender own custom emoji used in the text, when the
  backend supports delivering them; keeps the emoji a message was sent with (P14); stores one image
  for any number of messages that use the same emoji (P14); never attaches customEmoji when the
  backend has not advertised support for it; core/persistence/emojiImages.test.ts (all, both
  repositories, including a put issued before the clear); ui/features/chat/message/useCustomEmojiResolver.test.tsx (all); journeys/test_composer.py ::
  removing_an_emoji_keeps_it_in_the_messages_already_sent; ui/features/settings/pages/
  CustomEmojiPage.test.tsx.

### P15. Markdown and mentions

- **Rule**: CommonMark-style inline styles (bold, italic, strike, mono, spoiler `||`); `_` never
  intraword, but `*`, `~~` and `||` open and close inside a word (a range can start anywhere, and the
  editor writes it back that way; a lone `a||b` stays literal); fenced code; URLs atomic (a
  backslash ends one, so an escape right after it still works). Offsets are UTF-16 code units (Signal's wire units); body
  ranges are capped at 500; mentions attach after markdown parsing; the draft format is honoured
  regardless of the markdown setting. Slash commands follow the setting for what the user typed
  after them (with "Convert markdown" off it stays literal) and keep their own formatting (the
  faces, `/me`'s italics, `/spoiler`'s range). Only a member picked from the "@" list is a mention: a typed
  "@Name" is plain text. The picked mentions are saved with the draft (not worked out again from its
  text), so a restored draft has exactly the mentions it had; emptying the field forgets them, and deleting or editing a mention in the text forgets that one (the
  people still mentioned keep theirs, a person picked afterwards is not mistaken for the one removed).
  The edit is read from the textarea's real range (selection before the change, caret after it; a
  programmatic replace passes its own range; the range noted before a browser edit is dropped once
  its input event is done, or by the next task when none followed because the browser event was
  cancelled, so it never applies to a later change made from code), and only guessed by diffing the texts when no range is
  known (for two adjacent identical mentions the guess is the later one: the text is the same either
  way, and every real edit has a range; recorded, not changed). A removed token is stashed (at most 20 per draft or per message edit, with its label and
  where it stood) and comes back in place of a plain occurrence when the same label text returns
  (undo, redo, paste, drop, cut and paste, a typo taken back by undo; never typing the label by hand, which would notify someone the user removed); a new pick never takes a stashed token.
  Tokens are one per occurrence (the same person mentioned twice has two), and a label typed or
  pasted without a pick holds its place in that list as a "no token" entry (sent as text), so it
  never shifts the pairing of later picks; a new pick is placed among the same-label entries by the
  number of occurrences before it, so a pick inserted earlier in the text keeps its own person.
  Occurrences past the end of the list (text that never went through the draft) reuse the last id.
  **Round trip** (edit seed, forward, Copy as Markdown): ranges → markdown → ranges keeps the text,
  every mention and every style on non-space characters (code exactly, spaces and backticks
  inside it too). Two people with one name keep their own ids (the n-th "@Name" takes the n-th
  token; past the last, the last id is reused). What markdown cannot say is widened, never
  dropped: a style over part of a code span or web address covers all of it (a spoiler stays
  hidden), crossing bold and italic become nested, a style on the spaces at the edge of a range
  is not kept, and a mention range over other text reads as "@Name" (Signal's model). Bold and
  italic that overlap without being the same run can be ambiguous inside a word; then one of them
  may be dropped (the result is checked against the parser and falls back to spoilers and code
  only). Web addresses are written literally; one longer than the tokenizer's 2048 characters is
  cut there and the rest read as markdown. A range that splits an emoji or other grapheme (only
  surrogate pairs are kept whole) renders split across elements, which is harmless.
- **Why**: Plan; security audit; bug report (an edit published a hidden spoiler, broke links and
  pinged the wrong person).
- **Pinned by**: core/domain/markdown.test.ts (all); core/domain/segments.test.ts (all);
  ui/features/chat/lib/toMarkdown.roundtrip.test.ts (all); ui/features/chat/lib/mentionEdits.test.ts (all);
  ui/features/chat/composer/useEditHint.test.tsx (both);
  ui/features/chat/message/MessageEditor.test.tsx :: keeps a picked mention through a delete that is undone while editing;
  ui/features/chat/composer/Composer.test.tsx :: keeps the mention through a delete that is undone, and through cut and paste;
  ui/features/chat/lib/lib.test.ts ::
  keeps each person their own id when two share a label; keeps the person picked last when the earlier same-named pick was deleted; tags a pick inserted before an earlier same-named pick with its own person; keeps one token per occurrence…; prunes the token of the deleted occurrence and keeps the others; core/domain/searchText.test.ts ::
  names the person once; core/services/services.test.ts :: attaches mentions after markdown parsing; honours the draft
  format regardless of the markdown setting; ui/features/chat/composer/Composer.test.tsx :: sends a typed @Name as plain text, and a
  restored draft as it was; keeps the mentions picked from the list with the draft; forgets the picked
  mentions when the draft is emptied; forgets the token of a mention deleted from the text; core/stores/local.test.ts :: keeps the mentions picked for a
  draft, and drops them with it; round-trips a draft with its picked mentions, and ignores malformed
  ones; journeys/test_composer.py :: picked_mention_stays_a_mention_when_the_draft_comes_back,
  typed_name_stays_plain_text_even_when_the_draft_comes_back; core/plugins/plugins.test.ts :: Slash
  Basics keeps the typed text literal with markdown off, and keeps its own styling; journeys/
  test_composer.py :: slash_command_keeps_typed_text_literal_with_markdown_off.

### P16. The wheel stays inside a popover

- **Rule**: A wheel over a popover, picker, suggestion list or menu scrolls that surface's own scroll
  area and nothing behind it, also at the end of its range (like `overscroll-behavior: contain`, which
  WebKit's threaded scrolling bypassed: on a touchpad the chat behind the sticker picker scrolled and
  the picker did not). `useContainedWheel` puts a non-passive `wheel` listener on the surface (the
  `Popover`, `EmojiPickerPopover` and `Menu` primitives, the autocomplete list), which scrolls the
  nearest scrollable element under the pointer itself. Pinch zoom (ctrl) and mostly sideways wheels
  are left alone; mouse-wheel steps jump instead of animating.
- **Why**: User report (installed app, touchpad).
- **Pinned by**: ui/hooks/useContainedWheel.test.tsx (all); journeys/test_composer.py ::
  wheel_over_the_sticker_picker_scrolls_it_not_the_chat (passes on the old code too: the harness's
  synthetic events cannot reproduce the routing bug).
- **Not pinned**: the routing on a real touchpad; modals' own lists (their overlay covers the page).

### P17. A clicked text field has a caret

- **Rule**: A click into a text field leaves a caret in it, so typing goes in. Above 100% zoom (the Zoom
  setting or WebKit's own page zoom), WebKitGTK focuses a textarea or input clicked from elsewhere
  without placing a selection, and keys then insert nothing. `useCaretOnClick` (called by `App`)
  checks on mouseup: a clicked text field with focus and no selection gets its caret at the end of
  its text, where a programmatic focus puts it.
- **Why**: Found by the zoom journeys (T18): at 125% the composer took focus from a click and dropped
  every key.
- **Pinned by**: ui/hooks/useCaretOnClick.test.tsx (all); journeys/test_appearance.py ::
  clicking_the_composer_zoomed_in_places_the_caret.
- **Not pinned**: where in the text a zoomed click puts the caret when the field already had one (the
  click is WebKit's).

---

## N. Notifications and catch-up

### N1. Hold notifications during catch-up

- **Rule**: From each server connect (initial, reconnect, wake) until the queue is empty, no
  notification is shown. Every move into online from any other state (after the first connect) is a
  connect, whether the stream was offline, reconnecting or in error; the first connect starts one
  catch-up, not two. When the backend sends `caughtUp` (builds 21 and later, ordered from 23) the
  hold ends only on `caughtUp` or a 2-minute ceiling (no quiet period), and a `caughtUp` from an
  earlier connection or a timer from before a sleep cannot end a newer hold. Hold starts and ends are
  logged with reason and counts only.
- **Why**: Bug report: a flood of notifications after waking from sleep.
- **Pinned by**: core/services/catchUp.test.ts (all); core/services/NotificationService.test.ts ::
  silences messages processed while notifications are held for a catch-up; stays silent while
  notifications are held for a catch-up, then speaks again; core/services/eventPipeline.test.ts ::
  keeps holding notifications while the queue is still working through the backlog; core/backend/
  signal-cli/SignalCliBackend.test.ts (catchingUp ordering cases, see G1).
  journeys/test_notifications.py :: notifications_wait_for_the_end_of_catch_up (a held catch-up at
  launch and a later one: nothing shown, nothing replayed, the next message shown);
  core/services/catchUp.test.ts :: a brief drop that only reports connecting before coming back holds
  notifications too; the first connect starts one catch-up, not a second one when the stream reports
  online; journeys/test_catch_up.py :: a_brief_drop_starts_a_catch_up_too.
- **Not pinned**: the real wake-from-sleep flood with a live signal-cli backlog; a journey against a
  real signal-cli would pin it.

### N2. The notification hold and the sidebar freeze are one flag pair

- **Rule**: `NotificationService` reads `notificationsHeld` only; `notificationsHeld` is always equal
  to `catchingUp` because one tracker sets both (S2). A catch-up never ends for the sidebar before it
  ends for notifications, or the other way round.
- **Why**: Bug report (S2): two trackers once ended at different times.
- **Pinned by**: core/services/catchUp.test.ts :: with the capability the sidebar and the hold both
  last past the short ceiling, up to the long one; core/services/NotificationService.test.ts :: only
  the notification hold decides, not the sidebar catch-up flag.

### N3. Notification dating

- **Rule**: A replayed envelope is dated by when the server received it (memory only), falling back to
  the time it reached this device (never the sender's clock, which can be wrong); the same for
  reactions and poll activity. What is replayed after a long offline period is kept silent by the
  gates, not by the time: the initial sync parks everything (`live` false) and a reconnect's
  catch-up holds notifications until the daemon says it has caught up, so a message with no server
  time (an envelope the daemon gave none for) never notifies from inside either. A notification waiting for the platform is dropped if the service was
  stopped and started meanwhile. Notifications arriving before the
  notification plugin has loaded wait for it.
- **Why**: Bug: old messages notified after a backlog.
- **Pinned by**: core/services/NotificationService.test.ts :: dates a message by when the server got
  it, not by the sender’s clock; dates a reaction and a poll vote by when the server got it; silences
  initial sync and old envelopes delivered after sync finishes; dates a message that comes with no
  server time by when it arrived here, not by the sender’s clock; core/services/eventPipeline.test.ts
  :: describe "notifications for messages the transport gave no server time" (a long-offline
  catch-up, and the initial sync, stay silent); describe "a stop and start while
  the platform loads"; app/desktopNotifications.test.ts ::
  holds a notification shown before the plugin has loaded and delivers it once it has.

### N4. Who gets notified

- **Rule**: Never for own, system or deleted messages. The master switch and the "nothing" mode apply;
  muted chats and spaces let only mentions and boosts through; mentions-only mode needs a mention in
  groups (DMs still notify). It stays quiet for the conversation you are looking at (focused, visible
  and at the bottom) and notifies for the open chat when the window is hidden. A chat covered by
  Settings (or another full-screen overlay) is not being looked at, as Signal Desktop's settings
  window takes focus off the chat: a message arriving there notifies like any chat you are not
  looking at, is not marked read and sends no read receipt; closing Settings back onto the chat reads
  it as usual (at the bottom, window focused). The photo viewer (the Lightbox primitive, in a message
  or the gallery) is such an overlay: it registers itself with the ui store while open
  (`coverChat`, `useChatCover`), as does the Settings dialog. A chat the user marked unread and has
  open is still the chat being looked at: what arrives there is not announced and stays unread (S8).
  One notion serves notifications, keyword alerts, read on arrival and the list's read tracking
  (`uiSelectors.viewing`, `chatCovered`). Keyword alert toasts follow the same hold as desktop
  notifications: nothing for replayed messages or while the catch-up hold is on (N1).
- **Why**: Signal parity.
- **Pinned by**: core/services/NotificationService.test.ts :: never notifies for own, system or deleted
  messages, or without permission; respects the master switch and the "nothing" mode; stays quiet for
  the conversation you are looking at (focused + visible + at the bottom); notifies for the open
  conversation when the tab is hidden; muted conversations (with expiry) and spaces only let mentions
  and boosts through; mentions-only mode: groups need a mention or boost; DMs still notify;
  journeys/test_notifications.py :: looking_at_a_chat_is_quiet (real window focus events and scroll
  position); core/services/NotificationService.test.ts :: notifies for the open conversation while
  Settings covers it, and is quiet again once it closes; core/stores/ui.test.ts :: does not count a
  chat under Settings as looked at; core/services/readSync.test.ts :: a message in the open chat under
  Settings is not read on arrival, and sends no receipt; ui/features/chat/list/useReadTracking.test.tsx
  :: does not mark read under Settings, and reads once it closes (N4); journeys/test_notifications.py
  :: a_message_in_the_open_chat_behind_settings_is_not_taken_as_seen,
  a_message_in_the_open_chat_behind_the_photo_viewer_is_not_taken_as_seen; core/stores/ui.test.ts ::
  does not count a chat under a registered full-screen overlay as looked at; ui/primitives/
  Lightbox.cover.test.tsx (both); core/services/NotificationService.test.ts :: stays quiet for the open
  chat the user marked unread (it is still the chat being looked at); core/plugins/plugins.test.ts ::
  Keyword Alerts raise no toast for replayed messages or during the catch-up hold.
- **Not pinned**: the desktop notification itself (the journey records what the page asks for).

### N5. Notification content

- **Rule**: Group title and author prefix; an attachment-only message reads "Photo", "Voice message"
  or the file name; previews off hides the text; a message request shows the sender and "Message
  Request", never the text; spoilers are masked. A keyword alert adds its keyword to the body only
  where the text itself would show: with previews off, or for a message request, the body stays
  "New message" / "Message Request" (the alert still fires). A message, reaction or vote from a blocked
  person, or in a blocked group, never notifies (a backstop: signal-cli normally drops them, V4).
- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/NotificationService.test.ts :: notifies for a new message with group
  title and author prefix; summarises attachment-only messages; shows the sender and "Message
  Request", never the text, for an unaccepted direct chat; hides text when previews are off and never
  reveals spoilers; names the sender and the group in the title for an unaccepted group; a keyword
  alert never names the keyword when previews are off or for a message request; never notifies for a
  message from a blocked sender, or in a blocked group.

### N6. Reaction and poll notifications

- **Rule**: Reactions and votes on your messages notify under the message rules, with Signal Desktop's
  wording; the notification is withdrawn when the reaction is removed or replaced; your own votes and
  retractions are silent.
- **Why**: Feature request.
- **Pinned by**: core/services/NotificationService.test.ts :: names the reactor, the emoji and the
  message that was reacted to; withdraws it when the reaction is taken back; withdraws it when the
  reaction is replaced, and announces the new one; stays silent for old news, our own reactions,
  deleted messages and missing permission; names the voter and the question when someone votes on a
  poll of yours; core/services/activity.test.ts :: announces a reaction while the user is away and
  withdraws it when the phone reads it.

### N7. Notifications close when no longer valid

- **Rule**: A notification closes when the chat is read here or on the phone, or the message is
  deleted or expires. A read of an older message leaves a newer message's notification up. There is
  one notification per conversation, replaced by the next.
- **Why**: Feature request.
- **Pinned by**: core/services/NotificationService.test.ts :: closes a message notification once the
  chat is read past it, here or on the phone; leaves a newer message’s notification when an older one
  is read; closes the notification of a message that was deleted or expired; replaces the previous
  notification of a conversation; platform/tauri/notifications.test.ts (all seven); src-tauri/src/
  notifications.rs (unit tests).

### N8. Clicking a notification does nothing on the desktop

- **Rule**: On the desktop (Tauri) a notification only informs: clicking it does not open the
  conversation. The conversation is a click away in the app.
- **Why**: A click-to-open implementation was added and reverted as not requested; the desktop
  adapter's own documentation says clicks are unsupported.
- **Pinned by**: platform/tauri/notifications.test.ts :: only informs: the click handler is never
  called or passed on (N8).
- **Not pinned**: a click on a real desktop notification. The service's `onClick` hook, which the
  in-browser `Notification` adapter wires (`n.onclick`), is pinned by core/services/
  NotificationService.test.ts :: clicking focuses the window and opens the conversation in its
  space; it is a different layer and does not conflict with this rule (see Conflicts checked).

### N9. Notification permission UI

- **Rule**: Settings > Notifications uses desktop wording, follows the permission live (and re-checks
  on window focus), and names a missing notification service only when the platform call failed.
- **Why**: Bug report.
- **Pinned by**: ui/features/settings/pages/NotificationsPage.test.tsx (all eight).

### N10. Startup steps run after every connect

- **Rule**: Notifications, plugins, outbox restore and history import run after every successful
  connect, each isolated, so a failing step does not stop the others; Retry actually reconnects; the
  startup hold is sized once signal-cli's version is known.
- **Why**: Bug: Retry returned the cached success and skipped the steps.
- **Pinned by**: app/createSnowdrop.test.ts :: runs every post-connect step when a Retry succeeds after
  a failed first connect; does not skip the other steps when one of them fails; core/services/
  PostConnect.test.ts (all); core/services/catchUp.test.ts :: is strict, with the long ceiling, on a
  build that orders catchingUp, though the version is only known after connecting.

### N11. Unread count to tray and title is debounced

- **Rule**: The unread count sent to the tray and window title is debounced and sent only on change.
- **Why**: Performance.
- **Pinned by**: app/unreadSync.test.ts (all four).

---

## D. Media, attachments, gallery, avatars

### D1. Expired attachments ask the phone only on click

- **Rule**: An expired or missing attachment (chat, gallery) shows "Not on this device" with "Get from
  phone". Only the click asks the phone: at most three requests outstanding, about a 2-minute wait;
  Retry asks again. Forwarding still asks (a user action).
- **Why**: Bug report: opening the gallery sent a burst of backfill requests and phone notifications.
- **Pinned by**: ui/features/chat/message/Attachments.test.tsx :: a photo shows "Get from phone", asks
  nothing until clicked, then asks once and waits; a file card offers the same action and also asks
  nothing on render; ui/features/chat/message/useAttachmentUrl.test.tsx :: requests nothing on render,
  and exactly once per click; holds back clicks beyond the concurrency limit until an answer frees a
  place; times out ~2 minutes after asking, with no answer at all; leaves the spinner at once and
  Retry asks the phone again; backfillGate.test.ts; ui/features/chat/gallery/GalleryPanel.test.tsx ::
  shows a compact state, asks nothing on mount, and only the viewer button asks.

### D2. Failed downloads can be retried

- **Rule**: Retry bypasses the cached result and is shown only where it can help. A media load error
  re-resolves once, then shows Retry; audio Retry brings the voice player back.
- **A dead local URL**: an attachment whose own `blob:` URL fails to load (one stored by an older
  version) is set aside and asked for the normal way, once; with nothing to give, it ends in the usual
  error with Retry.
- **Why**: Bug: dead blob URLs were shown as ready.
- **Pinned by**: ui/features/chat/message/useAttachmentUrl.local.test.tsx :: a stale blob: URL on an
  attachment (all three); ui/features/chat/message/Attachments.test.tsx :: an <img> onError re-asks the backend,
  and shows Retry once that re-ask also fails; brings the voice player back when Retry succeeds after
  a failed download; ui/features/chat/message/useAttachmentUrl.test.tsx :: retry() re-resolves through
  the backend rather than any cached value; ui/features/chat/lib/lib.test.ts :: shows no Retry for
  permanent failures; offers Retry for failures another attempt could plausibly fix.

### D3. Full-quality sent images

- **Rule**: Sent images keep their original in the encrypted local store; the viewer shows it and
  forwarding sends it. In-chat previews are sized for screen pixel density. "Free up space" in
  Settings > Data & storage removes originals older than 30 or 90 days, a year, or all, after a
  confirm that says how much; nothing happens automatically.
- **Files with no copy elsewhere**: signal-cli has no id to give your own sent file back by, so any sent
  file the transport returns with no URL of its own (a voice note, a video, a file, an image the webview
  cannot decode) is kept in the same store, and shows and plays from it after a restart (the waveform
  too). An animated GIF has no still preview: it shows from its kept original, animated, as a received
  one does. "Free up space" counts and removes photos only; the only copy of a voice note, video or file
  is never offered for removal. These copies cost their file size on disk, with no cap beyond the
  per-file limit.
- **Why**: User request.
- **Pinned by**: core/services/localAttachments.test.ts (keepOriginals); core/services/
  sendLocalMedia.test.ts :: keeps the bytes of a sent voice note and file; core/persistence/
  MessageRepository.localUrls.test.ts :: keeps the only copy of a sent voice note; ui/features/chat/
  message/useAttachmentUrl.local.test.tsx :: a sent file that the transport cannot give back;
  core/backend/signal-cli/params.test.ts :: gives an animated GIF no still preview;
  ui/features/chat/message/useViewerAttachment.test.tsx (all); core/backend/
  thumbnail.test.ts; ui/features/settings/pages/SentPhotosRows.test.tsx (all); ui/features/forward/
  media.test.ts :: sends the original when it is kept.

### D4. Voice note playback

- **Rule**: Received voice notes get a player (locally computed waveform, scrub, speeds, unplayed dot,
  autoplay of the next note). Playback continues when scrolled away or switching chats, with a mini
  player under the chat header; it stops on delete, expiry, sign-out and lock. Unnamed audio counts as
  a voice note (older Android). The position slider's keys (arrows, Page Up/Down, Home/End) only
  seek, as a browser's audio controls do: a playing note plays on from the new position, a paused or
  unplayed one stays so (an unplayed note is not marked played) and plays from there when Play is
  pressed. Pressing or dragging the bars still starts it, as in Signal Desktop. Closing the mini
  player with focus in it hands focus on (M15).
- **Why**: Signal Desktop parity; user request.
- **Pinned by**: ui/features/chat/voice/VoicePlayer.test.tsx :: the slider keys only move the
  position, the note stays unplayed; plays from where the keys put an unstarted note; seeks a paused
  note with the keys without resuming it; ui/features/chat/voice/voicePlayback.test.ts, VoicePlayer, MiniPlayer,
  playbackGuard.test.tsx, nextVoice and voiceTrack tests (all); ui/features/chat/ConversationArea.test.tsx
  :: leaves the playing voice note alone when the conversation closes; ui/features/chat/message/
  Attachments.test.tsx :: treats audio with no file name as a voice note (older Android clients);
  core/domain/voiceNote.test.ts.

### D5. Gallery

- **Rule**: Media, Audio, Links and Files tabs, grouped by Today, Yesterday, This Week and This Month,
  then by month (midnight belongs to the later day). It opens from the header, the details popover or
  the palette, beside the chat (a drawer when narrow), exclusive with search; updates live while open;
  "go to message"; thumbnails load only near the viewport; no file is fetched until Download; a note
  shows while history is still importing.
- **Why**: Signal Desktop parity; user request.
- **Pinned by**: ui/features/chat/gallery/GalleryPanel.test.tsx (all); ui/features/chat/gallery/
  galleryLive.test.ts (all); core/domain/gallery.test.ts (all).

### D6. Avatars

- **Rule**: Real contact, group and own avatars; a contact photo is preferred over a profile photo.
  They load lazily for what is on screen (one shared observer), at most three calls at a time,
  deduplicated, cached in memory only and invalidated when a profile or group changes. A stranger's
  photo is not fetched until the request is accepted ("View photo" reveals it); initials are the
  fallback; transparent avatars flatten onto white; your own and group photos survive a restart.
- **Why**: Feature request; Signal Desktop parity.
- **Pinned by**: ui/hooks/useAvatarSrc.test.tsx (all); core/backend/signal-cli/avatars.test.ts (all);
  core/backend/signal-cli/SignalCliBackend.avatars.test.ts (all); ui/features/conversation/
  PersonAvatar.test.tsx (all); ui/lib/avatarImage.test.ts :: flattens transparency onto white before
  drawing, so it does not turn black as a JPEG.

### D7. Message request media gate

- **Rule**: Until a request is accepted, others' media, stickers, avatar photos and link-preview images
  wait behind a Download action and links are inert. Your own media and accepted chats are never held;
  accepting resolves everything at once.
- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/message/messageRequestMedia.test.tsx (all twelve).

### D8. Attachment cache

- **Rule**: Object URLs are evicted past 64 MB or 200 entries but never while a mounted component
  retains one; an unmounted tile aborts its download. A reconnect does not revoke a URL a mounted
  component still holds: it leaves the cache and is revoked when its holders release it. A second
  download of the same file (a forced refresh) revokes the URL it replaces. Data from signal-cli that
  is not valid base64 is an `invalid-response` error, never a raw exception. The object URL a tile makes
  from a kept sent copy is revoked when the tile goes away.
- **Why**: Memory; a leaked blob URL, and a picture that vanished under a reader on reconnect.
- **Pinned by**: core/backend/signal-cli/params.test.ts :: evicts least-recently-used entries over the
  byte budget, skipping ones still in use; still evicts by entry count under the byte budget; a single
  file larger than the whole budget is kept while retained, and evicted on release; ui/features/chat/
  message/useAttachmentUrl.local.test.tsx :: opens from the copy kept on this device; ui/features/chat/
  message/useAttachmentUrl.test.tsx :: retains on mount and releases on unmount, once each,
  regardless of retries; aborts the download when the tile unmounts; params.test.ts :: ships with a
  200-entry and a 64 MB budget (D8) (the exported shipped defaults are 200 and 64 MB; a resolver with
  no budget options evicts the oldest on the 201st entry; at a small injected byte budget exactly the
  budget stays and one byte more evicts); params.test.ts :: AttachmentResolver:
  overlapping downloads, clear() and bad data (all three).

### D9. Link preview fetching (Rust)

- **Rule**: https only; every resolved address and every redirect is checked against private,
  loopback, link-local, mapped, NAT64, 6to4 and Teredo ranges. Only `HTTPS_PROXY` / `https_proxy` is
  honoured (no local DNS with a proxy; the proxy refuses private targets; an unusable proxy fails
  rather than going direct). One deadline covers the whole redirect chain; size caps; at most four at
  once; the page's declared charset is decoded (BOM, Content-Type, meta in the first 1024 bytes, else
  UTF-8); Signal's preview User-Agent.
- **Why**: Security audit; Signal parity.
- **Pinned by**: src-tauri/src/link_preview.rs :: decodes_the_page_in_its_declared_charset;
  a_configured_proxy_is_never_asked_for_local_or_private_targets; the_deadline_covers_the_whole_
  redirect_chain; an_unusable_proxy_value_fails_instead_of_going_direct (and the other unit tests in
  that file).
- **Not pinned**: at most four fetches at once; a Rust test with a gated fake fetcher would pin it.

### D10. No link-preview fetch in the browser build

- **Rule**: The browser build never fetches link previews, and the setting is hidden where the backend
  has no `link_preview_fetch`.
- **Why**: Design: fetching needs the desktop shell's guarded network access.
- **Pinned by**: ui/features/settings/pages/BehaviourPage.test.tsx :: is not offered when the backend
  has no link_preview_fetch (the browser build).

### D11. A voice note's waveform is never decoded blind

- **Rule**: A voice note's length is read from the file's header before anything is decoded. A note
  is decoded for its waveform only when the header says it is at most 15 minutes and the file is at
  most 14.4 MB (15 minutes at 128 kbit/s, the highest rate a voice note plausibly has; Signal's own are
  about a quarter of that). A longer note, a bigger file, or one whose header gives no length within 3
  seconds gets flat bars; it still plays.
- **Why**: Security audit: a 1 MB file unpacked to 200 MB of samples, and a 12 MB one to about 2 GB.
- **Pinned by**: ui/features/chat/voice/waveformCache.test.ts (all).
- **Not pinned**: a header that lies about its length is still decoded (the file size limit bounds
  it); a real-WebKit journey with such a file would pin what the player does with it.

---

## T. Settings, themes, appearance, safe mode

### T1. Safe mode

- **Rule**: `snowdrop --safe` starts the desktop app without imported themes and Custom CSS and with
  no plugin running (a second launch with `--safe` reloads the running window in safe mode); the
  browser build uses `?safe=1`. No plugin starts in safe mode, built-in on-by-default and required
  ones included, so nothing a plugin registers is present. The stored on/off choices are not changed
  by safe mode: the Plugins switches still record a choice (to turn off the culprit) but start
  nothing, and a normal start runs exactly the stored set. Settings › Plugins shows a safe-mode
  notice and "Off in safe mode" on enabled cards. Safe mode lasts until Snowdrop is opened normally
  again (a reload keeps it). Holding Shift never triggers it.
- **Why**: User request (a broken theme could not be escaped; a broken plugin that breaks start-up
  or swallows keys must be escapable too); bug (window-manager shortcuts triggered the Shift trap).
- **Pinned by**: src-tauri/src/lib.rs :: safe_mode_only_with_the_exact_flag;
  safe_mode_url_replaces_the_query_and_keeps_the_page; ui/features/settings/rows/
  SafeModeHint.test.tsx (both); app/installBootHelpers.test.ts :: shows the safe-mode toast when
  started in safe mode; never reloads into safe mode from the keyboard or pointer;
  core/plugins/plugins.test.ts :: PluginRuntime safe mode (all three);
  ui/features/settings/plugins/plugins.test.tsx :: Plugins page in safe mode.
- **Not pinned**: the second launch reloading the running window and a reload keeping safe mode; a
  desktop end-to-end test would pin them.

### T2. Theme import trial

- **Rule**: An imported theme, tokens only or with CSS, goes on probation and stays only on Keep; the countdown (10 s) reverts it
  with no click, and leaving the Themes page mid-trial reverts it and puts back the theme an import
  replaced. A revert puts back the previous theme only while the trial's theme is still the active one:
  a theme the user picked meanwhile stays (the unkept import is removed all the same). Importing again
  while a trial runs (the same file, or another) ends that trial first, so the new trial goes back to
  the theme from before the first import and to the theme it replaced, never to the first import, and
  nothing is kept without Keep.
- **Why**: Bug reports.
- **Pinned by**: ui/features/settings/themes/ThemesPage.test.tsx (all seven, the token-only one included); journeys/test_appearance.py
  :: a_theme_picked_during_an_import_trial_stays_when_leaving_the_page,
  reimporting_a_theme_during_its_trial_does_not_keep_it.

### T3. Theme and CSS sanitising

- **Rule**: `@import` is removed whatever it imports (a `data:` sheet included: the imported sheet is
  never sanitised), and so are `url()`, `image-set()` (also `-webkit-`), `src()`, `image()`,
  `cross-fade()` and `element()` unless every target is inline `data:`/`blob:`; any string or `url()`
  inside one of those functions is a target, and a `var()` there counts as remote. The CSS is
  tokenised once and that one token stream both splits it into statements and judges them, so a `/*`
  inside a string hides nothing. Themes and Custom CSS make no remote fetches; unknown tokens are
  rejected; accent text moves to 4.5:1 contrast. Stored CSS is sanitised again at load (R11).
- **Why**: Security design.
- **Pinned by**: core/themes/sanitize.test.ts (all); core/themes/custom.test.ts (all);
  test/themeExport.test.ts; test/contrast.test.ts (all); test/tokens-sync.test.ts;
  test/styleHooks.test.ts.

### T4. Theme style tags stay put

- **Rule**: Theme style tags are not detached and re-added on every apply.
- **Why**: Bug: a WebKitGTK repaint problem left the chat on the old theme.
- **Pinned by**: core/themes/themes.test.ts :: does not reposition its style tags when nothing has
  displaced them.
  journeys/test_appearance.py :: theme_switch_keeps_style_tags_and_repaints (no tag moves on a
  switch with nothing displaced; the painted pixel follows each theme).
- **Not pinned**: the rare WebKitGTK stale paint itself, which never reproduced on demand.

### T5. TUI layout

- **Rule**: Settings > Appearance > Layout > TUI boxes every region with a titled border (the member, search and media sheets of a narrow window too: inset from the window's edge, title whole), monospace,
  square corners, one message per line in aligned columns, and a status line (conversation, unread,
  connection, Vim mode). Jump-to-latest and new-messages are small corner chips; unread counts read
  `[3]`; the standard shell is unaffected; boot paints the mirrored shell with no flash.
- **Why**: User request, then many alignment bug reports.
- **Pinned by**: core/themes/themes.test.ts :: sets data-shell="tui" only for the TUI shell;
  app/bootAppearance.test.ts (all three); ui/features/shell/StatusLine.test.tsx (all three); core/
  stores/settings.test.ts :: defaults the TUI shell to standard; core/plugins/api.p6.test.ts ::
  registers and tears down a status-line item.
  journeys/test_appearance.py :: tui_regions_are_boxed_and_titled, tui_messages_sit_in_aligned_columns,
  tui_jump_chip_sits_in_the_corner, tui_side_sheets_are_inset_panes_with_whole_titles.
- **Not pinned**: the boot paint with no flash (it happens before the runner can look).

### T6. Font size

- **Rule**: `appearance.fontSize` runs from 12 to 20 px (default 15), sets message text and scales the
  interface; the old `fontScale` setting migrates; zoom stays a percentage; the TUI has its own smaller
  sizes (message text 13 px) scaled by the same setting.
- **Why**: User request.
- **Pinned by**: core/stores/settings.test.ts :: parses fontSize, clamping to 12-20 and rounding to a
  whole pixel; migrates v4 settings to v5.
- **Not pinned**: the TUI's own sizes (CSS).

### T7. Focus-composer-on-open is off by default

- **Rule**: "Focus the message box when opening a conversation" is off by default; opening focuses the
  message list's current row (or keeps the sidebar row).
- **Why**: User request.
- **Pinned by**: core/stores/settings.test.ts :: defaults focusComposerOnOpen to off; test/
  shell.test.tsx :: highlights matches, opens with Enter and focuses the message list; focuses the
  composer instead when "Focus the message box…" is on.

### T8. Settings search finds every row

- **Rule**: Every settings row has an index entry, there are no stale entries, and every section
  rendered by id has one.
- **Why**: Bug report.
- **Pinned by**: ui/features/settings/pagesIndex.test.ts (all); ui/features/settings/search.test.ts.

### T9. Phone-following settings show their effective value

- **Rule**: Settings that follow the phone show the effective value and whether they follow the phone;
  changes write back to the phone, not to the local setting.
- **Why**: One source of truth for the privacy settings (V1).
- **Pinned by**: ui/features/settings/pages/PrivacyPage.test.tsx (phone-value cases); ui/features/
  settings/pages/BehaviourPage.test.tsx :: shows the phone’s value and writes a change back to it, not
  to the local setting.

### T10. Close to tray

- **Rule**: Closing the window keeps Snowdrop in the tray when "Close to tray" is on (the default) and
  a tray exists; the setting is shown only when a tray exists. Quit in the tray menu runs the normal
  close handshake.
- **Why**: User request.
- **Pinned by**: core/stores/settings.test.ts :: defaults closeToTray to on; ui/features/settings/
  pages/BehaviourPage.test.tsx (tray cases); src-tauri/src/tray.rs ::
  close_decision_hides_only_with_a_tray_and_the_setting_both_on.
- **Not pinned**: the Rust-side default is off until the frontend mirrors the setting (see Conflicts
  checked); a test of the first-close path before `createSnowdrop` mirrors it would pin the decision.

### T11. Start in tray

- **Rule**: `--start-in-tray` creates the window hidden only if a tray exists; a relaunch without the
  flag shows it; a relaunch with it does nothing.
- **Why**: Signal Desktop parity.
- **Pinned by**: src-tauri/src/tray.rs :: starts_hidden_only_with_the_flag_and_a_tray.
- **Not pinned**: the relaunch behaviour; a desktop end-to-end test would pin it.

### T12. Tray badge

- **Rule**: The unread total (muted excluded) shows as a red badge with a digit, "9+" from ten; the
  taskbar badge and "Snowdrop (3)" window title follow where supported; every tray command is
  registered.
- **Why**: User request; bug: the commands were defined but not registered.
- **Pinned by**: src-tauri/src/tray.rs (badge label and render tests); src-tauri/src/commands.rs ::
  registers_every_command_the_ui_invokes.

### T13. Plugins

- **Rule**: A plugin's crash is contained per plugin (failure chip, retry); a failing plugin never
  stops others or the app. Vim mode, Clear URLs, Silent Typing, Keyword Alerts and Slash Basics are
  built in; Silent Typing migrates to `sendTypingIndicators`. A typing guard, notification booster
  or send transform that keeps throwing is reported once (log and the plugin's card), not on every
  call, until Retry or the plugin is switched off and on. Reset to defaults in a plugin's settings
  resets the settings the form shows and keeps the plugin's hidden state; the button is off when
  only hidden state is stored. Send transforms run on a message edit's text as on a new message's
  (Clear URLs cleans a link added in an edit); Slash Basics is not a transform (its commands are
  composer-only, so `/shrug` in an edit stays literal text). Clear URLs removes only the tracking
  `key=value` pairs (and a `?` left empty) and leaves URLs inside code spans and fenced blocks as
  typed. The plugins' decorations in the message list (note badge, keyword chip) are not tab stops;
  their text is in the message row for screen readers. No permission model for plugins (only
  built-ins exist); `si` stays in the Clear URLs list. A plugin's `start` or `stop` that has not
  settled after 3 s marks the plugin failed ("didn't start/stop in time") and tears its
  registrations down, so it can never block quitting; it can still be switched off. Once the
  runtime is stopped (the app is being disposed) nothing starts again and settings changes are no
  longer followed; a start re-checks safe mode, the stopped runtime and the plugin's switch after it
  waited for a hung hook, so a stop, a disable or a shutdown that came meanwhile wins; a retry never starts a plugin that was switched off meanwhile, and never beside a start or stop that
  timed out and is still running (it waits for that hook for at most one more bound; if it is still pending the plugin stays failed, its
  card saying the previous start or stop has not finished yet). The same holds for every way a
  plugin starts (switching it off and on, Retry, a reload): all the hooks that timed out are
  tracked, not only the latest; an error reported
  after a plugin stopped is ignored. A plugin whose `stop` hangs shows as failed while it is
  disabled (until it is switched on or off again): the card reports what happened, and it can still
  be switched off. `ctx.stores` is read-only by type only: plugins are trusted, compiled-in code (no
  permission model, like Vencord), so nothing stops one reaching a store's actions at runtime. A
  command's `enabled()` that throws counts as disabled and is reported once against the plugin, from
  `execute`, the key dispatcher and the palette. A send transform that has not settled after the same
  3 s is skipped and reported once, like one that throws: the message is sent without it. Every
  registry rejects a second entry with an id the same plugin already used there (like commands and
  slash commands), which fails that plugin's `start` ("… is already registered"). A plugin keybind
  that a core command already holds still loses, and is reported once per start in the plugin's card
  (each collision in the log). A command id that is also an Object.prototype member ("toString",
  "**proto**") is an ordinary id: keybind overrides are looked up by own property.
- **Why**: Plan (plugin platform); bug reports.
- **Pinned by**: core/plugins/runtime.lifecycle.test.ts (all, including: does not start a plugin that was stopped while its start waited on a hung hook; starts no second instance beside a pending start when the plugin is switched off and on; ... beside a pending stop when the plugin is switched back on); core/commands/commands.test.ts :: treats ids named like Object.prototype members as ordinary ids; core/plugins/plugins.test.ts; core/plugins/api.p6.test.ts :: reports a typing guard,
  booster or transform that keeps throwing once, until Retry, rejects a duplicate id within one
  plugin in every registry, reports a plugin keybind that collides with a core one;
  core/plugins/plugins.test.ts :: skips a transform that never settles; core/commands/commands.test.ts ::
  treats an enabled() that throws as disabled, skips a command whose enabled() throws; ui/features/settings/
  plugins/*.test.tsx (Reset to defaults); core/stores/settings.test.ts :: resets a plugin to its
  defaults but keeps the keys it is told to; core/stores/settings.p4.test.ts; core/services/
  services.test.ts :: runs the draft pipeline on an edit too; core/plugins/plugins.test.ts :: Clear
  URLs touches only the tracking parameters, and not URLs in code; ui/plugins/badges.test.tsx;
  journeys/test_keyboard.py :: clear_urls_also_cleans_a_link_added_in_an_edit.

### T13a. Keyword Alerts matching

- **Rule**: A keyword matches case-insensitively as a whole word, except that a keyword written in a
  script without spaces between words (Han, Hiragana, Katakana, Thai, Lao, Khmer, Myanmar) matches
  as a substring (Hangul uses spaces and stays whole-word). The keyword setting holds at most 1000
  characters. Each keyword's RegExp is built once, not per message per render. The highlight in the
  message body uses the same matching.
- **Why**: Bug found by review (no word boundaries in those scripts, a RegExp per message).
- **Pinned by**: core/plugins/plugins.test.ts :: Keyword Alerts matches whole words and toasts; Keyword
  Alerts caps the keyword setting and compiles each keyword once.

### T14. Render errors are contained to the area

- **Rule**: A render error in the sidebar, chat, members, a dialog or a settings page shows "Something
  went wrong showing …" with Try again in that area; chat and members reset when another conversation
  opens. The root boundary is the last resort, with Reload and Copy details.
- **Why**: User request after a whole-window crash.
- **Pinned by**: ui/lib/AreaErrorBoundary.test.tsx (all nine); ui/features/shell/
  AppShell.areas.test.tsx; ui/features/shell/ModalHost.areas.test.tsx; ui/features/settings/
  SettingsOverlay.areas.test.tsx; app/AppErrorBoundary.test.tsx (all six); ui/features/chat/
  ChatColumn.areas.test.tsx (the chat header, with a reset on the next conversation, the mini player
  and the connection banner each have their own area).

### T15. The link screen works with a frozen `Object.prototype`

- **Rule**: The device-link screen draws its QR code with `uqr`, which works with a frozen prototype
  (`qrcode` threw there).
- **Why**: User bug: a blank window in the production build.
- **Pinned by**: ui/primitives/QrCode.frozen.test.ts :: imports and encodes a realistic link URI
  without throwing (child Node process with a frozen prototype). Journeys also run the production
  build with a frozen prototype.

### T16. Diagnostics

- **Rule**: Settings > Data & storage > Diagnostics has a verbose-logging switch, copy recent log and
  open log folder (desktop only). Logs never contain message text, names, numbers or keys. The stall
  detector logs "UI stalled <ms>" past 500 ms using a timer heartbeat, not a rAF loop (which kept idle
  CPU near 25%).
- **Why**: User request; a performance bug.
- **Pinned by**: ui/features/settings/pages/DataPage.test.tsx (diagnostics cases); app/perf.test.ts
  (all five); src-tauri/src/redact.rs (unit tests).
- **Not pinned**: the idle-CPU rule itself; a journey measuring idle CPU would pin it.

### T17. Onboarding copy

- **Rule**: The desktop app links as "Snowdrop" (not "Snowdrop (Safari on Linux)") and says "window"
  not "tab". Signing in to a Signal account is the primary choice; the demo is a small secondary link
  with a persistent demo banner. The Connect form's daemon check belongs to the address it checked
  and to the form it was started in: going Back or editing the address abandons it (the request is
  aborted, "Checking…" goes) and a late answer connects nothing.
- **Why**: User request; explorer finding (Back while checking still connected).
- **Pinned by**: ui/features/onboarding/ConnectForm.test.tsx :: ignores a daemon answer for an address
  that was edited while it was checked, ignores a daemon answer that arrives after the form is gone;
  journeys/test_onboarding.py :: back_while_checking_the_daemon_does_not_connect;
  ui/features/onboarding/linkFlow.test.ts :: is plain "Snowdrop" in the desktop app,
  whatever the user agent says; ui/features/onboarding/LinkDevice.test.tsx (tab and window cases);
  ui/features/onboarding/Welcome.test.tsx (both); ui/features/shell/DemoBanner.test.tsx (all three).

### T18. The page fills the window at any zoom

- **Rule**: Zoom (0.8 to 1.5) is a CSS `zoom` on `html`. The page is exactly the window at every zoom:
  no page scroll, the composer at the window's bottom edge. Nothing sizes the page or a surface with
  `vw`, `vh` or `dvh` (window px, which the zoom scales again; `body { min-height: 100dvh }` made the
  page 1.25 windows tall at 125%): the stylesheets use `calc(N * var(--snowdrop-vh))` and
  `--snowdrop-vw` (a window percent in layout px). Radix (and the autocomplete list) place a surface
  with a translate in window px, so the placement wrapper is un-zoomed and the surface inside it
  zoomed back (`[data-radix-popper-content-wrapper]` in `styles/global.css`); Radix's available height
  is divided by the zoom where used. Popovers and menus land next to their triggers at any zoom.
- **Why**: User report (at 125% in an 800 px window the composer was below the fold).
- **Pinned by**: journeys/test_appearance.py :: zoomed_in_page_fills_the_window,
  zoomed_out_page_fills_the_window, zoomed_page_fills_a_narrow_window,
  tui_zoomed_in_page_fills_the_window, tui_zoomed_out_page_fills_the_window,
  popovers_land_next_to_their_triggers_zoomed_in, popovers_land_next_to_their_triggers_zoomed_out
  (the zoomed-out ones pass on the old code too); ui/features/members/MemberList.test.tsx (the sheet's
  height uses the token); journeys/test_appearance.py ::
  modals_toasts_and_drawers_stay_inside_the_window_zoomed_in (the shortcuts dialog, a toast and the
  navigation drawer at 150%), top_placed_dialog_stays_inside_the_window_zoomed_in (a dialog placed 14%
  down the window is capped to the height left below that offset).
- **Not pinned**: other zooms than 150% for modals, drawers and toasts (CSS only).

### T19. Custom CSS: trial and size limit

- **Rule**: Custom CSS edits preview live (a moment after typing stops) but are on probation, as a
  theme import is (T2): a "Keep these styles?" bar with Keep and Revert and a 10 s countdown that each
  change restarts. Without Keep the CSS goes back to the last kept CSS (what the page opened with, or
  what Keep last saved) with no click, so CSS that hides the bar cannot stick; Revert does it at
  once, and leaving the page or closing Settings mid-trial reverts too. Empty CSS and a return to the
  kept CSS need no trial (Reset clears for good). The bar and countdown are the theme trial's
  (`themes/probation.tsx`). The bar sits in a shadow root (closed in the real app) on a host whose
  inline style pins position, offsets, z-index (the maximum), display, visibility, opacity,
  transform, filter, clip-path, pointer-events, font size, colour and content-visibility, all
  `!important` after `all: initial`, so the CSS on trial can't hide, move or relabel it; inside, the
  bar has its own styles in plain system colours (not the app's tokens, which that CSS can redefine).
  Accepted residual: another element of the page can still be drawn over the host (an overlay with a
  z-index as high placed later in the page); the countdown reverting by itself is the backstop. The text is capped at 100 kB, the size a theme's CSS has: a paste past
  it is refused whole, with a message, and the CSS stays as it was. The editor's line numbers are one
  text node, so a large paste does not build a span per line.
- **Why**: User request (a safety net like the theme trial); a huge paste froze the page.
- **Pinned by**: ui/features/settings/themes/CustomCssPage.test.tsx (all seven);
  ui/features/settings/themes/probation.test.tsx (the host's inline style and shadow root);
  ui/primitives/CodeEditor.test.tsx (both); journeys/test_appearance.py ::
  custom_css_edits_stay_only_on_keep, custom_css_on_trial_cannot_relabel_the_keep_bar.
- **Plugin settings numbers** are typed freely and clamped when the field is left or Enter is pressed,
  not on every keystroke. Pinned by ui/features/settings/plugins/plugins.test.tsx :: lets the value be
  typed freely and clamps it when the field is left.
- **Not pinned**: the countdown in the real app (the unit test uses fake timers).

### T20. Settings apply as made; explicit commit only with a reason

- **Rule**: A Settings change takes effect as it is made. A page commits explicitly only when the
  change goes to Signal's servers or other devices, or restarts or reconnects the backend, or a
  half-typed value would be harmful. Those pages share one rule and one look: while a page has
  unsaved changes, a bar at the bottom of the page (`rows/UnsavedBar.tsx`, region "Unsaved changes")
  says so and holds Discard changes and the page's commit button; with nothing to save the bar is
  not there. Unsaved edits are kept outside the page (`settings/drafts.ts`): leaving the page,
  searching, or closing Settings never loses them, and they stay until saved or discarded (nothing
  asks on Esc; the bar is back when the page is opened again). Inventory of every Save or Apply in
  Settings:

  | Where                                                                                                                    | Button                            | Reason to commit                                                               | Done                                            |
  | ------------------------------------------------------------------------------------------------------------------------ | --------------------------------- | ------------------------------------------------------------------------------ | ----------------------------------------------- |
  | Profile (name, about, photo)                                                                                             | Save, Discard changes             | Goes to Signal and the phone; a half-typed name is a profile change others see | kept; moved into the shared bar, drafts kept    |
  | Connection (source, daemon, signal-cli)                                                                                  | Apply and reload, Discard changes | Reconnects and reloads the whole app; may clear cached history                 | kept; shared bar, now with Discard, drafts kept |
  | Encryption, Add or Change passphrase (dialog)                                                                            | Save                              | A secret that locks the data; needs the confirm field, one deliberate commit   | kept (a dialog, not a page)                     |
  | Export history (dialog)                                                                                                  | Export                            | An action, not a setting                                                       | kept                                            |
  | Custom CSS                                                                                                               | none (Keep or Revert after 10 s)  | Live and debounced already (T19)                                               | unchanged                                       |
  | Plugin settings (numbers)                                                                                                | none                              | Clamped on leaving the field or Enter (T13)                                    | unchanged                                       |
  | Every other page (Appearance, Notifications, Privacy, Behaviour, Accessibility, Keybinds, Themes, Custom emoji, Plugins) | none                              | Live                                                                           | unchanged                                       |

  No page had a Save without a reason, so none was converted.

- **Why**: User request (2026-12-15): Settings mixed Save pages and live pages, and Profile and
  Connection each did their own thing.
- **Pinned by**: ui/features/settings/drafts.test.tsx (both); ui/features/settings/pages/
  ProfilePage.test.tsx :: keeps unsaved edits when the page is left and opened again, until Discard;
  ui/features/settings/pages/ConnectionPage.test.tsx :: keeps an unapplied choice when the page is
  left and opened again, and Discard puts it back.

### T21. Confirmations

- **Rule**: A confirmation is for the sensitive: deleting data or messages, wiping or resetting many
  things at once, leaving a group, signing out, blocking or unblocking, and what reaches other
  people. Not for a single local reversible change, a toggle, or anything with an Undo toast. All
  confirmations use `ConfirmDialog` (R7) or the Modal equivalent, danger ones focus Cancel. Audit
  (2026-12-15):

  | Action                                                              | Where                                        | Reversible                            | Confirms                   | Verdict           |
  | ------------------------------------------------------------------- | -------------------------------------------- | ------------------------------------- | -------------------------- | ----------------- |
  | Delete message (for me, for everyone)                               | message menu, bar, key                       | no                                    | yes (Ctrl+Shift skips, M3) | ok                |
  | Pin or unpin a message                                              | message menu                                 | yes, but visible to others            | yes (M-pin)                | ok                |
  | Delete failed (unsent) message                                      | failed-message note                          | no                                    | no                         | no confirm (user) |
  | End poll                                                            | message                                      | no                                    | yes                        | ok                |
  | Delete a message request chat                                       | request bar                                  | no                                    | yes                        | ok                |
  | Block, unblock                                                      | menus, Settings > Privacy                    | yes, reaches the other person         | yes                        | ok, pinned        |
  | Leave group                                                         | group menu                                   | no                                    | yes                        | ok                |
  | Remove member, remove admin, revoke invite                          | member menu                                  | partly, reaches others                | yes                        | ok                |
  | Reset group link                                                    | group link dialog                            | no                                    | yes                        | ok                |
  | Delete space                                                        | rail menu                                    | partly (chats return to Home)         | yes                        | ok                |
  | Delete category                                                     | sidebar header menu                          | no (chats move to the first category) | no                         | no confirm (user) |
  | Delete imported theme                                               | Themes                                       | yes                                   | Undo toast                 | ok                |
  | Clear history                                                       | Settings > Data                              | no                                    | yes                        | ok                |
  | Reset all settings                                                  | Settings > Data                              | no                                    | yes                        | ok                |
  | Free up sent photos                                                 | Settings > Data                              | no                                    | yes                        | ok                |
  | Erase all local data                                                | Settings > Privacy                           | no                                    | yes                        | ok                |
  | Remove recovery key, remove passphrase                              | Settings > Privacy                           | partly                                | yes                        | ok                |
  | Sign out, leave the demo                                            | Settings > Connection                        | no                                    | yes                        | ok                |
  | Apply a connection change                                           | Settings > Connection                        | yes                                   | yes (reload dialog)        | ok                |
  | Remove a custom emoji                                               | Settings > Custom emoji, composer "My emoji" | no, no Undo                           | **added** (user decision)  | ok                |
  | Keybinds Reset all                                                  | Settings > Keybinds                          | no                                    | **added**                  | ok                |
  | Reset one shortcut                                                  | Settings > Keybinds                          | yes, one local change                 | no                         | no confirm        |
  | Custom CSS Reset                                                    | Settings > Custom CSS                        | no                                    | yes                        | ok (user)         |
  | Plugin Reset to defaults                                            | plugin settings                              | no                                    | yes                        | ok (user)         |
  | Remove from space, folder; archive; mute; pin chat                  | menus                                        | yes                                   | no                         | no confirm        |
  | Plugin on or off, other toggles                                     | Settings                                     | yes                                   | no                         | no confirm        |
  | Mark verified or not verified                                       | safety number                                | yes                                   | no                         | no confirm        |
  | Discard a recorded voice note, remove an attachment or link preview | composer                                     | yes, quick to redo                    | no                         | no confirm        |

- **Why**: User request (2026-12-15): custom emoji removal and Reset all asked nothing; ask for the
  sensitive, but do not turn every action into a dialog.
- **Pinned by**: ui/features/settings/pages/CustomEmojiPage.test.tsx :: asks before removing an emoji,
  focusing Cancel, and Cancel keeps it; ui/features/chat/composer/CustomEmojiPanel.test.tsx ::
  searches, inserts :name: and removes a personal image emoji; ui/features/settings/keybinds/
  KeybindsPage.test.tsx (all three); ui/features/settings/pages/BlockedList.test.tsx :: lists blocked
  people ... Unblock that asks first, cancelling the unblock keeps the person listed;
  journeys/test_composer.py :: removing_an_emoji_keeps_it_in_the_messages_already_sent.

### T22. The shortcut sheet lists every way to zoom

- **Rule**: Keyboard shortcuts (Ctrl+/) shows Zoom in with its other keys beside the default
  (Ctrl+=, Ctrl++, Ctrl+Shift++), Zoom out (Ctrl+-), Reset zoom (Ctrl+0), and Ctrl+wheel (or a
  pinch). The other keys of Zoom in disappear from the sheet when Zoom in is rebound, as they stop
  working then. Ctrl+= and Ctrl+- stay the defaults. Ctrl+wheel is unaffected by rebinds.
- **Why**: User request (2026-12-15); the aliases worked but the sheet did not say so.
- **Pinned by**: ui/features/shell/ShortcutsDialog.test.tsx (all three); test/zoomKeys.test.tsx.

---

## V. Privacy, message requests and sync with the phone

### V1. The phone's privacy settings are authoritative

- **Rule**: Read receipts, typing indicators and link previews (and "show read receipts") follow the
  phone's synced values, and changes made in Snowdrop go back through `updateConfiguration`. Nothing is
  sent before the first read on connect (receipts held, typing and previews wait). With read receipts
  off, others' read marks are hidden. A receipt that waited for the settings is decided as the chat
  is when they arrive: one blocked or no longer accepted meanwhile gets no receipt (only the sync to
  your own devices). A change made here wins over a read that began before it (the read is dropped),
  and a change that fails puts a value back only when it is still the latest word on that setting
  (an earlier failing change never undoes a later one that went through); it goes back to the last
  value the server confirmed (a read, or a change it accepted), never to another change that is
  still unconfirmed, so two failing changes on one key end on the confirmed value. The confirmed
  value only moves forward: an older change that succeeds after a newer one was confirmed never
  overwrites it (a fresh read counts as newer than every change sent before it), and when an older
  change succeeds after the newest failed and went back, the setting shows what the phone now has.
  A retry of a failed read is cancelled once a fresh read succeeds.
- **Why**: Signal Desktop parity; bugs: a toggle snapped back though saved, a late read undid a change.
- **Pinned by**: core/services/phonePrivacy.test.ts (all, incl. the blocked-while-held case and the
  describe "overlapping changes and reads", incl. goes back to what the server confirmed when two
  changes on one key both fail, shows what the phone has when the newest change fails before an
  older one succeeds, an older change that succeeds after a newer one did never overwrites what that
  one confirmed); core/stores/privacy.test.ts (all five);
  ui/features/settings/pages/PrivacyPage.test.tsx.

### V2. Reading in Snowdrop marks messages read on the phone

- **Rule**: Replying goes through the normal read path (earlier unread messages get a receipt or read
  sync, not just a local cursor). With receipts off or in a request, only a sync is sent. Receipt and
  sync outcomes are summarised and failures logged (types and counts only).
- **A read that could not be sent is not lost**: when the receipt or sync fails (the connection is
  down) the read position has already moved, so what failed is kept, one entry per chat, the messages
  coalesced and bounded (200 per chat, 100 chats), and sent again when the connection comes back and
  with the next read that goes out. Once sent it is forgotten, so nothing goes twice; a stopped
  session forgets it. It is kept in memory only: a read whose receipt or sync failed is not sent again
  after a restart (the read position itself is saved).
- **A read made on the phone for a message not stored yet** (out of order) is kept, with the bounds
  and time limit of the other operations that beat their message, and applied when the message
  arrives, so it does not arrive unread.
- **Why**: Bug report: the phone still showed the messages as unread.
- **Pinned by**: core/services/readSync.test.ts (all ten); core/services/ReadStateService.test.ts
  (describe "a read that could not be sent while the connection was down", all six);
  journeys/test_connection.py :: a_chat_read_during_an_outage_is_reported_once_the_connection_is_back;
  core/services/readSync.test.ts :: describe "a read sync that beats its message" (both).

### V3. Message requests

- **Rule**: A DM is accepted for yourself, saved contacts or profile sharing; a group when someone
  known is in it; either when you accepted it, sent anything in it (here, from the phone, or in
  history) or it pre-existed the feature (grandfathered once). Until accepted: no read receipts or
  typing indicators, media waits behind Download, links are inert, and a request bar (Accept, Delete,
  Block; Unblock when blocked) replaces the composer. Accepting shares the profile and sends receipts
  for what was already read; it never un-accepts; delete keeps the chat from coming back unless a new
  message arrives. If the stored messages of a deleted request could not be removed at the time, they
  are removed on the next connect (the chat stays marked deleted until then). The ids of the messages
  a deleted request removed are remembered (the newest 1 000, through the bounded record of M18), so a
  replay of exactly those after a restart does not bring the chat back. The user's answers to one
  chat (accept, delete, block, unblock) run one at a time in the order given and the last one is the
  final state; a second Accept while one is on its way joins it (one backend call). A failed read of
  the repository while noting a synced spam report is reported, never thrown.
- **Why**: Signal Desktop parity.
- **Pinned by**: core/domain/messageRequests.test.ts (all); core/services/messageRequests.test.ts
  (all, incl. a delete whose stored messages could not be removed is finished later);
  core/services/syncedAnswers.test.ts :: describe "overlapping calls on one request or safety number"
  (accept joins, answers in order, spam note), describe "a request deleted here"; ui/features/chat/message/messageRequestMedia.test.tsx.

### V4. Block and unblock

- **Rule**: Available from the conversation, header, member and profile menus with Desktop's
  confirmations. Blocking a group also leaves it, keeping history (not when you are the only admin:
  choose a successor first). A blocked chat's composer shows a notice; Settings > Privacy lists the
  blocked with an Unblock that asks first; blocking syncs to the phone. A message from a blocked
  contact, or in a blocked group, never arrives: signal-cli drops it before storing or reporting it
  (`IncomingMessageHandler.isMessageBlocked`, in every configuration), and the demo backend does the
  same, so the app has nothing of its own to drop. Blocking a direct chat clears its unread, as
  blocking a group does through the "You left" line (the user's own message moves the read
  position): on this device only, no read receipt to the blocked person and no read sync, whether the
  block was made here or on the phone; the row's marker, the rail and the badge drop with it. Blocking
  (or unblocking) a chat that already is, as when the dialog is confirmed after the phone blocked it,
  adds no second "You blocked this person" ("You unblocked") line. Nothing can be sent into a blocked
  chat (M1).
- **Why**: Signal Desktop parity; a blocked person's messages could not be answered, so their badge
  stayed.
- **Pinned by**: core/services/messageRequests.test.ts :: describe "blocking a direct request" (all
  four, the first clears its unread, on this device only: no receipt, no read sync, the row and the
  total drop); ui/features/conversation/blocking.test.tsx (all seven); ui/features/settings/pages/
  BlockedList.test.tsx (all four); core/services/messageRequests.test.ts (block cases);
  core/backend/mock/MockBackend.test.ts :: drops a message from a blocked contact or in a blocked
  group.

### V5. Phone-side answers and verifications apply here

- **Rule**: Message-request answers made on the phone (accept or unblock, block, delete,
  block-and-delete, "Reported as spam") apply here without sending anything, with the same timeline
  lines as a local answer; replays (even after a restart) never duplicate a line or undo a newer
  answer. A safety number marked verified on the phone writes "You marked your Safety Number with
  {name} as verified from another device" and never verifies over an untrusted key.
- **Why**: User request: phone-side answers kept being ignored.
- **Pinned by**: core/services/syncedAnswers.test.ts (all).
- **Not pinned**: the signal-cli side (patches 0023, 0024, 0026); the Java suites run via
  `scripts/build-signal-cli.sh --test`, not Vitest.

### V6. Timeline lines

- **Rule**: "You pinned a message", "{name} pinned a message", "{name} changed their profile name to
  {new}" (only for a known contact whose name really changed; a name first learned writes nothing),
  "You accepted the message request", "You blocked this person". (No live "Secure session reset":
  signal-cli always reports `isEndSession: false`, so the branch for it was removed; archived
  history still shows its end-session update.) Each has a
  stable id so replays never duplicate; none notifies or counts as unread, and writing one never
  changes what is unread or where the chat is read up to (`appendLocalSystemLine`, for every caller:
  marking a safety number verified or clearing it, a pin, an ended poll, an answer to a request). A
  line is not a message: reading the chat sends receipts and a read sync, which a line written by hand
  does not.
- **Why**: Signal Desktop parity; bug: marking a safety number verified marked that person's chat read.
- **Pinned by**: core/services/timelineLines.test.ts (all 18); core/domain/misc.test.ts ::
  round-trips a system message id through parseMessageId; core/services/ReadStateService.test.ts ::
  appendLocalSystemLine; core/services/syncedAnswers.test.ts :: a safety number marked or cleared
  here; journeys/test_dialogs.py :: marking_verified_from_a_group_leaves_that_chats_unread_alone.

### V7. Safety numbers

- **Rule**: View a contact's number (QR and 60 digits); mark or clear verified, with a badge and
  lines. A changed key shows "Safety Number with X has changed" with View Safety Number; a send
  stopped by one opens Safety Number Changes (review, or Send anyway approves the new key and
  retries); it never verifies over an untrusted key. The dialog opens by itself only when that chat
  is still open and the user has pressed no key or pointer button since they sent (or retried) the
  message: it would take focus from what they are doing. Otherwise the failed message's own "Failed
  to send" line, with Review safety number and Retry, is the way in (not once the chat was blocked
  meanwhile: nothing is sent into it, so both go and an open dialog closes, M1). The viewer's "Not approved yet"
  and its hint follow the live trust state, so they go once the number is marked verified, and the
  Mark as verified button keeps focus while it works. Only a changed-number line that is new makes
  the key untrusted (decided before the line is stored, so a storage error after a real change still
  flips it): the same line delivered again (a replay) does not undo a verification made since. A
  safety number read that began before a verify, a clear, an approve or a newer read does not
  overwrite the trust that came after it.
- **Why**: Signal Desktop parity; bug: the dialog opened asynchronously and took focus mid-typing.
- **Pinned by**: ui/features/safety/safety.test.tsx (all); ui/features/chat/message/
  MessageNotes.safety.test.tsx; app/userInput.test.ts; app/createSnowdrop.test.ts :: a send refused
  over a changed safety number (all three); journeys/test_dialogs.py ::
  a_failed_send_opens_the_safety_number_dialog_when_the_user_is_idle,
  a_failed_send_does_not_take_focus_from_typing; ui/features/safety/safety.test.tsx ::
  stops saying the key is not approved once it is marked verified; ui/features/chat/list/SystemRow.test.tsx :: shows View Safety Number;
  core/services/syncReplay.test.ts :: does not flip a verified key to untrusted for a safety-number
  line already seen; flips a verified key to untrusted even when storing the line fails; src-tauri/src/rpc_guard.rs :: list_identities_takes_exactly_one_person;
  trust_takes_one_person_and_one_selector; core/services/syncedAnswers.test.ts :: a safety number
  read that began before a verify does not overwrite it.

### V8. Recycled numbers

- **Rule**: A number that moves to a different account moves with it; two accounts are never merged. A
  chat keyed by the old number sends to its previous holder, or refuses when none is known; forked DMs
  fold into one writable conversation (the more recently active id).
- **Why**: Data safety: never send to the wrong person.
- **Pinned by**: core/backend/signal-cli/peers.test.ts (all eight); core/backend/signal-cli/
  SignalCliBackend.test.ts :: never sends from a chat keyed by a recycled number to the number’s new
  owner; refuses to send from a moved-number chat whose holder is unknown.

### V9. Early operations are held for 24 hours

- **Rule**: Reactions, edits, deletes and poll votes for messages not stored yet are held for 24 hours
  (capped overall and per author) and applied when history paging or import brings the message in; a
  failed store puts them back. A poll vote or end that beat its poll is also parked (bounded like a
  reaction, 24 hours) and, when the poll arrives, counts as news and writes its "ended the poll" line
  as one that came after would (P12). Parked poll votes and ends are forgotten when the sync stops,
  so a run after a stop and start does not announce a stale one.
- **Why**: Bug: deletes and reactions were lost on import.
- **Pinned by**: core/services/PendingOpsBuffer.test.ts (all); core/services/services.test.ts ::
  applies a delete and a reaction held for a message that backfill brings in much later; keeps held
  operations when the page they were applied to fails to store; core/services/historyImport.test.ts ::
  applies a delete held for a message the import brings in; core/services/polls.test.ts :: forgets a
  held vote when the sync stops, so it is not news in the next run.

### V10. Profile editing

- **Rule**: Settings > Profile edits first and last name, about (with emoji) and photo within Signal's
  limits (name 26 characters or 128 bytes, about 140 or 512, centre square, at most 512 px JPEG). It
  saves through `updateProfile` and refreshes at once; a local edit survives a stale storage sync
  until uploaded. Saves run one after another, so a text-only save never drops the photo the save
  before it just set (core/services/profile.test.ts :: keeps a photo just set when a text-only save
  that started earlier finishes later).
- **Why**: User request.
- **Pinned by**: ui/features/settings/pages/ProfilePage.test.tsx (all); ui/features/settings/lib/
  profileFields.test.ts (all); core/services/profile.test.ts (all five).
- **Not pinned**: the signal-cli merge rule (patch 0026) that keeps a local edit over a stale record;
  it needs the Java suite.

### V11. New chat by contact, number or username

- **Rule**: Ctrl/Cmd+N opens a dialog with Desktop's not-found, rate-limit and country-code messages.
  Nothing is sent until the first message; the new DM uses the id incoming messages will resolve to,
  so it never forks.
- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/newChat/NewMessageDialog.test.tsx (all); ui/features/newChat/
  model.test.ts; core/domain/recipient.test.ts.

### V12. Group management

- **Rule**: Edit name, description and photo; add and remove members; admins, join requests, invite
  links, permissions and announcement groups (a notice instead of the composer); leave (choose a
  successor if last admin; a left group stays read-only with history). Everything is gated by role
  and group permissions; "You added…" lines. A group name is at most 32 characters and 1024 bytes
  (a description 480 and 8192): the byte cap keeps one character, a ZWJ sequence that can be
  extended without end, from growing without limit when typed a code unit at a time. A group
  dialog open when its action stops being possible closes (M15). When a group's update is re-listed
  and says we are no longer a member (removed on the phone, or left there), the group is marked left
  as if we had left it (remembered, announced to the chat list, read-only with history) and the
  line "You are no longer a member of this group." is added; an update for a group we never joined (an
  invite) is not listed and says nothing. Edit group sends only the fields the user changed from what
  the group held when the dialog opened, never a title or description someone else changed since.
  The service sends the normalised title and description it validated, refuses removing or demoting
  yourself (leave is the way out: it names a successor), and runs a leave on the same per-group
  queue as edits, so an edit queued behind a leave is refused as not allowed instead of being sent.
  A group that was left stays left when a later update of it does not say so (the demo backend
  remembers it, as the real one does). A create that timed out after succeeding and is retried can
  make a second group: like other mutating calls it is maybe-sent, with no idempotency key.
- **Why**: Signal Desktop parity; bug: a removed-from group stayed writable until the next listing.
- **Pinned by**: ui/features/groups/groups.test.tsx (all, incl. Edit group sends only what was
  changed); core/services/groupService.test.ts (all three); core/backend/mock/MockBackend.test.ts ::
  keeps a left group left when a later update does not say so; test/groupService.test.ts (all);
  core/domain/groups.test.ts (all six); core/backend/signal-cli/SignalCliBackend.test.ts :: a group
  update that says we are no longer a member (both).

### V13. Sign-out and erase

- **Rule**: Sign-out keeps its dialog up through the whole flow; failures restore the connection and
  show the error. It clears the account's local data (notes, pins, drafts, requests, peers, cursors,
  recent stickers, custom emoji, backfill markers, log files) but keeps settings, themes and spaces;
  history is cleared only after the vault sign-out succeeds (a flag is set for the next boot
  otherwise). A write storage refuses (R10) fails the flow the same way: the error shows in the dialog
  and the user stays signed in, with persistence of local state back on. It reminds you to remove the linked device on the phone. Erase requires typing ERASE.
- **Leave demo and the sign-out command's name**: Leave demo clears the demo's local state
  (`snowdrop.local:demo`: drafts, pins, mutes, archives, notes, accepted and deleted requests, played
  voice notes, unread reactions, recent stickers, custom emoji) before the reload, as a real sign-out
  does for its account; settings, themes and spaces are kept, as its dialog says. Everything else per
  chat (parked drafts and edits, scroll positions) is in memory and goes with the reload. The command
  palette's and the account menu's sign-out entry carry the same name Settings shows for the running
  backend: "Leave demo…", "Disconnect…" or "Sign out…".
- **Why**: User request; security audit.
- **Pinned by**: ui/features/settings/pages/signOutFlow.test.ts (all, incl. signOutLabel and leaveDemo
  clearing the demo's state); app/createSnowdrop.test.ts :: names the palette’s sign-out command for the
  running backend, as Settings does, admin.clearAccountData on the demo drops its drafts but keeps its
  spaces; app/dataScope.test.ts :: for the demo, only its own local state; journeys/test_onboarding.py ::
  leaving_the_demo_forgets_its_drafts; ui/features/settings/pages/
  SignOutDialog.test.tsx (all three); app/App.test.tsx :: keeps the sign-out dialog up while the flow
  runs; app/createSnowdrop.signalCli.test.ts :: sign-out clears the account’s local data and keeps
  settings, spaces and other accounts; app/dataScope.test.ts; ui/features/settings/pages/
  EncryptionSection.test.tsx (erase cases).

### V14. The recovery key is never lost

- **Rule**: The recovery-key reveal stays open until you confirm you saved it (Esc and an outside click
  don't dismiss it) and says why. If confirming fails (the key cannot be written), the reveal offers
  "Discard this key" ("This key was never saved, so nothing changed."): it closes the reveal without
  confirming and the staged key is never written (Settings: the key that was there stays; first-run
  setup: back to the offer, which can create a key again or skip, since a recovery key is optional). The last unlock method cannot be removed. Passphrase fields clear
  after saving. One passphrase rule (8 or more characters, space-only allowed) applies to setup and
  settings. On the unlock screen, switching between the recovery key and the passphrase clears what
  was typed: a passphrase never shows in the clear in the recovery-key field. A recovery key is only
  stored once confirmed: creating one stages it in memory (a key already in place stays valid, and a
  staged one is dropped on quit, unlock, erase, sign-out or a new create), and typing the last group
  commits it, so closing the window first can never leave a key nobody has the code for (Replace
  warns the old key stops working only after the new one is confirmed). The code itself is never
  written.
- **Why**: User bug: the key could be lost.
- **Pinned by**: ui/features/settings/pages/EncryptionSection.test.tsx :: creates a recovery key and
  requires the last group to confirm (nothing is committed before it); replace warns the old key
  stops working, then creates a new one; platform/tauri/desktop.test.ts :: storageConfirmRecovery;
  ui/features/onboarding/StorageSetup.test.tsx :: offers Continue, then a recovery key that can be
  created, confirmed and continued; does not go on, and says so, when the recovery key could not be
  written; lets the user discard a recovery key that could not be written, and go back to the offer;
  ui/features/settings/pages/EncryptionSection.test.tsx :: lets the user discard a new key that could not be written, leaving the old one; src-tauri/src/storage.rs tests :: a_created_recovery_key_is_only_staged_until_it_is_confirmed,
  a_replacement_recovery_key_leaves_the_old_one_valid_until_it_is_confirmed,
  a_second_create_drops_the_first_staged_key, confirming_with_nothing_staged_is_refused,
  a_staged_recovery_key_is_gone_after_the_process_ends,
  a_failed_confirm_save_keeps_the_staged_key_for_another_try; keyslots.rs ::
  a_staged_recovery_slot_changes_nothing_until_committed; ui/features/settings/pages/EncryptionSection.test.tsx :: keeps the new key on screen
  through Escape and outside clicks, and says why; disables removing the recovery key when it is the
  only unlock method; ui/features/onboarding/StorageSetup.test.tsx; ui/features/onboarding/
  UnlockScreen.test.tsx :: lets a passphrase made of spaces be submitted, as setup allows one; clears
  what was typed, so a passphrase never shows in the clear as a recovery key.

### V15. Export history

- **Rule**: Export warns that the file is readable by anyone and not a restore point, and defaults to
  an encrypted export on desktop (Argon2id and XChaCha20-Poly1305); plain export is behind the
  warning. Disappearing messages are left out. It is not called a backup. Each message is built from a
  fixed list of fields (who, when, text and styles, reactions, edits, deleted, status, system text,
  pinned, view-once, poll, a quote's text, a link preview's title and description, a sticker's pack
  and number, attachments as type, name and size); no bytes and no URLs of any kind (attachment,
  preview, sticker or custom emoji images, links of previews), and none of Snowdrop's own bookkeeping
  (storage order, history position, send and retry state, receipts, nonce, system-line buttons). A
  field added to a message later stays out until it is added to the list.
- **Why**: Security audit.
- **Pinned by**: ui/features/settings/pages/DataPage.test.tsx (export cases); core/services/
  historyExport.test.ts (incl. exports a message with every field set without bytes, URLs or internal
  fields); src-tauri/src/export_crypto.rs (unit tests).

### V16. Local storage is encrypted

- **Rule**: Every encrypted `localStorage` key name is HMAC-blinded; outbox attachment rows keep no
  plaintext name or type; side indexes (pins, timers, gallery kinds) are encrypted.
- **Why**: Security audit.
- **Pinned by**: app/persistence.test.ts; core/persistence/* (the test files there);
  src-tauri/src/keyslots.rs, storage.rs and vault/*.rs.

### V17. Bidi controls and invisible characters are stripped

- **Rule**: Contact names (nickname, contact name, profile name, about), group titles, descriptions
  and member labels are cleaned once, when they come in from the daemon: bidi controls (U+202A-202E,
  U+2066-2069, U+200E, U+200F, U+061C), zero-width space and word joiner (U+200B, U+2060-2064), the
  deprecated format controls (U+206A-206F), the byte-order mark (U+FEFF) and the blank filler letters
  (U+3164, U+115F, U+1160, U+FFA0, U+17B4, U+17B5, U+180E) are removed. A zero-width joiner stays only
  between pictographs (family, flag, skin-toned emoji sequences keep their shape) and a zero-width
  non-joiner only between letters (Persian and Indic spelling). A name left empty by this falls back
  to what an unnamed contact shows (the number, then the username, then "Unknown"), and an unnamed
  group is "Unnamed group". Notifications clean the names and titles they print again, so the title,
  `author: body` and poll lines carry none of these whatever put the name in the store. File names,
  preview text and quoted names lose the bidi controls, on the live path and in phone history alike.
  Names and titles render with `unicode-bidi: isolate`; message bodies use `dir="auto"`.
- **Why**: Security audit; an invisible name was a blank contact anyone could impersonate, and a
  right-to-left override in a name read as part of the message in a notification.
- **Pinned by**: core/lib/lib.test.ts :: removes bidi override, embedding and isolate controls; can
  neutralise a spoofed filename extension; stripInvisible (all four); core/backend/signal-cli/
  normalise/received.test.ts :: names and titles from the directory (all); core/services/
  NotificationService.test.ts :: names and ids that come from other people; core/backend/signal-cli/
  history/messages.test.ts :: strips bidi controls from attachment, quote attachment and preview text;
  ui/features/chat/message/MessageBody.test.tsx :: sets dir="auto" so RTL text renders in its own
  direction.

### V18. Contacts and groups after linking

- **Rule**: Groups are re-listed after the phone's sync lands and at 5, 20 and 60 s and 3 minutes
  after connecting. Settings > Connection has "Sync contacts and groups"; conversations note that
  history from before linking isn't available; history attachments offer "Get from phone"; imported
  history never resurrects deleted requests or ended polls. A sync that lands while a listing is in
  flight is never lost to it: forcing a listing during one queues exactly one more, started when the
  current ends, and the ten-minute freshness window counts from the start of that last request.
- **Why**: User bug: the chat list was empty after linking; bug: a groups sync that landed during the
  connect-time listing was missing for ten minutes.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: re-lists groups too; keeps
  checking while there are no groups yet, so a late sync still lands; ui/features/settings/pages/
  ConnectionPage.test.tsx :: calls sendSyncRequest, then re-lists; ui/features/chat/list/
  ConversationIntro.test.tsx (both); core/backend/signal-cli/SignalCliBackend.test.ts :: a forced
  reload while a listing is in flight (both); core/backend/signal-cli/directory.test.ts :: queues one
  follow-up for any number of forced loads during a request, started after it ends.

### V19. A reaction is one emoji

- **Rule**: A reaction is kept only when it is a single emoji grapheme of at most 32 UTF-16 units: a
  pictograph with its modifiers and joined parts, a flag, or a keycap. Free text, several emoji,
  digits and letters, and an empty string are dropped quietly, whether the reaction arrives live, as a
  sync from the phone or in imported phone history. A reaction pill is also at most 120 px wide and
  clips what is past that, so nothing can paint over the conversation.
- **Where and when it applies**: a reaction applies only to a message in the conversation it names
  (a person cannot attach one to a message of a chat they are not in), and one older, by its own
  time, than the one already applied from that person (a replay, or a late removal of it) is
  ignored. A removal is not remembered once applied, so a replayed older reaction after it still
  lands.
- **Why**: Security audit: a 960-character "reaction" painted a fake message over the real ones.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: reactions (all); core/lib/
  lib.test.ts :: isReactionEmoji (both); core/services/services.test.ts :: keeps a reaction only when it
  is a single emoji, whichever backend delivered it; core/backend/signal-cli/history/messages.test.ts ::
  keeps only single-emoji reactions; core/services/activity.test.ts :: ignores a reaction that names
  another chat than the one the message is in; core/domain/misc.test.ts :: ignores a reaction or
  removal older than the one already applied for that author.
- **Not pinned**: the pill's width limit (a style); a journey cannot send a long reaction any more.

### V20. What one received message may carry

- **Rule**: A message from someone else keeps at most 32 attachments (the same number the composer
  allows), one link preview, one quoted attachment and 1000 reactions (a group's member limit; a member
  who already reacted can still change theirs). The first ones are kept and the rest dropped quietly.
  Imported phone history follows the same limits.
- **Why**: Security audit: 500 attachments in one message each mounted a download card.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: how much one message may carry
  (all); core/backend/signal-cli/history/messages.test.ts :: caps attachments, previews, quote
  attachments and reactions; core/domain/misc.test.ts :: keeps at most MAX_REACTIONS_PER_MESSAGE
  reactions, but still lets a member change theirs.

### V21. A time that is not a real time is replaced

- **Rule**: A message, edit, system line or reaction time that is not a positive whole number of
  milliseconds, or is outside the range a date can hold (beyond 8.64e15 ms), is replaced by the time the server received it, or by the time Snowdrop received it when
  the server's is missing or also out of range, on the live path and in phone history. Every time
  formatter gives an empty string for such a value instead of failing. A time that only names another
  message (a reaction's, a quote's, a read mark's or a delete's target) must be a positive whole
  number, or the reaction, quote or item that carries it is dropped like any other invalid part.
- **Why**: Security audit: one message with a time of 9e15 crashed the whole conversation view; a
  fractional or negative time became a message id.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: a sender time outside the Date
  range (all); core/backend/signal-cli/history/messages.test.ts :: replaces a sent time beyond the Date
  range by the receive time, else now; replaces a zero sent time; core/domain/misc.test.ts :: time
  formatters with a value outside the Date range; core/backend/signal-cli/normalise/received.test.ts
  :: numbers a sender controls (the times and the target times).

### V22. What a sender's numbers and a sync message may do

- **Rule**: A disappearing-message timer from the wire (or from the phone's history) is at most what
  the protocol can carry, 4294967295 seconds, and never negative, so its expiry is always a real time.
  A message, typing indicator or request answer whose group id is empty or not text is dropped; it is
  never read as a direct message from the sender. A sync message (a message sent from another
  device, read marks, a message-request answer, a verification, a delete) is acted on only when it
  comes from one of our own devices; from anyone else none of it is.
- **Why**: Security audit: an empty group id turned a group message into a direct one; a timer of 1e300
  made an invalid date.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: numbers a sender controls
  (clamp, group id), a sync message from someone else (both); core/backend/signal-cli/history/
  messages.test.ts :: clamps a timer to what the protocol can carry; core/backend/signal-cli/
  normalise/normalise.test.ts :: is not acted on when it does not come from the user’s own device.

---

## H. Desktop shell, startup, storage

### H1. Linux AppImage UI freezes

- **Rule**: The AppImage does not bundle the GL/EGL loaders (a 4 to 5 s first paint of Settings on
  Intel and Hyprland), uses a Snowdrop-owned GStreamer registry warmed at startup, and points
  GStreamer at the bundled plugin scanner.
- **Why**: User report: a 5 s Settings freeze.
- **Pinned by**: src-tauri/src/appimage.rs (scanner override, registry path, a user-configured
  registry is left alone).
- **Not pinned**: the excluded libraries in the build config and the first-paint timing; a journey
  against the packaged app would pin them.

### H2. Window state is not restored

- **Rule**: Snowdrop does not restore the saved window state. (`tauri-plugin-window-state` was removed
  because a tiling compositor's "maximized" flag made the window come back covering other tiles.)
- **Why**: User bug report on a tiling compositor.
- **Pinned by**: platform/tauri/windowState.test.ts (both: no window-state plugin in `Cargo.toml`,
  `package.json`, the capabilities or `tauri.conf.json`, and none registered in the Rust sources).
- **Not pinned**: nothing.

### H3. signal-cli is installed outside the vault's legacy folder

- **Rule**: signal-cli is installed under `<app data>/bin/signal-cli/<version>/`, never the folder the
  vault treats as legacy plaintext. Legacy migration needs a `data/` directory and never runs over a
  vault that already has a manifest; vault sync touches only `data/`, `attachments/`, `avatars/` and
  `stickers/`.
- **Why**: Critical user bug: the linked account was wiped on every launch.
- **Pinned by**: src-tauri/src/storage.rs :: legacy_detection_requires_a_data_subdirectory;
  migration_is_skipped_when_the_vault_already_has_a_manifest; sign_out_keeps_the_installed_signal_cli_binary;
  src-tauri/src/vault/sync.rs :: walk_skips_entries_outside_the_allowlisted_top_dirs.
- **Not pinned**: the account surviving a launch end to end (the vault end-to-end test is ignored
  unless `SNOWDROP_E2E_SIGNAL_CLI` is set).

### H4. The vault never deletes unviewed media

- **Rule**: Media is restored lazily; a sync drops only media the session materialised and which then
  went missing. A WAL-mode database with a non-empty WAL is copied even though its `.db` did not
  change; media loads never wait on a sync.
- **Why**: User bug: every unviewed image was deleted after the first sync.
- **Pinned by**: src-tauri/src/vault/session.rs :: fresh_start_sync_does_not_delete_unhydrated_media;
  evicted_media_survives_a_subsequent_sync; sync_drops_media_actually_deleted_after_being_materialized;
  a_wal_only_change_is_synced_and_an_idle_wal_is_not_recopied;
  hydration_during_the_first_ever_sync_waits_instead_of_failing; src-tauri/src/vault/sync.rs ::
  syncs_a_wal_mode_database_with_an_open_writer.

### H5. Java signal-cli by default; native is opt-in

- **Rule**: The Java build runs by default. The native build is used only with
  `SNOWDROP_SIGNAL_CLI_NATIVE=1` (it hung on `getHistoryDirectory` with a real account);
  `SNOWDROP_SIGNAL_CLI_JVM=1` forces Java; Settings > Connection says which build runs; a native
  failure is remembered for that build.
- **Why**: User decision: native is shelved and opt-in.
- **Pinned by**: src-tauri/src/native_build.rs :: nothing_installed_or_not_asked_for_means_no_native_build;
  a_failure_is_remembered_for_that_build_only; src-tauri/src/config.rs ::
  resolves_configured_then_native_then_patched_then_downloaded_then_bundled_then_path.

### H6. signal-cli starts in parallel with the window

- **Rule**: The shell remembers the last spawn-mode connect (never an account number) and starts
  signal-cli as soon as storage is open (a silent keyring unlock right after setup). The frontend's
  connect reuses the child; it is skipped for external daemons, no linked account or locked storage;
  erase and sign-out clear the record.
- **Why**: User request (startup speed).
- **Pinned by**: src-tauri/src/startup.rs (unit tests).
- **Not pinned**: the startup-time benefit; a timed startup test would pin it.

### H7. Quitting and relaunching

- **Rule**: A new instance waits at most 10 s for the previous instance's teardown. Quitting does not
  wait on unanswered requests. The close handshake flushes the last encrypted write (3 s fallback).
  Teardown runs every step even if one throws (the failure is logged) and always disconnects the
  backend; a backend attach that finishes after teardown began is undone at once. The window's close
  handler is unregistered when the storage gate unmounts.
- **Why**: Data safety.
- **Pinned by**: platform/tauri/closeHandshake.test.ts (all four); app/DesktopBootedApp.dispose.test.tsx
  (all four); app/DesktopBootedApp.test.tsx; app/createSnowdrop.faulty.test.ts :: undoes a backend
  attach that finishes after dispose already ran; dispose runs every cleanup and disconnects the
  backend even when one cleanup throws; app/platform.test.ts :: returns a function that unregisters
  the handler; app/StorageGate.test.tsx :: unregisters the close handshake on unmount.
- **Not pinned**: the 10 s single-instance wait; a Rust test of the wait loop would pin it.

### H8. Microphone and paste are gated by gestures

- **Rule**: The shell grants the microphone only right after a real click or key press and denies
  every other webview permission; reading files from the clipboard needs a native paste gesture;
  WebKit DNS prefetching is off.
- **Why**: Security audit.
- **Pinned by**: src-tauri/src/mic_gate.rs; src-tauri/src/paste_gate.rs; src-tauri/src/
  webview_privacy.rs; app/indexHtml.test.ts :: turns DNS prefetching off, so visible link hosts are
  never resolved ahead of a click.

### H9. The signal-cli RPC is allow-listed in Rust

- **Rule**: Only the methods the UI calls are allowed; account-destroying and config methods are
  rejected; params that signal-cli would read as host file paths are rejected in every spelling;
  `updateConfiguration`, `updateProfile`, `getAvatar`, `trust` and `listIdentities` are restricted to
  their documented fields. The allow-list never keeps a method nothing calls.
- **Why**: Security audit.
- **Pinned by**: src-tauri/src/rpc_guard.rs (unit tests); src-tauri/src/commands.rs ::
  allows_every_method_the_ui_actually_calls; rejects_account_destroying_and_config_methods.

### H10. Cancel on quit or unmount

- **Rule**: Long calls take a caller signal. Aborted before dispatch means not sent; after dispatch
  (for a mutating call) means maybe sent. A Rust-side cancel ends the wait with "aborted" and never
  triggers the hang fallback.
- **Why**: Robustness; feeds M4.
- **Pinned by**: src-tauri/src/cancel.rs; platform/tauri/TauriTransport.test.ts (abort cases);
  core/lib/abort.test.ts; app/deferredBackend.test.ts.

### H11. Retry reconnects; the user is never sent to the link screen

- **Rule**: A remembered account that fails to load restarts signal-cli with backoff (2, 5, 15, 30 s),
  then reconnects every minute; the user is never routed to the link screen.
- **The banner's copy promises only what happens**: nothing resends by itself when the connection
  returns, so the offline line says a message that fails to send can be retried once it is back
  (never that it "will go out").
- **The banner says what happened when the event stream gave up**: with no connect error behind it,
  the stream giving up stores a "connection lost" error, so the banner reads "Lost the connection to
  the signal-cli daemon." with Retry, never the catch-all.
- **Snowdrop reconnects on its own** when the daemon is unreachable at start-up or the event stream
  gave up: after 2 s, then 4, 8, 16, 32 and every 60 s, each wait shortened by up to 10% at random,
  starting over after any success. The banner adds "Retrying automatically." while a try is planned;
  its Retry tries at once and starts the waits over. Only `unreachable`, `timeout`, `connection-lost`,
  `internal` and `io` are tried again this way; whatever needs the user (no account, no signal-cli, an
  account number, locked storage, keyring and key errors, a refused setting) is not, and
  `account-unavailable` keeps its own 60 s retry. It stops on sign-out, on leaving the demo and when
  the backend is replaced (all `SyncService.stop()`).
- **Why**: User bug: the link screen showed after a network blip.
- **Pinned by**: ui/features/chat/ConnectionBanner.test.tsx :: offline copy promises only what
  happens: a failed message can be retried, says the connection was lost when the event stream gave
  up, says it is retrying by itself while a try is planned; core/services/reconnect.test.ts (all);
  journeys/test_connection.py :: the_banner_for_a_stream_that_gave_up_says_something_specific;
  core/services/services.test.ts :: retries account-unavailable automatically every
  60s, never routing to the link screen; a failed reconnect reports the error, and the next Retry
  tries again; platform/tauri/TauriTransport.test.ts :: retries a subscription while signal-cli is
  restarting, and gives up when it is missing; src-tauri/src/process.rs ::
  backs_off_exponentially_up_to_a_cap.

### H12. Logging

- **Rule**: One redacted log (phone numbers, UUIDs, `sgnl://` URIs, long base64 and the home directory
  masked; control and bidi characters stripped; capped; mode 0600; one 1 MiB rotation). Expected setup
  states log once at info; erase and sign-out remove logs.
- **Why**: Privacy; user request.
- **Pinned by**: src-tauri/src/redact.rs; src-tauri/src/applog.rs; app/createSnowdrop.signalCli.test.ts
  :: logs "no account yet" once, at info, not three times; core/services/services.test.ts :: logs an
  expected setup state once, at info, instead of as an error.

### H13. Data directories are 0700

- **Rule**: Data directories are mode 0700 and `signal-cli.log` 0600 (existing installs are fixed too).
- **Why**: Security audit.
- **Pinned by**: src-tauri/src/config.rs :: secure_dir_locks_a_directory_to_its_owner;
  secure_dir_fixes_a_directory_left_over_from_an_earlier_install.

### H14. Links open in the system browser

- **Rule**: Only web and mail links open, in the system browser; the app navigates nowhere. The
  desktop shell enforces it for the main webview itself (`navigation.rs`, a plugin `on_navigation`
  hook): the app's own origins load (`tauri://localhost`, `http(s)://tauri.localhost`, the dev server
  in dev, and `blob:` URLs made on those origins, which `<a download>` needs), an `http`/`https`
  URL (the native context menu's "Open Link") is refused and handed to the system browser through
  the same checks as a click, and everything else (`file:`, `data:`, `javascript:`, `about:blank`,
  `mailto:`, other schemes) is refused, logged at debug without the URL. A new-window request has no
  handler on a window made from the config, which Tauri answers by opening nothing. A file or link
  dropped outside the drop zones is cancelled by the page (`app/strayDrops.ts`). Accepted residual:
  a URL the `url` crate can't parse is let through by Tauri's own glue before the hook sees it.
- **Why**: Security audit: right-click "Open Link" or a dropped file could replace the app with a page
  that looks like the unlock screen.
- **Pinned by**: src-tauri/src/commands.rs :: opens_only_web_and_mail_links; src-tauri/src/navigation.rs
  (all six); app/strayDrops.test.ts (all four); journeys/test_composer.py ::
  a_file_or_link_dropped_outside_the_chat_is_cancelled, a_file_dropped_on_the_chat_is_still_staged;
  platform/tauri/TauriTransport.test.ts :: opens web links in the system browser instead of
  navigating.
- **Not pinned**: the native context menu and a real file drop in the running app (no headless
  driver for them).

### H15. Linux notifications

- **Rule**: One notification per conversation, replaced in place and closed when stale; markup is
  escaped only where the server renders it; one D-Bus connection.
- **Why**: User request.
- **Pinned by**: src-tauri/src/notifications.rs (unit tests); platform/tauri/notifications.test.ts
  (all seven).

### H16. Storage gate and boot

- **Rule**: Boot retries ("Try again") on a failed boot or status query. Unlock offers "Check keyring
  again" when no recovery key or passphrase exists. An unreadable encrypted web cache is discarded when
  storage needs setup. Erase stops persistence only after `eraseAll` succeeds; a failed restart shows
  a retry, never the destructive button again; passphrase fields are cleared.
- **Why**: User bug reports: users were stranded.
- **Pinned by**: app/StorageGate.test.tsx (all nine); ui/features/onboarding/UnlockScreen.test.tsx,
  StorageSetup.test.tsx, StorageUnavailable.test.tsx and RestartRequiredScreen.test.tsx; ui/features/
  settings/pages/EncryptionSection.test.tsx (erase cases).

### H17. Two storage tiers: config files and the encrypted store

- **Rule**: Every settings key, and every other persisted datum, is classified `config` or `private`
  in one table (`core/stores/settingsTiers.ts`; other data in `PERSISTED_DATA_TIERS`). A key is
  `config` only if its value cannot hold a conversation id, phone number, UUID, name, URL, path or
  message text: look, behaviour toggles, keybinds, plugin on/off, themes and custom CSS. Anything
  else, and anything unknown, is `private`. A mixed key is split (`plugins.*.enabled` is config,
  `plugins.*.settings` private). On the desktop, config lives as plain files in
  `$XDG_CONFIG_HOME/snowdrop/` (`config.json`, `themes/*.json`, `custom.css`), written atomically
  (a symlinked file or folder stays a symlink), watched, and untrusted on read (theme import
  validation, CSS sanitiser). A bad file keeps the last good values and shows a notice naming it.
  The first run moves config keys out of the encrypted store only after the files are written and
  read back; an existing `config.json` wins. "Erase all local data" deletes the config folder
  (unlinking, never following, a symlink); sign-out keeps it. The browser build keeps everything in
  its storage.
- **Why**: Dotfiles and tools such as HyDE wallbash need to manage Snowdrop's look, which cannot be
  done through an encrypted store, and nothing in the config tier may leak who the user talks to.
- **Pinned by**: core/stores/settingsTiers.test.ts; app/persistedDataTiers.test.ts;
  app/configTier/*.test.ts; app/createSnowdrop.configTier.test.ts; src-tauri configdir.rs and
  storage.rs tests; EncryptionSection.test.tsx (erase copy).

### H18a. Message details on every normal message

- **Rule**: "Message details" is offered on every normal message that did not fail (the menu, the
  More button and Ctrl+Enter, so Vim too), not only your own. It shows what Signal Desktop's own
  screen shows and Snowdrop knows: Sent (full date and time), Received (someone else's message, the
  local time this device got it), Disappears in (two largest units), then From (someone else's) or
  the recipients grouped Read by / Delivered to / Sent to / Not delivered with each one's full date
  and time, then Files with name, type and size. Times use the clock format setting. Fields Desktop
  has and Snowdrop does not: View edits, copy timestamp, sealed-sender icon, safety number button,
  Viewed and Pending groups. Server received/delivered timestamps are not stored (Desktop does not
  show them either).
- **Pinned by**: core/domain/messageActions.test.ts; ui/features/chat/message/MessageDetails.test.tsx;
  MessageItem.test.tsx :: offers Message details on someone else's message too; core/domain/misc.test.ts
  :: says how long is left; journeys/test_dialogs.py ::
  message_details_for_our_message_and_for_one_from_someone_else.

### H18. One grouped message layout, profile pictures on by default

- **Decision**: There is one chat layout. A sender change starts a group with a header (name,
  decorations, time); that sender's messages follow at one fixed content indent, each showing its
  time in the gutter on hover or focus. Tight spacing (small gaps between groups, no row padding, a
  56px gutter). **`appearance.density` is removed**: the setting, its Appearance control, the
  "Toggle compact mode" command, `data-density` on the root element and in the boot mirror, and every
  CSS and code branch for it. A stored or config.json `density` (or an old boot mirror's) is ignored;
  config.json says so once in its "Ignored appearance.density" note and does not write it back; it is
  never an error. `showAvatarsInCompact` migrates once: a boolean becomes `showAvatars` (an explicit
  `false` stays off), anything else is the default; config.json reads the old key, notes it, and
  writes only the new one. The TUI shell keeps its own one-line rows (`oneLine`, `data-oneline`),
  unchanged, and never shows pictures. Appearance shows a "Message preview" row where the density
  control was.
- **Amended (profile pictures, spacing)**: Profile pictures are **on by default**
  (`appearance.showAvatars`, config tier, boolean; this entry first said off, and 16px). A stored
  `false` stays false. A header row has a round 32px picture in the gutter (40px before
  H18b), top-aligned with the name; the real photo, else the person's initials on their colour;
  continuation rows have none;
  the gutter keeps its 56px (48px below 760px) with pictures off, so the text indent never moves.
  Clicking the picture opens the author popover, as the name does.
  **Amended**: with pictures off a reply draws no connector curve (it leads from the reply's picture
  and would point at nothing); a system line's text starts at the message text indent (the icon
  column is the 56px gutter, 48px below 760px, not 72px). Pinned by QuoteHeader.test.tsx and
  journeys/test_layout.py (the vertical-scale journey measures `textLeft`; the pictures-off journey
  checks the curve).
  **The setting governs every picture of a person inside the message list and its messages, through
  one component** (`chat/message/ChatAvatar.tsx`: `ChatAvatar`, `ChatConversationAvatar`, the
  `useShowAvatars` hook, which also says no in the TUI shell). Surfaces: the row gutter, the quote
  header of a reply (a 16px colour dot when there is no photo: initials do not read at 16px), a
  poll's voters, message details (read by), a message result (search, pinned messages, the mentions
  inbox) and the conversation intro at the top of a history. With the setting off none of them
  renders an avatar element at all; names stay. A chat file may not import `PersonAvatar` or
  `ConversationAvatar` itself (a test reads the sources). **Not governed** (outside the message
  list): the sidebar, the rail and quick switcher, the member list and profile popovers, settings
  (profile, blocked list, preview), the chat header, the conversation details panel, the message
  request bar, the composer's mention suggestions, forward, new chat, new and edit group, safety
  number dialogs and global search.
  **One vertical scale** (`--snowdrop-space-*`, in the list's own padding, since the virtualiser
  does not measure margins): whatever starts something opens with 8px above it and nothing below
  (a group, a day separator, the unread divider, a system line), and what it sits above opens with
  its own 8px; inside a message, attachments, reactions, link previews, polls, stickers and the
  quote header are 4px apart from what is above. Measured: day separator 28px (was 46px, 20 above
  and 2 below its 24px line), unread divider 28px (was 26px), system line 8px above and none below
  (was 8 and 8), the conversation intro no longer adds 8px under itself, quote and stickers 4px
  (were 2px).
- **Why**: Message text at a different x for every name length read badly in the one-line compact
  mode; a header with a fixed indent is the familiar group layout and the user chose it as the only
  one. After using it the user wanted the familiar small round pictures back, on by default, and the
  setting honoured everywhere in a chat: a quote header kept showing a colour dot with pictures off.
  The day separator had more space around it than anything else in the tight layout.
- **Pinned by**: MessageItem.layout.test.tsx; message/ChatAvatar.test.tsx (each surface with the
  setting on and off, header rows only, 32px with initials, the quote picture, the source guard);
  core/stores/settings.test.ts and settingsTiers.test.ts; app/configTier/configFile.test.ts;
  bootAppearance.test.ts; journeys/test_layout.py (text of different senders starts at one x with
  and without pictures; the picture's size and place; no picture anywhere with them off, in a quote
  too; the day separator, unread divider, system line, group, reaction and quote gaps; a stored
  density changes nothing).
- **Amended 2026-12-15: the gutter fits its time.** A continuation row's hover/selected time was cut off at
  the row's edge and under the selection bar in 12-hour time ("10:33 AM" is wider than the 56px gutter).
  The gutter is 64px with 12-hour times (`data-clock12` on the message log) and grows with a font size above
  15 px; the gutter time takes half the gutter's right padding (4px from the text). 24-hour at the default
  font keeps 56px. Tests: journeys/test_layout.py :: the_gutter_time_fits_beside_the_message_in_12_hour_time,
  the_gutter_time_fits_at_the_largest_font_size. The journey harness now seeds settings at the schema's
  current version (a v3 seed was migrated, which reset `fontSize` to 15 and forced link previews on).

### H18b. Zoom baseline, zoom and font steps, zoom keys, settings that stay put

- **Decision**: The page is always scaled by a base of 0.9 (`ZOOM_BASE`, `core/themes/zoom.ts`), so the
  default Zoom of **100% looks exactly as the old 90% did**. The engine sets `html { zoom }` to the stored
  zoom times the base (`effectiveZoom`), and `--snowdrop-zoom` defaults to 0.9 before the engine runs.
  Everything that measures px follows without change because it already reads that variable: the
  message list's un-zoom (C3), the popovers, `--snowdrop-vw`/`--snowdrop-vh`, and the breakpoint media
  queries (`useMediaQuery` uses `effectiveZoom`, so the 760 and 1100 breakpoints are in layout px).
  `appearance.zoom` is stored in the new units (1 = 100%) and clamped to 0.67 to 2.
  **Zoom is a dropdown** of 67, 75, 80, 90, 100, 110, 125, 150, 175 and 200 %. **Font size is a dropdown**
  of 12, 13, 14, 15 (default), 16, 17, 18, 20 and 24 px. A stored value that is not a step (a
  hand-edited zoom 0.95) keeps working and the dropdown shows the nearest step. A slider is kept
  only where changing it does not move the layout: Saturation (colour only) and the plugin form's
  bounded number slider stay sliders, and the guard below checks that they hold still; Zoom and Font
  size were the ones that rescale the page.
  **Zoom keys**: Ctrl+= (also Ctrl++ and Ctrl+Shift+=) one step up, Ctrl+- one step down, Ctrl+0 back to
  100%. They step from the nearest step, clamp at the ends, work in the composer, in Vim and over
  dialogs (a command may be `global`), appear in the shortcuts dialog and docs/KEYBOARD.md, can be
  rebound like any command (the extra Ctrl++ and Ctrl+Shift+= are `aliases`, active only while the
  command keeps its default key), and a small notice shows the new percentage. Ctrl or Meta with the
  mouse wheel zooms one step per notch. The theme picker is an expandable section, collapsed by
  default, whose header shows the current theme's name and swatch; open or closed is UI state, not a
  setting. Deleting a theme can be undone.
  **The guard**: `journeys/test_settings_ux.py` (full tier) uses every control on every Settings page by
  keyboard and pointer and requires that it stays within 2px and keeps focus, measured by the control's
  visible box (a text field's frame) and its place in the scrolled page. The only exemptions are the
  named-reason list `EXEMPT` there (Zoom, Font size, Layout: they restyle the window by design) and the
  look-only kinds (file and colour choosers, disabled controls). The settings row keeps its control at
  the top when its description follows its value (`valueDescription`).
- **Why**: The old 90% looked right, so it became 100%, and users get steps above and below it.
  A slider that rescales the page under its own thumb is unusable: the thumb runs away from the
  pointer. Zoom keys are expected of a desktop app.
- **Pinned by**: core/themes/zoom.test.ts; themes.test.ts :: applies the zoom under the base scale;
  core/stores/settings.test.ts; app/zoomCommands.test.ts; commands.test.ts; src/test/zoomKeys.test.tsx;
  vim.integration.test.tsx; AppearancePage.test.tsx; ThemeCards.test.tsx; shell.test.tsx (breakpoints at
  the base); SettingRow.test.tsx; journeys/test_settings_ux.py and the zoom journeys in
  test_appearance.py and test_layout.py (measured in layout px at any zoom).

---

### H19. Large attachments go to signal-cli by path (patch 0030)

- **Decision**: On the desktop (spawn mode) a file over 8 MiB is sent by path, not as one base64
  data URI. The shell stages it in `$XDG_RUNTIME_DIR/snowdrop/outgoing` (0700 and RAM-backed, the
  same checks as the signal-cli runtime dir; one 0700 folder of 128 random bits per file; files
  0600), the send carries that path, and the file is removed when the send answers, success or
  failure; the folder is swept at start and exit. `rpc_guard` accepts a path only for
  `attachment(s)`, and only a regular file the scratch module staged (`<root>/<32 hex>/<name>`, no
  links, no `..`): the webview can name no other file. With no RAM-backed folder nothing is staged
  and the file goes inline. The browser build, and an external daemon, keep data URIs and refuse a
  file over 14,000,000 bytes with a plain message, unless the backend reports patch level 30 or
  later (`largeRequests`), where the cap is the app's 100 MB. Patch 0030 makes signal-cli answer a
  refused request line with a JSON-RPC parse error (-32700) and keep running, and raises its string
  limit to 150,000,000.
- **Why**: A ~15 MB attachment's data URI passed signal-cli's 20,000,000-character JSON string
  limit; signal-cli treated the refusal as fatal and exited, so every send from ~15 MB to the
  100 MB cap crashed the backend (seen on the user's machine, 2026-12-14). Rejected: a bigger inline
  limit in the app alone (the crash is in signal-cli); temp files on disk (the RAM-only rule).
- **Pinned by**: src-tauri `attachment_scratch` and `rpc_guard` tests; SignalCliBackend.test.ts
  ("a big file"); attachmentScratch.test.ts; patch 0030's JsonRpcReaderTest; the daemon-tier
  journey sending a ~20 MB video.

---

## G. signal-cli patches and their wire rules

Patch numbers have been squashed and renumbered over time; the numbers in code refer to the
`history.N` version string. The Java suites live inside the patches and run with
`scripts/build-signal-cli.sh --test`; they are not part of Vitest.

### G1. Ordered catching-up signal

- **Rule**: The patched signal-cli announces `catchingUp` on the receive thread for each new
  connection (after its first read, before any envelope) and `caughtUp` when the queue drains. The app
  treats build 21 or later as having the signal and 23 or later as ordered.
- **Why**: Bug report: notification flood after waking from sleep.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: reports the catching-up signal only
  on build 21 or later; reports the ordered catching-up signal only on build 23 or later; maps a
  receiveCatchingUp SSE event to the catchingUp backend event, in order; still emits catchingUp at
  once, ahead of a held queue; a caughtUp from an earlier catch-up does not end a newer one.

### G2. Reading in Snowdrop syncs to the phone

- **Rule**: Reading sends `sendReceipt --sync-only` (new builds); an older build never gets a
  sync-only call, because it would send a real receipt.
- **Why**: Bug: the phone showed the messages as unread.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: asks signal-cli for syncOnly on a
  build with patch 0019; never sends a sync-only read to an older build; core/services/
  readSync.test.ts :: receipts off: sync-only, and an old signal-cli sends nothing at all.

### G3. A linked device does not blank your username

- **Rule**: A linked device's account-record re-upload leaves the username and username link as the
  primary wrote them.
- **Why**: User bug: the phone said "problem with your username".
- **Not pinned**: Java patch suite only; a case in the patch's Java tests would pin it (there is no
  Vitest-level test).

### G4. Attachment backfill timing

- **Rule**: A failed attachment download can be fetched again. Pointers are stored before download;
  backfill requests stay pending up to 3 minutes in signal-cli, past the UI's 2-minute wait, so Retry
  resends.
- **Why**: Bug reports.
- **Pinned by**: ui/features/chat/message/useAttachmentUrl.test.tsx (see D1 and D2);
  ui/features/chat/message/backfillTiming.test.ts (reads the patch's pending window and checks it is
  longer than the UI's 2 minutes and at most 10).
- **Not pinned**: nothing.

### G5. Attachment memory limits

- **Rule**: `getAttachment` streams into the JSON-RPC output; the heap cap is
  `-XX:MaxRAMPercentage=50`, not a fixed 1 GiB; temp files live in `<config>/snowdrop-tmp` (0700),
  never `/tmp`; periodic G1 cycles return idle memory; `MALLOC_ARENA_MAX=2` on Linux unless set.
- **Why**: User bug: large attachments ran the daemon out of memory; idle memory use.
- **Pinned by**: src-tauri/src/config.rs :: spawn_env_caps_malloc_arenas_on_linux_when_unset;
  spawn_env_never_overrides_an_existing_malloc_arena_max; spawn_env_is_a_no_op_off_linux;
  core/backend/signal-cli/launchFlags.test.ts (the patches set `-XX:MaxRAMPercentage=50` and a G1
  periodic interval, no `-Xmx`, and a private 0700 `snowdrop-tmp` temp folder for streamed
  attachments).
- **Not pinned**: the streaming itself (Java suite).

### G6. Stickers load on a real account

- **Rule**: `retrieveSticker` re-reads after a pack download (bounded retries without the patch);
  `installKnownStickerPack` installs by id and the key never crosses RPC; history stickers register
  uninstalled and unsynced.
- **Why**: Bug reports.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: retries once for a live sticker;
  registers a history sticker pack, then gives a pre-0016 daemon its second call; stays bounded and
  reports the first failure when the sticker never resolves; lists installed packs, drops the key,
  and leaves out uninstalled ones.

### G7. Custom emoji delivery

- **Rule**: Field 9000 is carried to the JSON-RPC envelope and its attachments are downloaded; the
  deferred backend forwards the emoji.
- **Why**: Bug report: custom emoji were never delivered (a missing forwarder).
- **Pinned by**: app/deferredBackend.test.ts :: passes every argument of every member through
  unchanged, and returns the result; exposes every ChatBackend member; core/backend/signal-cli/
  params.test.ts :: adds customEmoji as {name, attachment} pairs.
- **Not pinned**: the serialised-JSON behaviour lives in the Java patch suite.

### G8. Profile edit updates the storage-service record

- **Rule**: A profile edit updates the storage-service account record, and a stale remote record does
  not put the old name or photo back until the upload lands.
- **Why**: User bug.
- **Not pinned**: Java patch suite only; a Java test of the merge would pin it.

### G9. Phone-side answers reach Snowdrop

- **Rule**: Phone-side message-request answers and verifications reach Snowdrop; spam and
  block-and-spam are decoded; a group block applies locally only.
- **Why**: User request.
- **Pinned by**: core/services/syncedAnswers.test.ts (the TypeScript side).
- **Not pinned**: decoding in the Java patch suites.

---

## R. Data integrity and robustness

### R1. Never delete data on a wrong key or unreadable row

- **Rule**: Unreadable stored messages don't block writes; reading one message by id (`get`) treats an
  unreadable row as absent, as mutations and pages do, so an operation on it cannot throw (the same
  for a custom emoji image, and a new put replaces an unreadable one); an unreadable message whose
  plaintext expiry is past due is deleted with the next purge instead of staying forever (it would
  have been purged readable); unreadable outbox entries are skipped and
  kept; one outbox entry failing to restore doesn't stop the others. A send acknowledged but not
  stored retries the commit, then shows as sent under its real id and is never resent. A stored
  version of any saved data (settings, local state) that is not a whole number from 0 (-1e300, 1.5) is
  corrupt: a backup is kept and defaults are used, and the migration never loops on it.
- **Why**: Data safety.
- **Pinned by**: core/services/services.test.ts :: one outbox entry failing to restore does not stop
  the others; retries the commit, so a transient failure leaves a normal sent message; is shown as
  sent, never offered for resend, and is completed on the next start; is completed after a restart
  even when the repository could not take the sent state; core/persistence/keyValue.test.ts ::
  treats a stored version that is not a whole number from 0 as corrupt; treats a stored version far
  below zero as corrupt; core/persistence/IdbMessageRepository.integrity.test.ts :: get treats an
  unreadable row as absent instead of throwing; purges an unreadable row whose expiry is past due, and
  keeps one that is not due; core/persistence/emojiImages.test.ts :: replaces a row it cannot read
  instead of keeping it forever; core/persistence/* tests. The in-memory repository follows the same
  contract (core/persistence/MessageRepository.test.ts :: lists expired messages soonest first,
  whatever order they were stored in; lists imported timers oldest first, by seq; moves a message to
  the conversation its update names; counts a duplicate id in one backfill batch once when
  numbering).

### R2. Deleting a conversation

- **Rule**: Deleting a conversation removes queued sends and abandons in-flight ones; remotely deleted
  messages drop previews, custom emoji and failed recipients. A conversation gone for good also loses
  what the interface held for it: the open editor and parked edits, the reply and its kept quote,
  scroll position, unread marker and "scrolled up" flag (one list, `PER_CONVERSATION_STATE`, so a new
  per-chat map cannot be missed), and its unread count and read cursor. If the chat comes back, it
  opens clean.
- **Why**: Data safety; a deleted request reopened on an editor for a message that no longer existed.
- **Not pinned**: `gone` message ids are not cleared when the same id is stored again (no path stores
  a removed id again).
- **Pinned by**: core/stores/ui.test.ts :: loses all its per-conversation state, and the editor does
  not come back; closes an edit that is open in it; covers every per-conversation map the store has;
  core/stores/conversations.test.ts :: drops their unread and read cursors too;
  core/services/services.test.ts :: does not recreate a message in a conversation
  deleted while its send was in flight; core/domain/misc.test.ts :: a remote delete leaves no link
  preview, custom emoji or failed-recipient residue.

### R3. A failed delete for everyone restores the content

- **Rule**: A failed delete for everyone restores the content without resurrecting a reaction removed
  meanwhile.
- **Why**: Bug.
- **Pinned by**: core/services/services.test.ts :: a failed delete for everyone brings the content back
  and keeps what changed meanwhile; a failed delete does not bring back a reaction someone took back
  meanwhile.

### R4. Per-account local state

- **Rule**: Spaces, pins, notes and drafts persist per scope (`demo` or `signal-cli:<account>`);
  rebinding on account discovery merges anything done meanwhile under the pending placeholder (never
  from one real account into another: the new account loads its own data or defaults); legacy keys
  migrate once; switching
  account or daemon clears cached history first.
- **Why**: Bug: demo data appeared in a real account.
- **Pinned by**: app/dataScope.test.ts (all, including never carries one real account’s in-memory
  data into another real account); app/createSnowdrop.signalCli.test.ts (rebind cases);
  ui/features/settings/pages/ConnectionPage.test.tsx :: clears this computer’s cached history before
  reloading, with a note in the confirm dialog.

### R5. Reload waits for encrypted settings writes

- **Rule**: A reload after switching backend, naming an account or a reset waits for encrypted settings
  writes to finish.
- **Why**: Bug: the change that needed the reload was lost.
- **Pinned by**: app/createSnowdrop.test.ts :: waits for an asynchronously persisting store before
  reloading.

### R6. Event order

- **Rule**: Incoming events apply in order through two queues; read receipts go out in their own
  ordered chain; the initial sync waits at most 5 s for the contact refresh, and messages arriving
  meanwhile are applied after; `caughtUp` is stamped with its catch-up and queued behind earlier
  messages.
- **Why**: Bug: unread counts and previews were wrong after catch-up.
- **Pinned by**: core/services/eventPipeline.test.ts (all); core/services/checkpoint.test.ts (all
  four); app/createSnowdrop.faulty.test.ts :: keeps connecting while listContacts is slow, parking live
  messages and applying them once ready.

### R7. Confirm dialogs

- **Rule**: Confirm-and-run dialogs show busy, can't be dismissed while working, show a refusal inline,
  close once done, and focus Cancel for danger actions.
- **Why**: Consistency.
- **Pinned by**: ui/primitives/ConfirmDialog.test.tsx (all three).

### R8. Resource budgets

- **Rule**: History keeps at most 8 conversations' windows in memory; avatars and attachments stay
  within their budgets; typing no longer triggers a vault sync. A load that ends on a window nothing
  was ever loaded into (its chat was closed meanwhile) leaves no window behind, and one that resolves
  after its chat was closed and opened again is discarded too (load generations only go up).
- **Why**: Performance.
- **Pinned by**: core/services/services.test.ts :: closes the least-recently-opened conversation past
  the cap; a load that resolves after its conversation was closed and reopened is not current;
  core/stores/messages.test.ts :: leaves no stub window behind once the load that was in flight ends.
  The attachment budget as shipped is pinned (D8).
- **Not pinned**: the avatar budget as shipped (D6) and "typing never triggers a vault sync"; a Rust
  test counting syncs per typing event would pin the second.

### R9. Typing indicators

- **Rule**: Typing is throttled and expires after a TTL; it is cleared when the author's message lands;
  it is shown by first name, never yourself; not sent to a request or before the first privacy read.
- **Why**: Signal parity.
- **Pinned by**: core/stores/typing.test.ts (all five); core/services/services.test.ts :: throttles
  typing and honours the setting and guards; expires typing indicators and clears them when the
  author’s message lands; ui/features/chat/lib/lib.test.ts :: describes one, two and several typers by
  first name, never yourself.

### R10. A refused storage write is not silent

- **Rule**: When storage refuses a write (full, or blocked), what a flow waits for fails the flow:
  `admin.persist()` (and so a reload, Leave demo, Disconnect and sign-out) rejects, the dialog shows the
  error and the user stays where they are (V13); the encrypted desktop store's `flush()` rejects while a
  refused key has not been written again, and tells `createSnowdrop` as each write fails. An ordinary
  background write (settings, drafts, spaces, the boot-appearance mirror) that fails never breaks the
  change that caused it; the user is told once per session by a toast ("Couldn’t save your changes:
  storage is full or blocked.") and the change stays pending for the next flush. A flow that fails after
  `clearAccountData` stopped local-state persistence turns it back on (`admin.resumePersistence`), so
  a session the user stays in keeps saving; erase and quitting do not. A value written by an earlier
  version (plaintext) is removed from its old name only in the same step as its encrypted write, so a
  refused write keeps it and keeps `flush()` rejecting. Opening the persistence seam closes whatever
  it opened if the other half fails (no leaked database connection).
- **Why**: Bug: with storage full, Leave demo reloaded straight back into the demo with no word; a
  refused write while changing the theme threw out of the settings update.
- **Pinned by**: core/persistence/keyValue.test.ts :: when storage refuses a write (all four);
  core/persistence/hydratedKeyValue.test.ts :: when the underlying storage refuses a write (both);
  keeps a legacy plaintext value when its encrypted write is refused, and flush rejects; removes a
  legacy plaintext value once its encrypted write succeeded; app/persistence.test.ts :: closes the
  database it opened when hydrating the storage fails;
  app/createSnowdrop.test.ts :: when storage refuses writes (all five); ui/features/settings/pages/
  signOutFlow.test.ts :: turns persistence back on when a step after clearAccountData fails; stays in
  the app with an error when storage refuses the cleared choice; journeys/test_onboarding.py ::
  leaving_the_demo_with_storage_full_says_so.
  app/createSnowdrop.test.ts :: the exit flush swallows a refused write, keeps the change pending, and
  stores it once writes work.

### R11. Stored data is untrusted

- **Rule**: Parsers of stored blobs build their records from the stored keys so that a key
  `Object.prototype` already has (`constructor`, `toString`, `__proto__`) is an ordinary key even under
  the desktop webview's frozen prototype: one such plugin id used to throw out of `parseSettings` and
  drop every setting, the connection included. A stored theme id that is neither built in nor imported
  is the default theme in the store, so the Themes page shows its card as selected. Stored Custom CSS
  and imported theme CSS pass the T3 sanitiser again at load, so a blob from an older version or edited
  outside the app cannot bring back a remote fetch.
- **Why**: Bug reports; security design.
- **Pinned by**: core/stores/settings.test.ts :: stored data (all four); core/stores/local.test.ts ::
  parses keys that Object.prototype already has; core/stores/spaces.test.ts :: stored spaces;
  core/services/sentMarkers.test.ts :: reads stored keys that Object.prototype already has;
  core/services/historyImport.test.ts :: stored import state.

### R12. Reset all settings resets what it says

- **Rule**: Settings > Data & storage > Reset all settings resets the theme and appearance (theme, accent,
  layout, sizes, zoom, saturation, clock, home layout), keybinds, plugins, imported themes and
  Custom CSS. It keeps the privacy switches (typing indicators, read receipts, link previews, ...), the
  notification settings, the accessibility options (reduce motion, strong focus, large targets) and the
  connection, and its confirmation says "Your privacy, notification and accessibility settings are kept."
- **Why**: Bug: the switches a user had turned off so that nothing is sent about them came back on.
- **Pinned by**: core/stores/settings.test.ts :: reset; ui/features/settings/pages/DataPage.test.tsx ::
  says what is kept, and keeps the privacy and notification switches when it resets;
  journeys/test_dialogs.py :: reset_all_settings_keeps_the_privacy_switches_the_user_turned_off.

### R13. A listing never overwrites a newer local change

- **Rule**: A contact or group listing that was in flight when an event changed a conversation (a
  disappearing timer, a group's name or photo, a group left) does not put the older value back, and
  announces no conversation update carrying it. A listing or single-group reply from before a
  disconnect and reconnect is dropped. When a group re-list that an update needs fails, it is tried
  once more; if that fails too the groups are re-listed on next use and the update still leaves its
  line ("The group was updated."), and the event is acknowledged either way. A refresh of the contacts
  asked for by the same unknown sender, or the same unhandled sync type, happens at most once per ten
  minutes.
- **Why**: Bug: a timer set while the contact list loaded went back to off; a failed re-list lost a
  group update for good.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: listings that were in flight when
  an event landed (both), a group re-list that fails (all three), refreshes an unknown author or sync
  type triggers (all three); core/backend/signal-cli/directory.test.ts :: drops a single-group reply
  that was in flight across a reset.

### R14. An unreadable event, and a failed connect

- **Rule**: An event the adapter cannot read because of a bug of its own (not because the data is bad)
  is logged by the kind of failure only, never its message, and the resume position still moves on. A
  connect that fails leaves nothing of the attempt: no version-dependent features, no selected
  account, no queued work from it. A desktop stream that Rust reports as failed is stopped before
  Retry, so no event is delivered twice. A backend chunk that failed to load shows `error` and is
  imported again on the next connect. A send that fails for a recipient with neither a number nor an
  ACI is still reported, under an id no contact has (shown as an unknown contact); a failure or error
  kind named like an `Object.prototype` member (`constructor`) is "unknown" or `internal`.
- **Why**: Bug: every Retry after a refused event stream doubled every event; a failed chunk load
  left "connecting" forever.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: an event that cannot be read; a
  connect that fails; platform/tauri/TauriTransport.test.ts :: SignalCliBackend over the desktop transport; app/deferredBackend.test.ts
  :: an adapter that fails to load (all three); app/backends.test.ts :: connectBackend after a failed
  load; core/backend/signal-cli/params.test.ts :: recipientFailures (the last two); summariseReadReplies
  :: a receipt type named like an Object.prototype member; platform/tauri/TauriTransport.test.ts ::
  maps the error kind to internal, not to an Object.prototype member.

---

## A. Accessibility

### A1. The app's Reduce motion wins over the OS, both ways

- **Rule**: Settings > Accessibility > Reduce motion has three values (system, on, off). On stops
  all motion; Off keeps it even when the OS asks for less; system follows the OS. The rule lives in
  one place: `global.css` zeroes `animation-duration`, `transition-duration` and `transition-delay`
  (so third-party transitions such as the toasts' slide and fade stop too), and the duration tokens
  drop to 0 (`tokens.css`). A stylesheet that answers the OS preference puts
  `:root:not([data-reduced-motion='off'])` on every selector in its
  `@media (prefers-reduced-motion: reduce)` block, and also stops for `[data-reduced-motion='on']`
  (or is covered by the global block). The bare media query is never used.
- **Pinned by**: ui/styles/reducedMotion.test.ts (all);
  journeys/test_appearance.py::toast_does_not_move_with_reduce_motion_on,
  journeys/test_appearance.py::reduce_motion_on_leaves_no_element_with_a_transition.

### A2. Every new message is announced once, and by one region

- **Rule**: New messages are announced by `LiveAnnouncer` alone, batched (a burst is one line). Its
  two polite regions take turns: each announcement is written into the empty one while the other is
  cleared, so the region changes (empty to text) even when the words equal the last announcement
  (no timer between a clear and a set, which a single region would need, and which React batches
  away). The "N new messages" bar is an ordinary reachable control, not a live region, so its count
  changing does not speak again. The announcer follows the conversation whether or not the list is
  scrolled past the divider.
- **Pinned by**: ui/features/chat/list/LiveAnnouncer.test.tsx (all);
  ui/features/chat/list/NewMessagesBar.test.tsx (all);
  journeys/test_notifications.py::two_identical_messages_are_both_announced,
  journeys/test_notifications.py::a_burst_below_the_new_messages_bar_is_announced_once_or_twice.

### A3. A toggle says its state one way

- **Rule**: A button whose label changes with its state and says what pressing does (mute,
  chat-header search, member list and media panel buttons, a reaction pill's "React with this" /
  "Remove your reaction") has no `aria-pressed`. `IconButton` takes `labelSaysState` for this; a
  toggle whose label stays the same (the Emoji / My emoji switch, filter tags, "Pinned" entries) keeps
  `aria-pressed`.
- **Pinned by**: ui/primitives/IconButton.test.tsx (all); ui/features/sidebar/UserPanel.test.tsx ::
  has a mute button whose label says what it does; ui/features/chat/gallery/GalleryPanel.test.tsx ::
  has no aria-pressed on the header buttons whose label changes with their state;
  ui/features/chat/list/MessageList.test.tsx :: outlines own reactions and toggles on click.

### A4. Small ARIA rules

- **Rule**: Gallery tabs name `aria-controls` only on the tab whose panel is rendered. The emoji
  picker's "Emoji collection" switch is a `role="group"`. The shared confirm dialog is an
  `alertdialog` when it is `danger` (decided in the `Modal` primitive's `role`, not per caller) and a
  `dialog` otherwise. Left as they are: the composer's caret-only focus, `aria-modal` (Radix hides the
  rest), and no forced-colours rules, skip link or zoom shortcut.
- **Pinned by**: ui/features/chat/gallery/GalleryPanel.test.tsx :: opens from the header with four
  tabs; ui/primitives/EmojiPicker.test.tsx (all); ui/primitives/ConfirmDialog.test.tsx :: is an
  alertdialog when it asks about something destructive;
  journeys/test_dialogs.py::leave_group_asks_in_an_alertdialog.

---

## Shared logic

Places where two rules share logic that could drift apart. Each is covered by tests, but not by one
test across the implementations.

1. **Sidebar freeze and notification hold** (resolved): one tracker in `SyncService` now drives
   `session.catchingUp` and `session.notificationsHeld`, so they cannot end at different times
   (S2, N2). `historyImport` still reads `session.catchingUp` alone, which is now the same flag.
2. **"Is the user looking at this chat"** is written twice: `SyncService.isViewing` (auto-read) and
   `NotificationService` (suppress a notification). Both read window focus, the selected
   conversation and `scrolledUp`, which the list publishes using the half-page follow slack (C1).
   `useReadTracking` (C7) is a third expression (focus plus intersection).
3. **Follow slack**: `slackFor()` in `bottomPin.ts` is shared by the pin and Virtuoso's at-bottom
   threshold, but the jump pill (`useArrivalsBelow`), `scrolledUp`, read tracking and follow-own-send
   each consult "at bottom" separately. A test driving all of them from one scroll position would
   catch drift.
4. **Attention rule**: `attentionOf` (dots, collapsed sections, switcher space dot, mark-all-read),
   the `core/stores/views.ts` counts (badge, rail, tray), the sidebar model's collapsed visibility
   and keyboard walking. The tests compare them pairwise.
5. **Message actions**: `MESSAGE_ACTIONS` covers key, command, menu and hover bar, but some
   differences are intentional (Ctrl+Shift-delete, command-path edit re-check, Discard for failed
   sends). `SendService` re-checks the edit and delete windows after the UI gate.
6. **Edit and delete limits**: the window constants live in `domain/editing.ts`, but the 48 h
   incoming-edit drop is in `SyncService` and the delete window in `SendService` and
   `messageActions`.
7. **Message wording**: one `messageSummary` feeds notifications and the live announcer, but the
   sidebar preview goes through `ui/features/conversation/preview.ts` with its own author prefix,
   "You" and poll marker. Spoiler masking is tested in each place, and the text of the four surfaces
   is compared in `ui/features/chat/message/messageWording.test.tsx`.
8. **What a link is**: `ui/features/chat/lib/links.ts` (bare domains link), the composer's preview
   extraction (explicit http(s) only) and `link_preview.rs` (https only).
9. **Backfill timing across languages**: the UI waits about 2 minutes (`useAttachmentUrl`,
   `forward/media.ts`) while signal-cli keeps a request pending 3 minutes (patch); the "three
   outstanding" limit in `backfillGate` and the three concurrent avatar calls are separate
   constants.
10. **Close-to-tray default**: the TypeScript setting defaults to on, the Rust side to off until the
    frontend mirrors it (T10).
11. **Build thresholds**: `capabilities.ts` gates `catchingUpSignal` on build 21, `orderedCatchingUp`
    on build 23 and `deleteSync` on build 27; the numbers are the `history.N` version, so a re-squash
    that changes it changes the gating.
12. **Focus-on-open policy**: `focusTargets`, the Vim plugin's policy, the `focusComposerOnOpen`
    setting and each opener calling `openConversation`. A new opener that bypasses it skips the
    policy; no lint or test enumerates the openers.
13. **Phone-following settings**: `stores/privacy.ts`, `PhonePrivacyService`, `usePhoneSetting`,
    `PrivacyPage`, `BehaviourPage` and `ComposerLinkPreview` each handle "phone value not yet read".

## Conflicts checked

- **N8 and the in-app click test**: not a conflict. N8 is about the desktop adapter
  (`platform/tauri/notifications.ts`), which cannot report clicks and ignores `onClick`; the click
  to open a conversation was added and then reverted as not requested. The test
  `NotificationService.test.ts :: clicking focuses the window and opens the conversation in its
space` exercises the service's `onClick` hook, which the browser `Notification` adapter wires
  (`n.onclick`). If a future desktop adapter wires clicks, N8 and its docs must change together.
- **T10 close to tray**: the Rust default is off until `createSnowdrop` mirrors the TypeScript
  default (on) through `app_set_close_to_tray`; a close before that mirror quits instead of hiding.
- **N2 test title**: `the sidebar catch-up flag alone does not hold notifications (its ceiling is
shorter)` still passes but describes the old two-tracker design; the title should be updated.

- **Persistence, left as is**: a browser-killed IndexedDB connection (`terminated`) is only logged and
  not reopened (one window; a reload recovers), and `PendingOpsBuffer.restore()` does not re-apply the
  age and per-author limits (it restores only what the buffer itself saved).

## Not pinned yet

No test at all: G3, G8 (Java patch suite only; a Java test in the patch would pin each).

Pinned, but with a part that is not: S19, C2, C5, C7, C12, C13, C19, C25, M13, M15, M18, P4, P10,
P13, N1, N4, D9, T1, T4, T5, T6, T10, T11, T16, T18, V5, V10, H1, H3, H6, H7, G5, G7, G9, R8. What
is left needs real WebKitGTK behaviour, real input, the packaged app, Rust or the Java suites; the
entry says which.

## Next journeys

Behaviour that needs real layout, focus, timing or input. Not covered by any journey yet: C2 (not
reproducible in the runner, see its entry) and H1 (needs the packaged AppImage). Covered
in part: M15 in the narrow drawers (only a row archived under focus in the navigation drawer; the
member drawer and other things that leave are not covered).
