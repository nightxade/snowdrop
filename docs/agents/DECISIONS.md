# Decisions

The behaviour rules Snowdrop keeps: what a user can see or feel, and the tests that fail if it stops
being true. Code and commits cite the rule numbers, so never renumber. Internals are in
[ARCHITECTURE.md](ARCHITECTURE.md), shortcuts in [../KEYBOARD.md](../KEYBOARD.md).

- Change a rule only on purpose, and update its entry and test in the same commit.
- A bug that breaks a rule means its test was too weak: fix the test first, see it fail, then fix the code.
- A new rule gets an entry with its test, or says **Not pinned** and what would pin it.
- Test paths are relative to `src/`, except `src-tauri/` and `journeys/`.
- Unit tests (Vitest in happy-dom, `cargo test`) have no layout, real focus or real input. A rule that
  depends on layout, scrolling, focus, timing or input should also have a journey
  (`journeys/<file>::<journey>`, real WebKitGTK; see [Journeys](ARCHITECTURE.md#journeys)).

Areas: **S** sidebar, rail and switcher; **C** chat list and scrolling; **M** message actions and
keyboard; **P** composer; **N** notifications and catch-up; **D** media and avatars; **T** settings and
appearance; **V** privacy, requests and phone sync; **H** desktop shell and startup; **G** signal-cli
patches and wire rules; **R** data integrity; **A** accessibility.

## S. Sidebar, rail, spaces, switcher

### S1. Catch-up freeze

While Snowdrop catches up with the server queue, every row's preview reads "Loading…" and row order and
unread badges hold still for the whole catch-up, however long the pauses, then update at once. If the
first catch-up starts before any conversation loaded, the order freezes from the first ones that load,
not from an empty list. The hold belongs to the catch-up, not the list on screen: it survives the
sidebar moving into or out of the drawer and a row scrolling out and back, and nothing stays held
afterwards. The rail follows: space, folder and Home tiles do not light for what arrives while the held
list shows nothing new. The hold is only for what arrives live. What the user does applies at once: Pin,
Unpin, Archive, Unarchive and mute move rows (order and badges stay held), and Mark as read (chat menu,
space or folder, command, new-messages bar) clears held badges on rows and rail; later arrivals are held
again. A chat unarchived by an arrival is held like any arrival.

- **Why**: previews cycled through old messages on launch and after sleep; held own actions looked broken.
- **Pinned by**: ui/features/sidebar/ConversationList.catchUp.test.tsx :: freezes order, badges and
  previews while catching up, then updates at once; freezes the order from the first conversations that
  load during the very first catch-up; keeps the freeze when the list is unmounted and mounted again
  during the catch-up; applies what the user does here at once while catching up, and holds what arrives;
  ui/features/sidebar/ConversationList.collapsed.test.tsx :: holds still while catching up, then follows
  the live state; ui/features/rail/useUnread.catchUp.test.tsx (both); core/stores/session.test.ts ::
  badges held for a catch-up; journeys/test_catch_up.py :: catch_up_holds_the_sidebar,
  catch_up_keeps_the_order, catch_up_hold_survives_a_narrow_round_trip,
  rail_tile_stays_dark_while_the_catch_up_holds_a_new_message,
  mark_as_read_during_the_catch_up_clears_the_held_badge_at_once; journeys/test_sidebar.py ::
  archiving_a_chat_while_catching_up_takes_effect_at_once.

### S2. One catch-up tracker for the sidebar and the notification hold

One tracker sets the sidebar freeze (`session.catchingUp`) and the notification hold
(`session.notificationsHeld`), so they start and end together. A catch-up ends on the backend's
`caughtUp` (queued behind earlier messages), after a quiet period when the backend cannot say, or at a
ceiling: about 20 s, or 2 minutes with a backend that sends `catchingUp`. A failed start cannot leave the
sidebar on "Loading…".

- **Why**: two trackers let the sidebar unfreeze while notifications were still held.
- **Pinned by**: core/services/catchUp.test.ts :: with the capability the sidebar and the hold both last
  past the short ceiling, up to the long one; a capable backend that goes offline and comes back also
  gets the long ceiling, sidebar included; without the capability both end at the same short ceiling, as
  before; is strict, with the long ceiling, on a build that orders catchingUp, though the version is only
  known after connecting; describe "a failed start"; core/services/CatchUpTracker.test.ts :: ends on the
  backend caught-up signal; falls back to a quiet period when the backend never reports caught-up; a hard
  ceiling ends it even with a steady stream of messages; app/createSnowdrop.faulty.test.ts :: ends
  catching up only after every message delivered before caughtUp is stored;
  core/services/services.test.ts :: reports failed initial sync as an error state.

### S3. History import stays out of the sidebar

The background history import pauses while catching up and never touches notifications or the sidebar.
"Clear history" during an import ends that run (nothing more is written) and the next start begins from
scratch. A conversation whose page does not move back ends at once with a reported failure, never a loop;
one that keeps failing (3 tries in a run) is skipped, the run ends as failed saying how many chats could
not be imported, and `retry()` tries only what is not done.

- **Pinned by**: core/services/historyImport.test.ts :: pauses while catching up and resumes once it
  clears; does not touch stores other than session (no notifications, no sidebar churn); describe
  "reset() while a page is being fetched"; ends a conversation whose pages stop advancing with a reported
  failure, without looping; skips a conversation that keeps failing, imports the rest, and retries it on
  retry().

### S4. Combined Home list by default

Direct messages and groups share one "Conversations" section; Settings > Appearance > "Separate groups
and direct messages" restores the split.

- **Why**: user request.
- **Pinned by**: ui/features/sidebar/model.test.ts :: by default lists DMs and groups together, pinned
  first, each by recency; splits DMs and groups, each pinned first, keeping recency order and skipping
  archived.

### S5. Pinned rows lead their section

No separate Pinned section: pinned rows sit first in their section (in a space category too, in the
category's order among themselves), stay visible when it is collapsed, and carry a pin icon announced as
pinned.

- **Why**: user request.
- **Pinned by**: ui/features/sidebar/model.test.ts :: also shows the pinned rows of a collapsed section,
  even unselected and read; leads each category with its pinned rows, which stay visible when it is
  collapsed (S5); ui/features/sidebar/ConversationRow.pinned.test.tsx :: carries a decorative pin icon,
  and the row announces "pinned" instead; an unpinned row has neither; journeys/test_sidebar.py ::
  pinned_row_stays_when_its_category_collapses.

### S6. A collapsed section shows what its badges count

A collapsed section still shows the open chat, unread rows, marked-unread rows and muted rows that
mention you; muted unread rows hide. A hand-set unread mark shows even when muted (dot in muted style, no
count). One rule (`attentionOf`) drives row dots, collapsed sections, Alt+Shift+Up/Down, the switcher's
dots and Unread group, the space dot and mark-all-read.

- **Pinned by**: ui/features/sidebar/model.test.ts :: shows the open and unread rows of a collapsed
  section only; keeps in step with the row: a muted unread row hides, a marked-unread one and a muted
  mention show; muted conversations only count when they mention you;
  ui/features/sidebar/ConversationList.collapsed.test.tsx :: follows the row: muted unread hides, marked
  unread and muted mentions show; shows a mark set by hand on a muted chat, in the muted styling;
  core/stores/views.test.ts :: gives a muted chat no count and no dot, but keeps its mentions; shows a
  mark the user set by hand on a muted chat, with no count; lights the dot for a muted chat marked unread
  but adds no count; ui/features/switcher/model.test.ts :: puts a chat marked unread in the unread group
  with its dot, muted or not (S6).

### S7. Unread totals

Muted chats add only their mentions; a chat marked unread counts as one unless something in it is already
unread (muted: no count, dot only); archived chats add nothing. The same total feeds the badge, rail and
tray. A timed mute that ends re-takes the tray, taskbar and title count with no store change
(`UnreadSync`'s expiry timer). A draft keystroke or a pin never re-counts, and views carry no draft (read
`localSelectors.draft`), so typing does not recompute the sidebar. A message is counted once however
often its event is replayed, and a removal takes it off once.

- **Why**: Signal parity and user request.
- **Pinned by**: core/stores/views.test.ts :: adds up what the rows show: muted adds mentions only,
  marked adds one, archived nothing; nextMuteEnd; core/stores/conversations.test.ts :: counts nothing for
  an archived chat; counts a chat marked unread as one only when nothing in it is unread; counts the same
  message once, however often it is applied; counts a message again once it was removed and comes back;
  takes a removal off the badge once, however often it is applied; takes off a message counted by a
  recount (before this session), once; app/unreadSync.test.ts :: re-counts when the earliest mute ends,
  with no store change; re-arms to the new earliest end when the mutes change, and stops with none left;
  is cancelled on dispose; unreadInputsChanged :: ignores draft keystrokes but sees archive, mute and
  mark-unread changes; ui/features/sidebar/useSidebarModel.drafts.test.tsx.

### S8. Mark as unread

"Mark as unread" (conversation menu and palette) is local only and sends nothing; opening the chat or
marking it read clears it. On the open chat it holds until the reader interacts with it (first scroll,
key, typing or press inside, `useReleaseMarkedUnread`) or reopens it: a message arriving meanwhile
neither clears it nor is auto-read (`SyncService.isViewing`, `useReadTracking`); when the hold ends, what
arrived is read.

- **Why**: Signal Desktop parity.
- **Pinned by**: app/markUnread.test.tsx :: shows one menu item, whichever applies, flags the row and
  sends nothing; is cleared by opening the chat, and stays while the chat is open until it is reopened;
  lights the rail tile of its space; core/services/services.test.ts :: does not auto-read a chat the user
  marked unread, while it is open; ui/features/chat/useReleaseMarkedUnread.test.tsx;
  journeys/test_list.py :: marked_unread_open_chat_holds_until_the_reader_interacts,
  marked_unread_open_chat_is_cleared_by_reopening_it.

### S9. Mark all read covers archived chats

Mark all read in a space also clears archived chats; the item is offered only when a chat that counts is
unread.

- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/spaces/markSpaceRead.test.tsx :: clears every unread chat, archived ones too
  as Signal Desktop does, but is only offered for chats that count.

### S10. Archive

An "Archived chats" entry at the bottom of each list opens that space's archive, with a way back (the
entry takes focus again; if the last chat was unarchived from the view the entry is gone, so focus goes
to the list's first row, else its tab stop, else the shared fallback of M15, never the page). The open
archive survives the move into the drawer and back (S20). Archiving shows a toast with Undo that restores
chat and pin without opening it or moving focus; one toast stands for every chat archived while it shows
("N chats archived"), so Undo undoes exactly what it names. Archiving unpins; a new message unarchives
(pinned or muted or not; read-state changes and system lines do not). Archived chats add nothing to
counts. Archive is local only (signal-cli cannot write it). Chats archived on the phone start archived
unless Snowdrop already has local state for them.

- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/sidebar/ConversationList.archive.test.tsx; test/shell.test.tsx :: the archive
  view opened in the drawer is still open when the sidebar comes back; journeys/test_sidebar.py ::
  back_from_an_emptied_archive_keeps_focus_off_the_page,
  the_archive_view_survives_the_sidebar_moving_into_the_drawer_and_back; core/services/services.test.ts ::
  a new message brings an archived chat back to the list, pinned or muted or not; read state and system
  lines do not; seeds the phone archived flag for a conversation with no local state yet; never overrides
  local state already set for a conversation archived on the phone; core/stores/local.test.ts :: archiving
  unpins, pinning unarchives, and new activity unarchives only an archived chat.

### S11. Which chats are listed

Only chats with a real message are listed, as on the phone. A profile-sharing contact with no messages
gets no empty DM; history chats holding only system entries (joined Signal, safety number, profile
changes) are not listed; system lines never create or raise a chat; stale empty direct chats are dropped
unless open or holding history-only messages.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: never lists an empty profileSharing
  contact as a DM, however it got that flag; lists self, contacts and groups, and only shows a DM once it
  has activity; a timer change alone never announces (or lists) a DM with no other activity;
  core/services/ConversationDirectory.test.ts; core/services/services.test.ts :: drops an empty direct
  conversation, unless its messages are only in history or it is open;
  core/backend/signal-cli/history/archive.test.ts :: answers chatLatestMessageAt with undefined for a chat
  with only system entries.

### S12. Chat order

Chats sort by the newest real message's sent time (live or history archive, whichever is later); decrypt
failures, timer changes and other system lines do not raise a chat.

- **Pinned by**: core/backend/signal-cli/history/archive.test.ts :: answers chatLatestMessageAt with the
  newest real message's own dateSent, skipping a newer system entry; core/stores/conversations.test.ts ::
  keeps the newest activity when the backend re-sends a conversation.

### S13. Sidebar preview content

A preview is one line: author prefix in groups ("You" for your own), a poll's question with the chart
marker, labels for stickers, attachments, deleted messages and system lines. Spoilers are never revealed
in a preview, screen-reader announcement, reply quote or notification, and bidi controls in the body are
dropped there. Search and keyword alerts match text inside a spoiler (a hit can tell a word is there);
every snippet masks it.

- **Pinned by**: ui/features/conversation/preview.test.ts; ui/features/chat/list/LiveAnnouncer.test.tsx ::
  never reads a spoiler aloud; ui/features/chat/message/QuoteHeader.test.tsx :: never reveals a spoiler in
  the quoted text; core/services/NotificationService.test.ts :: hides text when previews are off and never
  reveals spoilers; ui/features/chat/message/messageWording.test.tsx (preview, notification, announcer and
  quote say the same); core/domain/segments.test.ts :: strips bidi controls from the body text.

### S14. Preview fallback after removal

When the previewed message is deleted (here or synced from the phone), expires or is purged, the next
newest takes over, or the preview clears. A preview that has moved on is untouched.

- **Pinned by**: core/services/eventPipeline.test.ts :: falls back when the newest message expires; falls
  back, then empties, as the newest messages are deleted for me; leaves the preview alone when a message
  other than the newest goes; core/services/deleteSync.test.ts :: removes a named message from the window,
  the repository and the sidebar preview.

### S15. Preview around your own send

A sync echo of an in-flight send does not take the preview. After a reply arrives during a send the
preview does not go back to your older message; a settled send hands the preview to the stored newest; a
message sent from the phone still moves it.

- **Pinned by**: core/services/sidebarPreviewOrder.test.ts.

### S15a. Preview follows your own edits and deletes

Editing or deleting for everyone the previewed message updates the preview at once; a failed edit or
delete that reverts the message reverts the preview, but only while it is still that message. Editing an
older message leaves it alone.

- **Pinned by**: core/services/sidebarPreviewOwnOps.test.ts.

### S16. Previews that are not messages

Message-request answers and profile-name lines never become a preview, live or after a relaunch. A pin
line may.

- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/timelineLines.test.ts :: keeps a request answer from becoming the preview,
  live and after a relaunch; keeps a profile-name line from becoming the preview; lets a pin line be the
  preview.

### S17. Message request rows

A request row reads "Message request" instead of its preview, the real preview once accepted, "Blocked" if
blocked. A stranger's typing replaces neither, and the chat shows none (Signal shows no typing from an
unaccepted chat).

- **Pinned by**: ui/features/sidebar/ConversationRow.request.test.tsx.

### S18. Keyboard row navigation

Alt+Up/Down walks the rendered sidebar rows, clamped at the ends (in the Archived view, the archive's
rows). Alt+Shift+Up/Down walks Home then spaces in rail order, wrapping and switching space, stopping only
at chats the row shows attention for (S6). Focus follows. During a held catch-up (S1) it goes by the real
unread state and order, not the held badges. A list that remounts after the keys landed (C11) hands focus
on itself, so a slow load is covered.

- **Why**: user request (keyboard-first).
- **Pinned by**: ui/features/sidebar/model.test.ts :: walks exactly the rendered rows and clamps at the
  ends; orders Home first, then spaces in rail order; wraps around, skips the current one and switches
  spaces; muted conversations only count when they mention you; test/shell.test.tsx :: Alt+↓ and
  Alt+Shift+↓ from the composer land on the new message list; Alt+Shift+↓ fires during a held catch-up and
  walks the real unread state, not the held badges; Alt+↓ from a sidebar row moves focus to the next row;
  app/App.test.tsx :: navigates by keyboard; ui/hooks/focusTargets.test.ts :: describe "while the new view
  settles"; ui/features/sidebar/ConversationList.archive.test.tsx :: Alt+Up/Down walk the archive rows
  while the archive is open, the list rows again after; journeys/test_keyboard.py ::
  alt_arrow_from_the_composer_into_a_new_chat, alt_arrow_into_a_slow_loading_chat;
  journeys/test_sidebar.py :: sidebar_keys_walk_on_from_a_click_and_from_keyboard_focus,
  archive_list_alt_arrows_stay_on_the_rows_shown.

### S19. Clicked conversation rows take focus (WebKitGTK)

Clicking a row focuses it. In Vim mode, opening a conversation retries focus for a few frames while the
list mounts and only targets rows inside the message scroller.

- **Why**: WebKitGTK does not focus an element on click.
- **Pinned by**: ui/hooks/focusTargets.test.ts :: retries a few frames before falling back, when the list
  has not rendered a row yet; a pointer open moves focus to the list once a policy is active;
  ui/features/sidebar/ConversationRow.focus.test.tsx; journeys/test_sidebar.py ::
  arrow_keys_step_from_the_clicked_row.
- **Not pinned**: a real WebKitGTK click that leaves a button unfocused (the journey runner's synthetic
  click focuses buttons itself; only the unit test sees a missing `focus()`).

### S20. Narrow-window navigation

Below 760 px the navigation is a drawer, open until a conversation is picked; picking the open one closes
it. Focus then goes to the message list as a keyboard open does (the composer with "Focus the message
box…" on, T7), not the menu button (`Drawer`'s `closeTarget`). Narrowing while focus is on a sidebar row
hands focus to the fallback, the composer (M15). Widening past 760 px closes the drawer, so narrowing
again never brings it back over the chat. Below 1100 px the member list is an overlay sheet that Esc
closes. Every breakpoint is measured on the page as laid out, so it follows Zoom (150% of 1000 px counts
as 667 px): stylesheets use root attributes (`:root[data-below-760]`, set by `useBreakpointAttributes`),
code uses `belowBreakpoint` / `useBelowBreakpoint`. Not `@container`: a container on `body` changed where
a chat opens. Search text in the chat's search panel and the open Archived view survive moving between
page, sheet and drawer. Picking a search result in the sheet closes it with focus on that message;
reopening search shows the same query and results.

- **Pinned by**: test/shell.test.tsx :: puts navigation in a drawer below 760px, open until a conversation
  is picked; navigation drawer: tapping the conversation that is already open closes it; navigation drawer
  across resizes; shows the member list as a modal sheet below 1100px; breakpoints follow the Zoom setting;
  ui/hooks/useMediaQuery.test.tsx :: belowBreakpoint; ui/features/chat/SearchSlot.test.tsx;
  journeys/test_sidebar.py :: navigation_drawer_does_not_come_back_on_narrowing,
  search_text_survives_narrowing_below_1100, search_text_survives_narrowing_below_760,
  drawer_pick_lands_on_the_message_list, drawer_pick_lands_on_the_composer_when_that_is_the_setting,
  narrowing_hides_the_focused_sidebar_row_and_focus_goes_to_the_composer,
  the_archive_view_survives_the_sidebar_moving_into_the_drawer_and_back,
  picking_a_search_result_in_the_narrow_sheet_closes_it_and_focuses_the_message;
  journeys/test_list.py :: scrolling_up_loads_older_messages_without_a_jump;
  journeys/test_appearance.py :: zoomed_header_buttons_stay_inside_the_window.
- **Not pinned**: the stylesheets' `data-below-*` rules (only 760 px shows in the zoom journey); a drawer
  left open while zooming.

### S21. Quick switcher

Mod+K opens it; prefixes `>` commands, `@` DMs, `#` groups, `*` spaces. An empty query shows unread chats
(mentions first; "unread" as in S6, marked-unread included) then recent ones by recency. Archived chats are
findable but rank after live ones of equal score and are hidden from empty lists; weak tail matches (under
40% of the best) are dropped. Enter opens the chat and focuses the message list (C11); Escape returns
focus.

- **Why**: user request.
- **Pinned by**: ui/features/switcher/model.test.ts; test/shell.test.tsx :: highlights matches, opens with
  Enter and focuses the message list; returns focus to where it was when dismissed;
  journeys/test_keyboard.py :: switcher_enter_into_a_new_chat, switcher_enter_into_a_slow_loading_chat.

### S22. Spaces and the rail

Spaces are per-account local state: demo spaces never appear in a real account, and a deleted space is not
re-seeded. A chat lives in at most one space, on every path: seeding (the first seed listing a chat keeps
it) and folding one scope's spaces into another (the scope's own placement wins). DMs show in Home even
when assigned, groups only when unassigned. Deleting a space returns its chats to Home and forgets its
open chat and archive view. Dragging onto a tile merges into a folder only over the middle half; dropping
a space on one already in its folder leaves the folder as it is. Dropping a chat on its own space (or a
Home chat on Home) changes nothing: it keeps its category, no toast. A deleted conversation (on the phone,
or a message request) loses its space and category, so counts match what is listed and a group that
messages again starts in Home. Moving a chat out and back puts it at the end of the first category. A
space's indicator, "Mark all as read" and the category-delete toast count only chats the sidebar lists.
Editing a space saves membership as a diff against what the dialog showed, so a chat filed elsewhere
meanwhile is not moved back. Accepted: removing a never-counted message after a restart still lowers the
unread count once (callers only remove counted or cursor-covered messages).

- **Pinned by**: app/createSnowdrop.signalCli.test.ts :: never shows the demo’s seeded spaces under a
  signal-cli scope; app/createSnowdrop.test.ts :: does not re-seed spaces the user deleted;
  core/stores/spaces.test.ts; core/stores/spaces.p4.test.ts; ui/features/rail/railDrop.test.ts;
  app/dataScope.test.ts; core/services/messageRequests.test.ts :: delete drops where the chat was filed,
  so a group that comes back starts in Home; core/stores/spaces.test.ts :: one placement per chat;
  core/stores/spaces.p4.test.ts :: dropping a space on one already in its folder;
  ui/features/spaces/useSpaceMenu.test.tsx :: moves a space one place along the rail, and the first cannot
  move up nor the last down; deleting a space; ui/features/rail/useUnread.test.tsx;
  ui/features/sidebar/CategoryHeaderMenu.test.tsx; ui/features/spaces/EditSpaceDialog.test.tsx;
  journeys/test_sidebar.py :: dropping_a_chat_on_its_own_space_leaves_it_in_its_category,
  dropping_a_group_on_home_while_already_in_home_does_nothing,
  delete_space_dialog_counts_only_the_chats_it_has.

### S23. Space tiles show unread and mention indicators

Space tiles show unread and mention indicators; muting a space keeps mentions only, and a chat in a muted
space is muted everywhere (rows, Next unread, notifications, switcher, rail). A chat's local entry is kept
even when set back to defaults: it means the user decided, so sync never lets the phone's archive flag
override it. Folding one scope's local data into another merges per field: the scope's own `archived`,
even false, wins; a pin or mute it left off is filled from the incoming side (so an explicit unmute loses
to an incoming mute: recorded, not changed). Deleting a message request forgets the chat's organisation
and unread reactions.

- **Pinned by**: app/App.test.tsx :: shows unread and mention indicators on space tiles; muting keeps
  mentions only; ui/features/switcher/model.test.ts :: shows only mentions for a muted space, as the rail
  does; ui/features/sidebar/ConversationRow.mutedSpace.test.tsx; core/stores/local.test.ts :: local
  organisation upkeep.

### S24. Sidebar footer and skeleton

The sidebar footer shows an unobtrusive indicator while history imports; list skeleton shimmer pauses off
screen (idle CPU). While the conversation list has not loaded the main pane is a quiet loading state (the
mark, no words); "Pick a conversation" appears only once the list is there, wide or narrow.

- **Pinned by**: ui/features/sidebar/UserPanel.test.tsx; ui/features/sidebar/ListSkeleton.test.tsx ::
  marks the shimmer off while not intersecting; ui/features/chat/list/HistorySkeleton.test.tsx;
  ui/features/chat/ChatColumn.loading.test.tsx.

### S25. The open chat and its space

A chat opens in the space it lives in (Home for a direct chat or unfiled group), from the Mentions inbox,
search, switcher or notification; a new group lives in Home and opens there even if made inside a space.
Moving the open chat to another space or out of its space keeps it open; going to where it now lives shows
it selected. Deleting the shown space keeps its open chat open, in Home and selected.

- **Pinned by**: app/openChatFollowsSpace.test.ts; journeys/test_sidebar.py ::
  mention_from_the_inbox_opens_the_chat_in_its_space,
  moving_the_open_chat_to_a_space_keeps_it_open_and_selected_there,
  deleting_the_viewed_space_keeps_its_open_chat_open_in_home; journeys/test_dialogs.py ::
  new_group_made_inside_a_space_opens_in_home.

### S26. A scrolled sidebar keeps the rows in view in place

When the list is scrolled down and rows come, go or move above the view, `scrollTop` follows in the same
frame (`useScrollAnchor`, a layout effect), so a click lands on the row it was aimed at. The shift most
rows in view share decides it (a chat jumping to the top does not drag the others); the first fully
visible row breaks a tie. At scrollTop 0 nothing is compensated, so a new top row shows. The user's own
changes (collapsing, opening the archive) are left alone, and keyboard focus still scrolls into view. The
drawer's list is the same list.

- **Pinned by**: ui/features/sidebar/useScrollAnchor.test.tsx; journeys/test_sidebar.py ::
  a_chat_jumping_to_the_top_leaves_the_rows_a_scrolled_sidebar_shows_in_place,
  a_chat_jumping_to_the_top_leaves_the_rows_the_drawer_shows_in_place.

## C. Chat list and scrolling

### C1. Only a reader at the end is followed

While the newest message is whole on screen (within `AT_END_PX`, the space under it), the list follows what
arrives. As soon as the reader's wheel, touch, key, scroll bar or jump moves any of it out of sight, nothing
moves them until they are back at the end, send, or press the jump pill: no arrival, no row changing height,
no growing composer. The virtualiser's at-bottom threshold is the same distance, as it scrolls to the end by
itself within it. "At the bottom" for the pill, reading and notifications is the pin, not the position.

A list that moved with no input from the reader still holds its end, up to half its height (at least 120 px)
away: an unexplained scroll (C3a) must not quietly end the following.

- **Why**: within half a page of the end, a message or a reaction used to pull the reader down (the user,
  2026-12-29).

- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: a reader who scrolls up past the space under
  the newest message is never moved; a reader who has left is not taken back by coming part of the way down,
  only by the end; a list that moved with no input from the reader still holds its end; the slack is half the
  visible height, and never less than the minimum; journeys/test_scrolling.py :: receive_while_scrolled_up;
  journeys/test_list.py :: a_reader_a_little_way_up_is_never_pulled_down,
  a_reader_who_goes_up_with_the_keys_is_never_pulled_down,
  a_message_out_of_sight_below_a_reader_a_little_way_up_is_unread, a_list_moved_by_nobody_still_follows.

### C2. Follow survives the list's own smooth scroll

While the list follows, only the reader scrolling up releases the pin, never the list's own smooth scroll.

- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: the list's own scrolling does not release the
  pin, however far the new row put the bottom; the reader scrolling up during a follow takes the pin away;
  a long jump up right after a follow began still releases the pin. The guard in `BottomPin.onScroll` is
  pinned only by these; the follow by journeys/test_scrolling.py :: receive_while_scrolled_up (journeys
  that need real smooth scroll run with `motion=True`).

### C3. Your own send scrolls into view at once

A message you send scrolls into view when its pending row appears, not after the network send, and does not
scroll again when the row settles. A list detached from the present is left alone (the composer jumps to
the present first). The send ends in view, above the composer, at any zoom, with a tall or growing draft,
and however slowly the send is answered. The gap under the newest message is always the footer's 20 px
(`scroll-padding-bottom` equals the footer). A list opened at its end keeps aiming at it until it gets
there.

Why the list code is as it is (keep it):

- Zoom is an html-level CSS `zoom`, and WebKitGTK then mixes zoomed rects with layout `scrollTop`, which
  made "scroll to the end" land short. So the scroller is un-zoomed (`zoom: 1 / --snowdrop-zoom`) and its
  rows, header and footer re-zoomed.
- A growing draft moves the viewport before Virtuoso measures it, so `scrollToBottom` re-aims for up to 12
  frames while pinned and short of the end (reader input cancels).
- Virtuoso rounds measured row heights, which leaves a long list short of its end, so `MessageList`
  measures rows exactly (`itemSize`).

- **Pinned by**: ui/features/chat/list/useFollowOwnSend.test.tsx; core/services/races.test.ts ::
  jumpToPresent during loadOlder still re-anchors, so a send is visible; journeys/test_send.py ::
  send_a_message, sending_zoomed_in_a_quarter_shows_the_message, sending_zoomed_in_by_half_shows_the_message,
  sending_zoomed_out_shows_the_message, a_tall_draft_under_a_list_at_its_end_keeps_the_end_in_view_and_sends,
  at_zoom_<n>_arrivals_and_a_send_end_on_the_newest_message (67 to 200 %),
  sending_after_many_two_line_messages_at_100_percent_ends_fully_in_view,
  a_chat_opened_again_ends_at_its_very_end, a_send_answered_after_a_second_still_shows_the_message,
  a_send_answered_within_the_follow_scroll_still_shows_the_message,
  sending_in_a_realistic_history_after_a_slow_answer_shows_the_message,
  sending_in_a_long_stored_chat_over_a_slow_answer_shows_the_message,
  answering_a_few_unread_messages_over_a_slow_answer_shows_the_message,
  sending_after_reading_up_the_list_and_wheeling_back_down_shows_the_message,
  a_slow_send_with_a_picture_shows_the_message, several_slow_sends_end_on_the_last,
  a_tall_draft_sent_over_a_slow_answer_shows_the_message, a_slow_reply_shows_the_message;
  journeys/test_daemon_sending.py ::
  sending_in_a_long_daemon_chat_shows_the_message_with_no_further_input; journeys/test_list.py ::
  sending_after_a_jump_far_back_shows_the_new_message; journeys/test_layout.py ::
  the_gap_under_the_newest_message_is_the_same_however_the_list_got_there.

### C3a. A list left short of its end is recorded (temporary diagnostic)

The list holds the end once it landed or was sent there (own send, followed arrival, jump to present,
opened at the end), until reader input, a press that scrolls up, or a deliberate move. Holding it and more
than 1 px short 400 ms after the last scroll or height change, it logs one `list-end-short` warning (`ui`
scope) with the last 30 events, at most one per 10 s. It scrolls nothing. Numbers and fixed words only.
`call-scrollTo`/`call-scrollBy` is a scroll some script asked for, `rows-changed` rows drawn anew.

- **Why**: a message sometimes ends up partly below the view, cause unknown (seen twice on 2026-12-29: 104 px
  with nothing arriving, 48 px at an arrival); correcting the position
  without knowing it was rejected. Remove `endWatch.ts`, `useEndWatch.ts` and their calls once found.
- **Pinned by**: ui/features/chat/list/endWatch.test.ts; journeys/test_scrolling.py ::
  a_list_left_short_of_its_end_is_recorded_once, the_record_says_when_rows_were_drawn_again,
  reading_and_a_normal_exchange_record_nothing.

### C4. Jump pill

"Jump to latest" shows as soon as someone else's message arrives below a scrolled-up reader, never for your
own send, never at the bottom, and hides on reaching the bottom or on a jump.

- **Why**: user request.
- **Pinned by**: ui/features/chat/list/useArrivalsBelow.test.tsx; ui/features/chat/list/JumpToPresent.test.tsx;
  journeys/test_scrolling.py :: receive_while_scrolled_up.

### C5. Bottom pin while rows settle

A list opened at the bottom stays pinned while images and fonts settle. One opened at the unread divider or
a jump target (C14) does not, even with its end near: until the reader moves it (wheel, touch, a key,
its scroll bar), reaches the very bottom or jumps there, it is held where it opened, is not "at the bottom"
for read tracking (C7), and requests no older page (C6), since a prepend would move the divider or target.
It re-pins when the composer grows only if it was holding the bottom.

- **Pinned by**: ui/features/chat/list/bottomPin.test.ts :: a list opened at the bottom holds it while rows
  settle; a list opened at the unread divider or a jump target does not; opened at the divider with its end
  near: settling rows do not pin it; a reader released from the divider follows if the end is on screen, and
  not if it is below; a list held at the divider is released by reaching the very bottom, or by a jump there; re-pins
  when the composer grows only if it was holding the bottom;
  ui/features/chat/list/MessageListWiring.test.tsx :: reports the reader moving the list;
  ui/features/chat/list/prefetch.test.ts :: defers the older page, rather than requesting it, while the list
  is held at the unread divider; journeys/test_list.py :: opened_at_the_bottom_stays_there,
  opened_at_the_unread_divider_is_not_pulled_down, opened_at_the_unread_divider_stays_when_older_history_loads,
  opened_at_the_unread_divider_stays_with_compact_rows,
  opened_at_a_short_unread_run_stays_when_older_history_loads,
  composer_growing_under_a_scrolled_up_reader_keeps_their_place.
- **Not pinned**: a late-loading image itself (demo images reserve their box; journeys grow a row instead).

### C6. History prefetch

Older pages (and newer ones after a jump) load when the rendered range is within 24 rows of the loaded
window's edge; never once history has run out or the window is anchored to the present.

- **Pinned by**: ui/features/chat/list/prefetch.test.ts; ui/features/chat/list/MessageList.test.tsx ::
  requests the next page before the reader reaches the physical top, coalescing repeat triggers;
  journeys/test_list.py :: scrolling_up_loads_older_messages_without_a_jump,
  newer_pages_load_while_scrolling_down_after_a_jump.

### C7. Read tracking

A chat is marked read only while its bottom is visible and the window is focused; arrivals while scrolled up
stay unread. A list that holds its end (C1) auto-reads an arrival (it is followed into view), but
already-unread messages wait until the newest is wholly on screen, measured on the newest row, not the scroll
end (footer and TUI padding are not messages). A reaction or vote on your own message is read only with the
chat on screen, and also waits for the newest message.

- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/list/useReadTracking.test.tsx; ui/features/chat/list/useReadTracking.test.tsx
  :: waits for the newest message to be on screen, not just for the list to hold its end;
  ui/features/chat/message/useHistoryRead.test.tsx :: waits for both focus and actual intersection, and
  ignores stale observer callbacks; journeys/test_scrolling.py :: scrolled_part_way_back_stays_unread,
  arrivals_while_the_window_is_away_stay_unread; journeys/test_appearance.py ::
  tui_opening_an_unread_chat_reads_it.
- **Not pinned**: real IntersectionObserver for history pages (useHistoryRead).

### C8. Unread divider and "N new messages" bar

The divider sits before the first unread message from others that is not deleted (none left, no divider),
ordered by arrival, not the sender's clock. It is snapshotted when the chat is selected
(`HistoryService.snapshotUnreadMarker`, not in the later `open` effect, else the list opens on the previous
visit's marker), so later auto-read does not move it. A message read on arrival (N4) starts no divider:
while the marker is at the newest message and nothing is unread it follows such arrivals
(`SyncService.followReadMarker`), and follows the user's own send too. Messages that arrive unread
(scrolled up, window hidden, covered by Settings or the photo viewer) get a divider above the first of them,
which stays while they are read. A catch-up replay into a chat viewed at the bottom is read on arrival with
no divider; a chat not viewed keeps its divider.

- **Why**: as in Discord and Signal Desktop, a message watched arriving is not "new".
- **Pinned by**: core/domain/groupMessages.test.ts :: places the new-messages divider before the first
  unread from others; orders the new-messages divider by arrival (seq), not the sender clock; puts the
  divider above the first unread message that is not deleted, or nowhere; core/stores/messages.test.ts ::
  moves the divider when the message it sits above is deleted, and drops it when none is left;
  core/services/services.test.ts :: snapshots the unread marker on open; core/services/readSync.test.ts ::
  a message read on arrival does not start a New divider: the marker follows it; a message that arrives
  unread keeps the marker, and what is read later does not move it; a reply read on arrival after your own
  message starts no New divider: the marker follows your send; a divider shown above unread messages stays
  where it is when you reply; messages replayed by a catch-up into the chat being viewed are read on
  arrival, with no divider; a chat not viewed keeps its divider;
  ui/features/chat/list/MessageListHooks.test.tsx :: reports a divider above the rendered range when its row
  is not mounted; ui/features/chat/lib/lib.test.ts :: counts a list sharing only a floating item as replaced;
  ui/features/chat/list/NewMessagesBar.test.tsx :: jumps to the divider when its count is pressed; is hidden
  while the divider is loaded and not above the view; Mark as read reads the chat and hides the bar, but
  keeps the divider marker where it was; brings the bar back for what arrives after Mark as read, and then
  jumps to the present; app/createSnowdrop.unreadMarker.test.ts; journeys/test_list.py ::
  opened_at_the_unread_divider_stays_when_older_history_loads; journeys/test_send.py ::
  a_chat_opened_again_ends_at_its_very_end.

### C9. Message grouping

Consecutive messages from one author within 7 minutes group; day dividers and system messages break groups;
replies get a full header.

- **Pinned by**: core/domain/groupMessages.test.ts.

### C10. Ordering by arrival

Messages are ordered by local arrival sequence, never by the sender's timestamp.

- **Why**: skewed sender clocks buried messages.
- **Pinned by**: core/stores/messages.test.ts :: orders by seq across pages and live appends; puts a
  backfilled page below everything stored, whatever the senders' clocks say;
  core/domain/groupMessages.test.ts :: orders the new-messages divider by arrival (seq), not the sender
  clock; core/stores/conversations.test.ts :: counts a message from a sender with a skewed clock;
  core/persistence/MessageRepository.test.ts :: backfills older history below existing seqs.

### C11. The tab stop follows the newest message

The list is one tab stop: the newest message when the chat opens, following newer ones until the user moves
it, never while that row has focus. Esc from the composer lands on the newest message. When a sent message
replaces its pending row, tab stop and focus move to the sent row (which stays on the page through the
swap, so focus never falls to the page). When the list remounts because its window was replaced (arrivals
into an empty chat, a jump outside the window, a reload) and focus in the list falls to the page, it goes to
the current row, else the scroller, for about 20 frames from the remount, never if focus is elsewhere.

- **Pinned by**: ui/features/chat/list/MessageList.test.tsx :: an untouched tab stop follows new messages,
  so focus() lands on the newest; a tab stop the user moved stays put when a new message arrives; the
  focused newest row keeps its marker when a new message arrives; focusLatest() always lands on the newest
  message and scrolls it into view; ui/features/chat/list/MessageList.sendSwap.test.tsx :: keeps the tab
  stop and focus on the message when its id changes; ui/features/chat/message/MessageItem.swap.test.tsx ::
  stays on the page with its focus until it is given the new id;
  ui/features/chat/list/MessageList.remountFocus.test.tsx; ui/plugins/vim/vim.integration.test.tsx ::
  returns to the newest message, not wherever the list was last left, when leaving an empty composer;
  journeys/test_keyboard.py :: alt_arrow_into_a_slow_loading_chat, esc_from_the_composer,
  esc_right_after_sending.

### C12. Current-message marker

The keyboard or Vim current message carries a visible marker (`data-current`), on the right row.

- **Why**: not `:focus-visible`, which WebKitGTK does not apply to programmatic focus.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: marks the current row with a stable data-current
  attribute, not the previous one; journeys/test_keyboard.py :: esc_from_the_composer,
  current_message_is_painted.
- **Not pinned**: how the marker looks (needs a screenshot comparison).

### C13. Hover and flash are exclusive across the list

A row scrolled out from under a still pointer never leaves a stale hover. Keyboard focus also activates a
row; a mouse click inside does not. The keyboard highlight goes out as soon as focus turns up elsewhere,
even when WebKitGTK moved it without a blur (a resize).

- **Pinned by**: journeys/test_list.py :: hover_follows_a_pointer_the_list_scrolls_under,
  one_row_flashes_after_a_jump; ui/features/chat/message/MessageItem.focusLoss.test.tsx :: goes out when
  focus turns up elsewhere without the row being blurred; ui/features/chat/list/rowState.test.tsx.
- **Not pinned**: WebKitGTK sends the leave only once the row leaves the page and returns.

### C14. Jump to a quoted, pinned or found message

Clicking a quote (or Enter on it) jumps to and focuses the original, and says so when it is not stored
locally. A second quick jump cancels the first pending focus; a stale failed jump never clears a newer one;
the flash timer is cleared on unmount. The jump re-aims until the target is on screen and still, and a target
not drawn yet is focused once it is, unless focus moved meanwhile.

- **Pinned by**: ui/features/chat/list/MessageList.test.tsx :: loads history around an old message and
  detaches from the present; a second quick "jump to" with focus cancels the first pending focus instead of
  landing on it; says so when the quoted message is not stored locally;
  ui/features/chat/list/MessageListHooks.test.tsx :: lets a stale request clear nothing once a newer target
  is set; releases the flash timer when the list unmounts; ui/features/chat/ChatController.test.ts.

**Search results follow the chat.** Chat search (Mod+F) re-searches when a loaded message is added, removed,
deleted or edited (not on receipts, status or reactions), with no skeleton: removed matches leave, new ones
join, the current result stays the same element. Pinned by ui/features/chat/header/SearchPanel.test.tsx ::
follows the store: a message deleted for everyone leaves the results, a new match joins them;
journeys/test_keyboard.py :: search_results_drop_a_message_deleted_for_everyone. Not pinned: a match outside
the loaded window stays listed until searched again.

**A jump target stays where the list opened.** A window opened around a target is held like the unread
divider (C5): no older page until the reader moves the list (a prepend moved the target off screen).
Pinned by ui/features/chat/list/MessageList.test.tsx :: a jump target stays where the list opened (C14);
journeys/test_list.py :: second_far_back_search_result_is_reached.

**What searches match**: the message as displayed, a mention as `@name` (with or without `@`; the result
marks the same text), ignoring case, diacritics and Unicode normal form, marking the original characters
(`core/domain/searchText.ts`). Pinned by core/domain/searchText.test.ts;
core/persistence/MessageRepository.test.ts; ui/features/search/model.test.ts; journeys/test_keyboard.py ::
search_finds_a_message_by_the_name_it_mentions.

**Search all chats (Mod+Shift+F)** matches chat names, archived included (marked "Archived", ranked after
live ones, S21). Message results are the 50 most recent by time sent, so the whole history is scanned, with
results streaming in. They follow live changes from the loaded stores, with one scan per query: a deleted,
expired or no-longer-matching result leaves (removals in chats nobody has open are noted in the `removals`
store), a new match joins in time order (cut to 50), a dropped one is not replaced until the query changes,
and the highlight moves to the next, else previous. Retyping the same query keeps the earlier results until
the new final list. A snippet never cuts a surrogate pair; a long unbroken query wraps in "No results for".
Pinned by ui/features/search/GlobalSearch.test.tsx; ui/features/search/model.test.ts :: followMemory, never
cuts a surrogate pair in half; core/stores/messages.test.ts :: remembers an id removed outside every loaded
window as gone; ui/features/switcher/model.test.ts :: searchConversations;
core/persistence/MessageRepository.test.ts :: orders matches across conversations by the time sent;
IdbMessageRepository.search.test.ts; journeys/test_dialogs.py ::
global_search_no_results_text_stays_inside_the_dialog.

**Chat search panel and focus**: a focused result that leaves hands focus to the next, else previous, else
the field, never the page (M15). The field takes focus when the user opens search, not on a remount between
page and sheet. A long query wraps in "No messages match". Opening another chat (sidebar, switcher, the open
chat deleted) closes the search and forgets the text, as Signal Desktop. The panel's chunk is preloaded when
idle, so the first Mod+F keeps the keys typed after it. Pinned by ui/features/chat/header/SearchPanel.test.tsx;
ui/features/chat/SearchSlot.preload.test.tsx; src/test/shell.test.tsx :: the chat search closes when another
chat opens; journeys/test_keyboard.py :: search_result_with_focus_that_leaves_hands_focus_on,
search_no_match_text_stays_inside_the_panel; journeys/test_sidebar.py ::
narrowing_with_search_open_keeps_focus_in_the_composer.

**The Pinned messages list follows the chat the same way** (`header/chatSignature.ts`): while open, unpinned,
deleted or expired messages leave and new pins join, with no skeleton. Pinned by
ui/features/chat/header/PinnedPopover.test.tsx; journeys/test_keyboard.py ::
pinned_list_drops_a_message_deleted_for_everyone. Not pinned: messages outside the loaded window stay until
reopened.

### C15. Dates follow the system locale

Day dividers, timestamps, relative dates and gallery months use the system locale; clock times follow the
12/24 h setting. Relative times refresh when the window regains focus.

- **Why**: user request.
- **Pinned by**: core/domain/misc.test.ts :: orders dates by the locale, not always day-first; formats 12/24h
  clocks; core/domain/gallery.test.ts :: words month headings in the given locale; ui/hooks/useNow.test.tsx ::
  catches up when the window gets focus.

### C16. Jumbo emoji

Emoji-only messages render large; only digits, `#` or `*` do not; text-presentation symbols only with the
emoji selector; keycaps and flags do; a custom emoji counts as one unit. (`JUMBO_GRAPHEME` has no
lookbehind: JavaScriptCore mishandles it after a surrogate pair.)

- **Pinned by**: ui/features/chat/message/MessageBody.test.tsx :: detects emoji-only messages for jumbo
  display; never shows digits, # or * large on their own, but does show keycaps and flags; does not show
  text-presentation symbols large unless they carry the emoji selector; counts a resolvable custom emoji as
  one unit for jumbo display; journeys/test_list.py :: jumbo_exceptions_and_inline_custom_emoji,
  jumbo_emoji_are_shown_large.
- **Not pinned**: a lone custom emoji (jumbo) in real layout.

### C17. Links

http(s) URLs link safely. Bare domains link (https, text as typed) as in Signal Desktop; balanced closing
brackets stay in the address, prose brackets don't; emails, IPs, file names and non-http schemes do not link;
a domain split by a custom emoji, mention or formatting does not link; links stop at bidi controls and drop
trailing curly quotes, CJK punctuation and ellipsis; a link in a hidden spoiler is unreachable until
revealed.

- **Pinned by**: ui/features/chat/lib/links.test.ts; ui/features/chat/message/MessageBody.test.tsx :: links
  bare domains and keeps balanced brackets, leaving prose brackets outside; never links a domain split by a
  custom emoji or by formatting; keeps a link inside a hidden spoiler out of reach until the spoiler is
  revealed.

### C18. Spoilers

Hidden until clicked or revealed from the keyboard, also inside or across monospace (where a mention reads
"@name"). Hidden text cannot be selected, so a drag-copy does not carry it. "Copy message text" and "Copy as
Markdown" are the user's explicit choice and keep it. Previews, announcements, quotes and notifications never
reveal (S13).

- **Pinned by**: ui/features/chat/message/MessageBody.test.tsx :: hides spoilers until activated by click;
  reveals spoilers from the keyboard; MessageBody under monospace.

### C19. Stickers

The image alone at 120 px (bubble up to 160 px), fixed-size placeholder, no hover zoom; falls back to the
history backup image, then an emoji chip; previews, notifications and quotes say "Sticker"; clicking opens
the pack dialog.

- **Why**: user requests (120 px, no hover zoom).
- **Pinned by**: ui/features/chat/message/StickerBubble.test.tsx; ui/features/conversation/preview.test.ts ::
  describes a sticker, with its emoji when known; core/services/NotificationService.test.ts :: summarises a
  sticker, with its emoji when known.
- **Not pinned**: the 120 px size and no hover zoom (a journey measuring the sticker would).

### C20. Link preview cards

Received previews are cards only when the URL is in the text and http(s). The domain label drops "www.";
wide images go full width, near-square become a thumbnail. In an unaccepted request the card is inert (no
link, no image fetch).

- **Pinned by**: ui/features/chat/message/LinkPreviewCard.test.tsx;
  ui/features/chat/message/messageRequestMedia.test.tsx :: shows the card without a link and without
  fetching its image.

### C21. Delivery marks

Own messages show sent, delivered and read marks; a group row shows the highest status any recipient reached;
failed sends show none; read marks are hidden when the phone has read receipts off; Message details lists
read by, delivered to, sent to and not delivered to.

- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: shows an accessible mark after the
  timestamp, reflecting the message status; shows no status mark for a failed send; is hidden when Settings →
  Privacy → "Show read receipts" is off; ui/features/chat/message/MessageDetails.test.tsx;
  core/services/services.test.ts :: a group row shows "read" once any one recipient has;
  core/stores/privacy.test.ts :: hides read marks while the phone has read receipts off.

### C22. Pending messages

Muted text and a "Sending" clock, not 60% opacity (low-opacity text failed contrast).

- **Pinned by**: ui/features/chat/message/MessageItem.pending.test.tsx; journeys/test_list.py ::
  pending_message_is_muted_with_a_clock.

### C23. Disappearing timers

Incoming timers start when read (at the phone's read time for a read sync, never from the future); outgoing
at send time, not acknowledgement; unread messages never expire; purges recur after startup. A message goes
at its own time: the purge is also scheduled for the earliest `expiresAt` stored, re-armed after each purge
and when an earlier one appears, with the 30 s beat as backstop. History never shows a message already past
expiry (page reads and archive backfill leave it out and have it purged). A purge handles every due message
(500 at a time, yielding), skips one whose delete fails without stopping the rest, and always remembers the
purged, so the archive never brings them back. Row countdowns follow the minute clock (read timers do not).
Stopping sync (sign-out, account switch) ends a purge in flight: nothing more is purged or armed.

- **Why**: Signal parity.
- **Pinned by**: core/services/activity.test.ts :: starts it when the phone reads the message; counts the
  timer from the phone’s read time, so a long-due message goes at once; is the conversation’s timer when the
  send goes out, not when it is acknowledged; purges on schedule long after the connection finished starting;
  core/services/ExpiryService.test.ts :: purges a message with a timer longer than the beat at its time, not
  at a later beat; does not re-arm a timer when stopped during a purge; purges nothing once stopped, whatever
  was in flight; arms the next expiry found in the repository after a purge; tombstones the messages purged
  before one whose delete fails, and skips that one this beat; purges every due message on a beat, in
  batches; core/persistence/MessageRepository.test.ts :: reports the earliest expiry of any stored message;
  core/services/services.test.ts :: never shows a message already past its expiry, and has it purged; never
  shows a backfilled message already past its expiry, and has it purged;
  ui/features/chat/message/MessageMeta.test.tsx :: a disappearing countdown follows the clock, a read-timer
  one does not; journeys/test_expiry.py :: a_message_with_a_long_timer_goes_when_its_time_is_up (slow tier).

### C24. Unread reactions and votes

Others' reactions and poll votes on your messages are unread news, never a message; reading the chat sends a
sync-only read for each target. One that beat its message (synced from the phone, or a send not yet
acknowledged) counts as news when the message turns up; a poll vote or end that beat its poll does the same.

- **Why**: Signal parity.
- **Pinned by**: core/services/activity.test.ts :: reads a reaction at once while the chat is on screen, and
  syncs it as a read of the target; sends the reaction sync next to the receipts for unread messages, never
  as a receipt; only counts someone else’s reaction to the user’s own message, once per emoji; reads a vote at
  once on screen, and syncs it as a read of the poll; keeps a vote unread while away, and never counts it as
  a message; counts a reaction that beat the acknowledgement of a send as news, like a synced send.

### C25. A reader's place holds while rows above change size

A scrolled-up reader stays on the message being read when rows above change size (reaction, edit, delete,
history skeleton giving way): the first message in view keeps its distance from the top
(`list/readingAnchor.ts`). It does nothing while the reader scrolls (a scroll event within 100 ms; its own
correction's scroll event does not count), while older history is prepended (C6), for a list pinned to the
bottom (C1, C5) or held at the divider or a jump target.

- **Why**: the virtualiser only compensates while the reader is scrolling up.
- **Pinned by**: ui/features/chat/list/readingAnchor.test.ts; journeys/test_list.py ::
  reaction_on_a_message_above_the_view_does_not_move_the_reader,
  composer_growing_under_a_scrolled_up_reader_keeps_their_place.
- **Not pinned**: a list held at the divider or a jump target is left to C5, so a row above changing size
  there still moves the view.

## M. Message actions and keyboard

### M1. One permission table

One pure rule set (`messagePermissions` / `MESSAGE_ACTIONS`) gates every action for the key handler,
command handler, context menu, hover bar and ArrowUp. Reply needs a chat you can write in; Edit is hidden
on failed or pending messages; failed sends offer only Retry and Discard. Actions that send something
(React, Edit, Pin and Unpin, Delete for everyone, admin delete) follow `canCompose` (accepted, not blocked,
not a group you left, not an announcement group you cannot write in) on every surface; Copy, Delete for me,
Message details, Forward and Reply where allowed stay. Forward stays in a blocked chat (it sends
elsewhere) and is off in a request (media is held back).

**Nothing is sent into a chat that cannot be sent to** (`sendRefusal`): every `SendService` path into a
conversation (message, sticker, poll, Retry, Send anyway, edit, reaction, pin, both deletes for everyone,
vote, end poll, a change queued on a sending message) asks at the moment of sending. Sends and Retry reject
with a user error saying why (the failed message stays failed); others return false (`failed` for a vote)
and change nothing. A message request is not refused: writing accepts it, and its author may still end
their own poll. In such a chat a failed message loses Retry and Review safety number but keeps Delete
(unblocking brings them back), and ending your own poll goes; what closes is in M15. The disappearing timer
and group edits (`updateConversation`) are refused in a blocked chat or left group (`changeRefusal`;
announcement-only does not refuse them), the timer control is disabled, and a change that gets through
toasts the refusal's words.

- **Why**: surfaces disagreed; Retry, an open editor and a delete question sent into a chat blocked on the
  phone meanwhile.
- **Pinned by**: core/domain/messageActions.test.ts :: offers no sending action where the chat cannot send;
  what stays and what goes where the chat cannot be sent to; ui/features/chat/message/actions.test.tsx ::
  drives the menu from the table entry, not from its own gate; a blocked chat keeps Forward (it sends
  elsewhere) but offers nothing that sends into it, nor Retry;
  ui/features/chat/message/MessageItem.rules.test.tsx :: offers reply from the key, the menu and the bar
  where there is a composer; does not edit a failed message from the key either (the menu never offered it);
  ui/features/chat/message/MessageItem.refusals.test.tsx :: offers no reaction, edit, pin or delete for
  everyone where you cannot send; core/services/sendRefusal.test.ts; core/services/sendRefusal.test.ts ::
  refuses a disappearing-messages change in a blocked chat and in a group that was left; lets a member
  change the details of an announcement group whose details every member may edit;
  ui/features/chat/message/MessageItem.blocked.test.tsx :: a failed message loses Retry and Review safety
  number, keeps Delete; unblocking brings them back; ui/features/conversation/timerRefusal.test.tsx;
  journeys/test_dialogs.py :: a_group_you_left_offers_no_sending_actions_on_a_message,
  a_failed_send_offers_no_retry_once_the_chat_is_blocked.

### M2. Edit limits

Own messages with text: editable within 24 hours, up to 10 edits; note-to-self exempt; stickers, polls and
voice messages are not. The editor keeps its text and says why when refused; the Edit button disappears when
the window closes with the row on screen. E on a message that cannot be edited toasts why ("Messages can
only be edited for 24 hours.", "This message can't be edited.", "You can't edit messages in this chat.")
and types nothing into the composer. The inline editor compares with the message as it is now (another
device may have edited it): different text is sent, equal text closes without sending. Incoming edits to
messages older than 48 hours are dropped.

- **Why**: Signal parity.
- **Pinned by**: core/domain/editing.test.ts; ui/features/chat/message/MessageItem.rules.test.tsx :: stops
  offering Edit in the bar once the window closes while the row is on screen; says why when Edit is pressed
  on a stale row, and does not open the editor; core/services/services.test.ts :: refuses an edit once the
  24 hour window has closed; drops an edit that reaches the server more than 48 hours after its message;
  ui/features/chat/message/MessageItem.refusals.test.tsx :: says why E does nothing on your own message past
  the window, and types nothing; ui/features/chat/message/MessageEditor.test.tsx :: compares with the message
  as it is now; closes without sending when the text equals the message as it is now;
  journeys/test_keyboard.py :: an_edit_saved_after_another_device_edited_the_message_is_sent.

### M3. Delete

Delete for everyone only within 24 hours (never in note-to-self). Delete on your own message deletes for
everyone, on another's deletes for you; it asks first with the destructive button focused. Only Ctrl+Shift
(Cmd+Shift) skips the question: Ctrl+Shift+Delete (read from that key press, so a clicked row works) and the
hover bar's quick delete, shown while Ctrl+Shift is held and kept across messages. Shift alone never skips,
and Backspace deletes nothing (it stays the row's key, so nothing is typed). The menu's Delete always asks.
Deleting for yourself an unread message also takes it off the unread count.

- **Why**: a message was deleted for everyone by accident; one modifier and a text-editing key were too easy.
- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: Delete asks first, with the destructive
  button focused so Enter confirms; Ctrl+Shift+Delete on a focused row deletes without asking, though no
  hover bar is listening for the keys; Shift+Delete alone asks first; Backspace no longer deletes; shows the
  trash button only while Ctrl+Shift is held; ui/features/chat/message/MessageItem.rules.test.tsx :: offers
  delete for everyone only for 24 hours, where recipients still accept it;
  ui/features/chat/message/useQuickDeleteHeld.test.tsx; core/services/deleteSync.test.ts :: takes a deleted
  unread message off the unread count, so reading the chat leaves none behind; journeys/test_delete.py ::
  quick_delete_across_messages, quick_delete_on_a_message_focused_by_click, shift_delete_asks_first.

**A deleted message stays deleted**: one deleted for everyone takes no later reaction or pin (nor edit or
vote). Pinned by core/services/services.test.ts :: ignores a reaction or a pin that arrives after the
message was deleted for everyone.

**A quote of a deleted message** shows "This message was deleted." with the author, even if the reply stored
the text first; resolved at render from loaded messages (one outside the window keeps its stored text until
loaded). Pinned by ui/features/chat/message/MessageItem.refusals.test.tsx :: a quote of a message deleted
for everyone.

### M4. Failed and unconfirmed sends

A failed send says "Failed to send" with Retry and Discard. A send that timed out or whose answer could not
be read (the adapter says `maybe-sent` for any failure after a mutating request went out, except an explicit
error reply), or that quit cut off, is "May have sent" (`sendUnconfirmed`) with "Send again" and a warning on every retry
surface, its outbox entry kept. Retry is single-flight.

- **Why**: never double-send silently.
- **A change made while still sending**: if the send fails nothing went out: a delete discards the message
  (no row, outbox entry, failure dialog or safety-number prompt), an edit rewrites what a retry sends, a
  reaction is dropped. Once the real id arrives, queued changes join the order and follow-up rules of M19, so
  a failing queued edit never undoes a later one.
- **A send the outbox refused to store**: the optimistic row goes, the error is reported and thrown (the
  composer restores the draft, P5), and the preview moves off it. Discarding it, or deleting its chat, while
  it is being written leaves nothing stored.
- **Not done**: a react, edit or delete on a pending row in the instant between the backend's answer and the
  row becoming real returns false and does nothing.
- **A storage failure never contradicts the chat**: if the failure or Retry state cannot be recorded, the
  chat's state wins, the write error is reported and `send()` never rejects for it; the safety-number dialog
  still opens.
- **A send cut off by a crash**: the row is marked when the backend call starts (`Message.sendStarted`), so a
  marked row found after restart is "May have sent"; one that never reached the backend is a plain failure;
  an acknowledged one (sent marker) is finished as sent.
- **A chat deleted or blocked mid-send**: a deleted chat's send reports no safety-number stop and leaves
  nothing in stores or repository, even during its commit. Block and group-left are checked again right before
  the backend call: a chat blocked meanwhile is not sent to and the message stays failed with the reason.
- **Pinned by**: core/services/sendRaces.test.ts :: describe "changes made on a message that was still
  sending"; describe "recording a failed send when storage fails"; describe "a chat deleted while its send is
  on its way"; describe "a chat blocked while a send is being staged"; describe "a send cut off by a crash";
  describe "a send acknowledged but not recorded, finished after a restart"; core/services/races.test.ts ::
  describe "staging a send"; describe "the sidebar preview after an unsent message goes"; two overlapping
  retry() calls send exactly once; core/services/services.test.ts :: changes queued on a message whose send
  then fails; a send that timed out is marked unconfirmed, and a retry clears that; marks a send aborted by
  shutdown as unconfirmed, not as a plain failure; ui/features/chat/message/MessageNotes.test.tsx;
  app/DesktopBootedApp.quit.test.tsx :: records "may have sent" before the exit flush writes the repository;
  core/backend/signal-cli/rpc.test.ts :: says a mutating call whose reply cannot be decoded or validated may
  have been carried out; keeps an explicit JSON-RPC error reply to a mutating call not-sent;
  core/backend/signal-cli/SignalCliBackend.test.ts :: a send whose reply cannot be read;
  journeys/test_delete.py :: deleting_a_message_that_is_sending_discards_it_when_the_send_fails.

### M5. Forward

In the menu and on Ctrl/Cmd+Shift+S for the focused message. Up to five chats; an edit step only for a single
text message; carries text, styles, attachments, stickers and link previews, drops quotes, reactions and edit
history. Polls, deleted, system, empty, view-once and unsent or failed own messages are not forwardable;
stickers and voice messages are not editable. Each attachment is voice or not on its own. Forwarding to a
request accepts it (with a warning); oversize or empty files are refused before sending.

- **Chats that become unavailable** (left, blocked, announcement-only) show as such in the footer and are
  re-checked at send (`forwardToTarget`): skipped and named in the toast; if nothing went, the dialog stays.
  A picked chat always comes off again; a chat archived meanwhile stays pickable.
- **Counted only when sent**: a refused send is reported, Send retries only those chats and replaces the
  failed message rather than adding one (which until then has its own Retry); "May have sent" counts as sent
  (M4).
- **Changes meanwhile**: the text and link preview follow the message until the user changes them (only the
  user's changes are held). A message deleted for everyone or expired closes the dialog with "This message was
  deleted" (M15); nothing deleted is forwarded.
- Clicking a row picks it and leaves focus in the search field (the shared `CommandPalette` list).
- **Why**: Signal Desktop parity.
- **Pinned by**: core/domain/forward.test.ts; core/domain/forward.test.ts :: refuses view-once messages;
  ui/features/forward/model.test.ts (marks each attachment as a voice message on its own; puts only the
  user's changes on top of the message as it is now), media.test.ts and send.test.ts (does not count a send
  the network refuses; sending the item again from the dialog replaces the failed message; counts a sticker
  the network refuses as not sent too); ui/features/forward/ForwardDialog.test.tsx;
  ui/primitives/CommandPalette.test.tsx; ui/features/chat/message/MessageItem.forward.test.tsx;
  journeys/test_dialogs.py :: forward_closes_when_its_message_is_deleted_for_everyone,
  forward_does_not_send_to_a_group_left_after_it_was_picked,
  forward_can_unpick_a_chat_that_became_unavailable,
  forward_search_keeps_taking_typing_after_a_chat_is_clicked.

### M6. Message request actions

Until a request is accepted you cannot reply, react, pin, vote or forward; the author can still end their own
poll (not in a blocked chat, M1).

- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/message/messageRequestActions.test.ts;
  ui/features/chat/message/actions.test.tsx :: offers no reply, react or forward in a message request.

### M7. Pins

Pin and Unpin always ask first ("Pin message"/"Unpin message" with the message and "Everyone in the chat will
see this message pinned/unpinned") from the menu, touch sheet, `chat.message.pin` and Vim's `p`; no modifier
skips it. The question closes if the chat can no longer be sent into, the message is deleted, or it is already
in the asked state. The timeline says "You pinned a message" / "{name} pinned a message" with "Go to
message"; unpinning writes nothing. If the pinned message is gone the button says "Message no longer
available" (`aria-disabled`, so focus stays) and does nothing.

- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/timelineLines.test.ts; ui/features/chat/list/SystemRow.test.tsx :: has a
  keyboard-reachable Go to message button that reveals the pinned message; says the message is no longer
  available, and goes nowhere, when it has been purged; says so when the pinned message in view is deleted for
  everyone; ui/features/chat/message/MessageItem.test.tsx :: <MessageItem /> pin and unpin;
  ui/features/chat/message/actions.test.tsx :: pin and unpin only ask;
  ui/plugins/vim/vim.integration.test.tsx :: p asks before pinning.

### M8. Default shortcuts

The defaults are those in [../KEYBOARD.md](../KEYBOARD.md), all rebindable. Mod+F searches the chat and
Mod+Shift+F all chats (the reverse of Signal Desktop, so existing bindings don't move). In a keybind recorder
Tab, Shift+Tab or Esc cancels (Tab still moves focus) and Backspace/Delete removes. It refuses, with a message
under the row, unmodified Enter, Space and printable keys (Shift alone does not count: buttons and typing
would break) and bare arrows, Home, End, PageUp, PageDown and Esc (lists, menus and dialogs need them); any
modifier, Shift included, allows the latter, and F1 to F12 stay allowed. A command's own default is exempt.
Vim's keys are a key layer, not bindings.

- **Why**: user request; the Mod+F deviation was decided explicitly.
- **Pinned by**: core/commands/commands.test.ts :: parses every default keybind; binds each default to the keys
  docs/KEYBOARD.md lists, and lists nothing else; ui/features/search/GlobalSearch.test.tsx :: opens from
  Mod+Shift+F with focus in the field, and leaves Mod+F for the chat;
  ui/features/newChat/NewMessageDialog.test.tsx :: opens from Ctrl+N; ui/features/settings/keybinds/record.test.ts;
  ui/features/settings/keybinds/record.test.ts :: rejects unmodified navigation keys and Escape, except a
  command's own default; ui/features/settings/keybinds/KeybindRecorder.test.tsx :: lets Tab move focus on,
  ending the recording without a binding; lets Shift+Tab move focus back, ending the recording without a
  binding; journeys/test_dialogs.py :: the_shortcut_recorder_refuses_a_plain_enter_key.

### M9. Message-list keys

Up and Down move between messages; selecting that way (arrows, j/k) shows no hover bar (pointer, Enter or +
do). Enter steps into a message (Tab reaches its controls, hover bar first), Esc steps out; R replies, E
edits, + or = reacts; Shift+F10, Menu key and Mod+Enter open the menu; Esc in a reaction picker returns to
the message (or to the bar button that opened it). If the message you stepped into is deleted for everyone,
focus goes back to the row, only if it was in the row or picker; an open inline editor closes with a "This
message was deleted" toast (P4). When the focused message scrolls out of the rendered range, the scroller
takes focus (unless focus went elsewhere) and arrows continue from there. A row is an article labelled by
author and time. R, E, +, =, Delete and Backspace are always the row's: a refused action still consumes the
key and never types into the composer. Picking the emoji you already reacted with removes your reaction.

- **Why**: user request (keyboard-first).
- **Pinned by**: ui/features/chat/message/MessageItem.test.tsx :: a row only selected from the keyboard shows
  no hover bar; Enter brings it, Esc takes it away; is an article labelled by author and time, described by its
  body; keeps inner controls out of the tab order until the row is entered; R replies, E edits; + opens the
  reaction picker; Esc closes a picker opened with + onto the message; one opened from the bar button returns
  to that button; keeps focus on the row when the message is deleted for everyone while it is stepped into, and
  leaves it alone after a click elsewhere; ui/features/chat/message/MessageItem.refusals.test.tsx :: keeps R,
  Delete and + from falling through to the composer when they are refused; describe "picking the emoji you
  reacted with"; ui/primitives/menuKeys.test.tsx (journeys cannot tell, since WebKitGTK turns Shift+F10 and
  Menu into `contextmenu` itself); journeys/test_keyboard.py :: reply_then_edit,
  enter_steps_into_a_message_and_escape_out, message_menu_keys_open_the_menu,
  reaction_picker_esc_returns_to_the_message, page_up_keeps_focus_on_the_list,
  remote_delete_of_the_message_you_stepped_into_keeps_focus, picking_the_emoji_you_reacted_with_removes_it;
  journeys/test_delete.py :: edit_closes_when_its_message_is_deleted_on_another_device.

### M10. Vim mode is opt-in

Off by default with default keys; disabling it restores default behaviour completely. An intro toast shows
once, also not again after Reset to defaults in the plugin's settings.

- **Why**: user request.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: is off by default and the app keeps its default
  keys; restores default behaviour completely when disabled; shows a one-time intro toast;
  journeys/test_dialogs.py :: resetting_vim_settings_does_not_bring_the_intro_toast_back.

### M11. Vim: opening a conversation never lands in the composer

Every open path (sidebar click, J/K, ]u, gt, switcher, notification) lands on the message list; "Focus the
message box" and type-to-focus are ignored; only i, a, I, A, gi focus the composer. Saving or cancelling an edit, `dd` (the message before the deleted one) and the
search panel's close button (`ChatController.focusAfterPanel`) also go to the list, and the list stands in for
the composer in M15's fallback. With the navigation keys off and modal editing on, type-to-focus stays: a
typed letter goes to the composer, switching a Normal-mode composer to Insert at the end of the draft first
(never overwriting under the block). Outside Vim mode nothing changes.

- **Why**: user request.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: a sidebar click with the composer focused lands on
  the message list, not the composer; J/K from the list lands on the list; J/K from a sidebar row steps from
  the open conversation and lands on the list; i focuses the composer from a sidebar row; gi focuses the composer with the caret at the end of the
  draft, from anywhere; outside Vim mode, a sidebar click leaves focus on the clicked row; outside Vim mode,
  type-to-focus still sends a stray letter to the composer; with only the composer half on, a letter typed from
  the list opens a Normal-mode composer in Insert mode at the end of the draft; ui/hooks/focusTargets.test.ts;
  ui/features/chat/message/MessageEditor.test.tsx :: is the message list, not the composer, with Vim
  navigation on (M11); journeys/test_vim.py :: vim_every_open_path_lands_on_the_list,
  vim_modal_editing_alone_keeps_the_draft_when_typing_from_the_list,
  vim_dd_lands_on_the_list_after_deleting_the_newest_message, vim_search_close_button_lands_on_the_list,
  vim_edit_ends_on_the_message_list.

### M11a. Vim: keys that lead elsewhere work from any control

J, K, ]u, [u, gt and gT work wherever focus is outside a text field: also on a space's tile or a sidebar row, where
focus is left in a space with no chat open. With no chat open, next/previous unread starts in the space on screen.

- **Why**: user request.
- **Pinned by**: ui/features/sidebar/model.test.ts; journeys/test_vim.py :: vim_leaves_a_space_where_no_chat_is_open.

### M11b. Scrolling and jumping by key

Ctrl+D/U scroll exactly half a page; focus follows without scrolling, so a message taller than that is passed, not
returned to. gg goes to the first stored message without loading those in between (`HistoryService.firstMessage`);
zz, zt and zb scroll the focused message to the middle, top and bottom.

- **Pinned by**: journeys/test_vim.py :: vim_half_pages_go_past_messages_taller_than_that,
  vim_gg_goes_to_the_first_message_at_once, vim_scroll_keys_move_the_list_and_keep_a_message_focused.

### M12. Vim: Esc returns to the message list

From a sidebar row, rail tile, header button or empty text field, Esc focuses the list. A non-empty field
clears first (not the search panel's: it owns Esc and closes, M15); with no conversation it blurs. In the
composer's Normal mode Esc leaves as P1 says; the first Esc in Insert never marks read. The app's own Esc comes
first: the inline editor (even emptied) cancels the edit, and a voice recording is stopped wherever focus is.

- **Pinned by**: ui/plugins/vim/VimController.test.ts :: runs FocusMessages on Esc from an empty input field;
  leaves Esc to a non-empty input field; blurs to the document body when no conversation is open; leaves Esc to
  what the app marked as owning it; ui/plugins/vim/vim.integration.test.tsx :: keeps Escape-marks-read for
  Normal mode on an empty draft, and returns to the messages; ui/hooks/textSurfaces.test.ts :: describeFocus
  escapeOwned; journeys/test_vim.py :: vim_escape_returns_to_the_list,
  vim_escape_in_an_emptied_message_editor_cancels_the_edit, vim_escape_stops_a_voice_recording.

### M13. Vim: composer

Modal editing is an option of the plugin, off by default: then the composer is as without Vim mode (Esc leaves
it for the list), only `I`, `A` and `gi` place the caret, and neither help nor intro toast speaks of its modes.
With it on: starts in Insert mode (setting); suggestions only in Insert; IME input in Normal switches to Insert as one
undo step; the Normal/Visual caret is an always-visible block (hollow when unfocused); a mode pill, accessible
description and the TUI status line show the mode; the mode survives a voice recording. In Normal, Enter sends
and Shift+Enter adds a line before the cursor character (one undo step, stays Normal), whatever the send-key
setting (the swap is for Insert).

- **Why**: user request.
- **Pinned by**: ui/plugins/vim/vim.integration.test.tsx :: describe "Vim mode: the composer without modal
  editing (the default)"; journeys/test_vim.py :: vim_leaves_the_composer_as_it_is_until_that_is_switched_on;
  ui/plugins/vim/vim.integration.test.tsx :: starts in Insert mode; turns IME input in Normal
  mode into one Insert change; enters Insert mode on the IME keydown (keyCode 229) before compositionstart;
  shows a block in an empty composer; turns hollow while the composer is unfocused; shows its NORMAL/INSERT
  mode on the TUI shell status line; sends on Enter and makes a new line on Shift+Enter in Normal mode,
  whatever the send key; ui/plugins/vim/caret/caretCell.test.ts;
  ui/features/chat/composer/Composer.voice.test.tsx :: keeps key layers (Vim mode) attached to the text field
  across a recording; ui/plugins/vim/engine/engine.test.ts :: makes a new line on Shift+Enter in Normal mode,
  sending nothing and staying put; journeys/test_vim.py :: vim_composer_modes_and_caret,
  vim_mode_shows_on_the_tui_status_line, vim_normal_mode_enter_sends_and_shift_enter_makes_a_new_line,
  vim_normal_mode_enter_sends_whatever_the_send_key_setting.
- **Not pinned**: IME input in WebKitGTK (the runner cannot compose).

### M14. Vim counts and sequences

`5j`, `3J`, `d2w` work; a sequence waits for the timeout (default 1000 ms); Esc clears it; counts on app keys
run one after another; Space and Enter are never swallowed on buttons; letters are inert in plain inputs. In
the composer's Normal mode the leader runs leader sequences even when it is `;` or `,`, if nothing is pending
(no operator, count, register or find); such a leader no longer repeats a find (the setting's help says so).

- **Why**: user request.
- **Pinned by**: ui/plugins/vim/VimController.test.ts; core/commands/keyLayer.test.ts;
  ui/plugins/vim/vim.integration.test.tsx :: clears a pending sequence with Esc and drops it after the timeout;
  never blocks Space or Enter on a focused button; ui/plugins/vim/VimController.test.ts :: the leader in the
  composer's Normal mode; journeys/test_vim.py ::
  vim_semicolon_leader_opens_settings_from_the_composers_normal_mode.

### M15. Dialogs return focus to their opener

One mechanism returns focus when a Modal, full-screen dialog, drawer or lightbox closes. A dialog replaced by
another keeps the chain's opener. The fallback (`fallbackFocus` in `primitives/openerFocus.tsx`) is what had
focus before a palette or menu, then the menu trigger, then the composer; it applies whenever the opener is
gone and focus is on the body, nothing or inside the closing dialog. Focus the user put elsewhere is never
taken, and focus never ends on the page body. Vim navigation: the message list replaces the composer (M11).

**Dialogs that close by themselves** when their subject or permission goes, with focus handed on:
delete-for-everyone and Message details of a message deleted meanwhile; in a chat that stops taking sends
(blocked, left): delete-for-everyone, end-poll, reaction picker, Safety Number Changes and the inline editor
(they do not return on unblock); the end-poll question when the poll was ended elsewhere; group dialogs (Edit,
Add members, Permissions, Group link, member actions) after you lose the right, with a toast ("You can no
longer change this group." / "You are no longer in this group."); member-action questions (M17).
A read-only dialog stays; leaving from the Leave dialog closes without notice.

**Other closes.** Hidden-header dialogs have no invisible Close; a drawer takes one Esc from any descendant. A
panel closed by its shortcut with focus inside hands on as its own close does (search to the composer, wide
member column to its header toggle). Back from Archived chats (S10) goes to its entry, else first row, tab
stop, fallback.

**A focused thing that leaves hands focus on** (`useHandOffRow` / `useHandOffWhenGone`; the message list by
data, `neighbourOf`): next row, else previous, else the list's tab stop, else the fallback. Same when a pane
leaves: the open chat deleted on the phone is unselected, the sidebar goes into the drawer below 760 px (S20),
Settings' nav narrows (focus to the page heading). A row's menu counts as the row (acting once it closes); a
thing remounted (row refiled, rail tile into a folder, folder collapsed) gets focus back; a deleted category
hands to the next header, else previous, else tab stop. While a drawer is open the fallback stays inside it.

**Surfaces opened from a message row are the row's** (`PortalOwnerProvider`, `usePortalOwnerAttrs`): menus,
pickers and popovers hand focus as the row would when it goes; a dialog opened from it does the same on close
(`heirOfGoneRow`).

**Bottom of the chat replaced** (`ConversationArea`): a request bar button taken away goes to the composer if
one shows, else the list; a composer replaced by a notice or bar goes to the list, not the bar's buttons (a
stray Enter must not answer). Deleting a request from its bar goes to the neighbouring conversation row.
Popovers opened from the composer (sticker, emoji, "More options", via `aria-controls`) count as the composer.

**Behind an open modal** the fallback stays inside the topmost layer (`topLayer`), and a closing dialog never
moves focus already in another open dialog. Unblocking in Settings hands on within the list, else the empty
state.

**Working controls keep focus.** Accept/Unblock that finish late take focus only if focus is still on the bar's
button (or nowhere) and the same chat is open (`focusComposerIfLeftHere`). `Button busy` uses
`aria-disabled`/`aria-busy`, never `disabled` (WebKit drops focus); a button or switch made inert by its own
action stays focusable until focus leaves (`useSoftDisabled`). A saving field is `readOnly` with `aria-busy`
(`TextInput busy`), never `disabled`, after failure too.

**Particular cases.**

- Connection banner Retry: back to the previous focus, else composer.
- Mini player closing: to the note's row, else composer.
- Custom emoji card after "Add to my emoji": the card itself.
- Toasts (Alt+T, `primitives/toastFocus.ts`): Esc returns to where focus was; a gone toast hands to the next,
  else back; leaving any other way stays where it went. The fallback is never a left toast.
- Next/previous space by key (`followSpaceFocus`): sidebar focus to the new list's tab stop, rail focus to the
  new tile; elsewhere stays.
- Settings controls that go (`settings/keepFocusOnPage.ts`): nearest remaining (row anchor, same kind, DOM
  order).
- A member menu's Profile item moves focus into the card (`afterMenusClosed`).
- Search panel: Esc anywhere closes it, also from the message Enter moved focus to; then composer (list in Vim).
- A global shortcut with a menu open closes the menu first, then runs (`primitives/menuClose.ts`,
  `shell/useKeyboard.ts`). Behind a Modal, full-screen dialog or lightbox no global shortcut runs
  (`primitives/modalOpen.ts`); drawers and popovers do not count.
- A removed reaction pill hands to the next, else previous pill, else the row.
- The hover bar stays while focus is inside it; if it goes, focus goes to the row.
- A dialog opened from a menu item returns to what the menu was opened from (`primitives/menuReturn.ts`).
- A message row is not rebuilt across 760 px (its `ContextMenu` is only `disabled` on touch), so a photo viewer
  and focus survive.
- Settings search below 760 px keeps the field on screen, results under it.
- A search field with text takes Esc first (`data-owns-escape`); the next Esc closes the dialog.
- A full-screen dialog closes only by Esc or its buttons (not the 8 px TUI margin); lightbox and drawers close
  on outside click.
- Closing Settings narrow with no chat open: the header's navigation button.
- **Why**: focus was being lost to the page body.
- **Not pinned**: drawers in real WebKitGTK. The restore fallbacks overlap, so the replaced-dialog journey fails
  only when the whole restore breaks.
- **Pinned by**: ui/features/shell/ModalHost.focus.test.tsx; ui/features/shell/ModalHost.suspense.test.tsx;
  ui/features/shell/ToastFocus.test.tsx; ui/primitives/Modal.test.tsx; ui/primitives/Modal.test.tsx :: describe
  "the layer that owns focus"; modalDialogOpen; fallbackFocus behind an open modal dialog; when its opener went
  with it, falls back to what had focus before, then to the composer; a popover whose trigger is removed under it
  hands focus to the fallback; when its opener went with it, leaves focus where the user put it; lands on the
  header button that opens the navigation, never the page; ui/primitives/Button.test.tsx;
  ui/primitives/primitives.test.tsx :: TextInput busy; ui/primitives/menuReturn.test.tsx;
  ui/primitives/menuReturn.test.tsx :: forgets what a menu was opened from once the menu closes;
  ui/primitives/menuClose.test.tsx; ui/primitives/SearchInput.dialog.test.tsx :: clears a field that holds text
  first, and only the next Escape closes; stays open when the page beside it is clicked;
  core/commands/commands.test.ts :: hands a matched command to the context's defer;
  ui/hooks/useHandOffWhenGone.test.tsx; ui/hooks/useHandOffWhenGone.test.tsx :: a row whose menu had focus; a
  thing that stays but is mounted anew; ui/hooks/focusTargets.test.ts :: describe "followSpaceFocus";
  test/shell.test.tsx :: panels closed by their shortcut keep focus; Alt+Up/Down, Ctrl+Shift+M, Ctrl+K and
  Ctrl+F do nothing behind Settings; they work again once it closes;
  ui/features/sidebar/ConversationList.archive.test.tsx; ui/features/chat/list/MessageList.rowGone.test.tsx;
  ui/features/chat/ConnectionBanner.test.tsx :: hands focus on, never to the page, when Retry is taken away;
  ui/features/chat/ConversationArea.blocked.test.tsx;
  ui/features/chat/ConversationArea.blocked.test.tsx :: hands focus on, not to the page, when the chat is
  blocked under an open sticker picker; ui/features/chat/voice/MiniPlayer.test.tsx :: hands focus to the
  note’s own message row; hands focus to the composer when the note’s row is not on the page; leaves focus the
  user put elsewhere alone; ui/features/chat/message/CustomEmojiCard.test.tsx :: keeps focus on the card when
  the button that had it goes (M15); keeps focus on the card when the rename form is added from its button
  (M15); ui/features/chat/message/MessageItem.poll.test.tsx :: closes the end question when the poll was ended
  elsewhere, and does not bring it back; ui/features/chat/message/MessageItem.test.tsx :: closes the delete
  confirmation when the message is deleted for everyone meanwhile; closes Message details when the message is
  deleted for everyone meanwhile; ui/features/chat/message/MessageItem.blocked.test.tsx;
  ui/features/chat/message/Reactions.test.tsx; ui/features/chat/message/MessageItem.refusals.test.tsx :: the
  hover bar while focus is inside it; ui/features/chat/request/MessageRequestBar.test.tsx :: an Accept that
  finishes after the user has moved on takes no focus; what had focus at the bottom of the chat is replaced;
  ui/features/groups/groups.test.tsx :: describe "a form that is working keeps focus (M15)"; a group dialog
  whose action became impossible; ui/features/settings/pages/ProfilePage.test.tsx :: keeps focus in the field
  while it saves and after it fails; ui/features/settings/pages/BlockedList.test.tsx :: unblocking inside an
  open dialog; ui/features/settings/keepFocusOnPage.test.tsx;
  ui/features/settings/SettingsOverlay.search.test.tsx :: keeps the field and its focus, with the results as the
  screen below it.
- **Journeys**: journeys/test_dialogs.py :: reset_all_keybinds_keeps_focus_off_the_page,
  saving_the_profile_keeps_focus_off_the_page, resetting_plugin_settings_keeps_focus_off_the_page,
  dialog_closing_over_two_drawers_keeps_focus_in_the_top_one, dialog_returns_focus_to_its_button,
  replaced_dialog_returns_focus_to_the_first_opener, palette_command_dialog_returns_focus_to_what_had_it,
  alt_arrow_in_settings_leaves_the_open_chat, settings_nav_item_with_focus_hides_when_the_window_narrows,
  request_answered_on_the_phone_under_an_open_dialog, dialogs_of_a_message_close_when_it_is_deleted_for_everyone,
  request_accepted_on_the_phone_under_its_focused_accept_button,
  request_blocked_on_the_phone_under_its_focused_block_button, edit_closes_when_the_chat_is_blocked_on_the_phone,
  delete_for_everyone_question_closes_when_the_chat_is_blocked_on_the_phone,
  reaction_picker_closes_when_the_chat_is_blocked_on_the_phone,
  accepting_a_request_then_opening_another_chat_does_not_take_focus,
  deleting_a_request_from_its_bar_keeps_focus_off_the_page, group_made_admin_only_under_a_focused_composer,
  group_left_on_another_device_under_a_focused_composer, chat_blocked_on_the_phone_under_a_focused_composer,
  chat_blocked_on_the_phone_under_an_open_sticker_picker, marking_verified_keeps_focus_in_the_safety_number_dialog,
  unblocking_in_settings_keeps_focus_inside_settings, edit_group_closes_when_you_lose_the_right_to_change_it,
  leave_group_closes_when_you_already_left_on_the_phone, new_group_failing_to_create_keeps_focus_in_the_dialog,
  edit_group_failing_to_save_keeps_focus_in_the_dialog, my_profile_failing_to_save_keeps_focus_in_settings,
  closing_the_mini_player_keeps_focus_off_the_page, adding_a_received_emoji_keeps_focus_off_the_page,
  a_keybind_reset_or_conflict_prompt_hands_focus_to_the_recorder,
  a_member_menus_profile_item_moves_focus_into_the_card,
  dialog_opened_over_a_dropdown_menu_leaves_no_menu_open_behind_focus,
  a_shortcut_pressed_with_a_dropdown_menu_open_closes_it_and_acts, message_menu_dialog_returns_focus_to_the_message,
  photo_viewer_stays_open_when_the_window_narrows_below_760,
  a_focused_message_keeps_focus_when_the_window_narrows_below_760,
  typing_in_the_settings_search_of_a_narrow_window_keeps_the_field, esc_in_the_settings_search_clears_the_field_first,
  closing_settings_in_a_narrow_window_with_no_chat_open_keeps_focus_off_the_page.
- **Journeys**: journeys/test_keyboard.py :: second_search_shortcut_keeps_focus, member_panel_shortcut_keeps_focus,
  removed_member_with_focus_hands_it_to_the_next_member_else_the_previous,
  message_removed_on_the_phone_hands_focus_to_the_next_message_else_the_previous,
  search_esc_closes_the_panel_with_text_in_the_field_and_on_a_result,
  search_esc_closes_the_panel_after_enter_moved_focus_to_the_match,
  esc_in_the_toast_list_returns_focus_to_where_it_was, esc_in_the_toast_list_never_leaves_focus_on_the_page,
  a_focused_toast_that_goes_hands_focus_to_the_next_toast_else_back, a_dialog_opened_from_the_toast_list_takes_focus,
  next_space_key_from_a_sidebar_row_keeps_focus_off_the_page,
  removing_your_only_reaction_with_its_pill_keeps_focus_off_the_page,
  hover_bar_button_clicked_then_pointer_leaves_keeps_focus_off_the_page.
- **Journeys**: journeys/test_sidebar.py :: back_from_an_emptied_archive_keeps_focus_off_the_page,
  archived_focused_row_in_the_navigation_drawer_hands_focus_on_inside_it,
  archived_focused_row_hands_focus_to_the_next_row_else_the_previous, deleted_on_the_phone_open_chat_is_unselected,
  folder_collapse_by_keyboard_keeps_focus_off_the_page, folder_menu_actions_keep_focus_on_the_tiles,
  deleting_a_category_keeps_focus_off_the_page, row_menu_move_to_space_keeps_focus_off_the_page,
  row_menu_archive_keeps_focus_off_the_page, row_menu_remove_from_space_keeps_focus_off_the_page,
  row_menu_move_to_category_keeps_focus_on_the_chat, deleting_a_space_in_the_drawer_keeps_focus_in_the_drawer;
  journeys/test_expiry.py :: message_menu_open_when_the_message_expires_keeps_focus_off_the_page,
  reaction_picker_open_when_the_message_expires_keeps_focus_off_the_page.

### M16. Menus and lists

Menus keep submenus, checks and disabled state in the profile card and action sheet; Shift+F10, Menu key and
Mod+Enter open the focused item's menu. Every list is one tab stop: in the sidebar a row, or, when no row shows,
the first section header. Pickers over 80 rows are windowed and Enter picks the highlighted row even off screen;
member lists keep their tab stop on a mounted row. A message menu already open follows its data (Pin, Reply,
React, Forward appear once contacts and accepted chats load).

- **Pinned by**: ui/features/newChat/longLists.test.tsx; ui/features/groups/ContactChecklist.test.tsx;
  ui/features/members/MemberList.test.tsx; ui/features/members/MenuEntryButtons.test.tsx;
  ui/features/chat/message/MessageActionSheet.test.tsx; ui/features/sidebar/ConversationList.collapsed.test.tsx
  :: has its first heading as the one tab stop while no row shows;
  ui/features/chat/message/MessageItem.refusals.test.tsx :: an open menu follows the data it was built from;
  journeys/test_sidebar.py :: collapsed_category_with_nothing_showing_can_be_reached_by_tab.

### M17. "Message" in a profile card focuses the opened chat

Choosing "Message" in a profile card focuses the opened chat, not the member row.

- **The card is open for a person, not a row**: promotion or demotion keeps it open; it closes when they leave
  and does not return if they rejoin. Opening (sheet or popout) focuses "Message", never the private note. Every
  text line wraps anywhere.
- **Members without a contact** are listed as "Unknown contact" so section counts match; "1 member", not "1
  members"; names in accessible labels have bidi controls stripped.
- **Requests and invites hand focus on like member rows** (M15): next control, else previous, else tab stop; a
  request that became a member goes to their row. Approve, Deny and Revoke do the same after the dialog closes,
  never to the sidebar's open chat; Cancel returns to the opening button.
- **Add members**: a contact who joins meanwhile has a focused checkbox kept focusable while inert
  (`useSoftDisabled`) and is dropped from the picks.
- **A member-action question closes when it no longer applies** (Remove, Make/Remove admin: no longer a member or
  already that role; Approve, Deny: request gone; Revoke: invite gone), with a toast; one whose answer is running
  stays.
- **My profile follows what is stored**: only edited fields are kept; others follow (a name changed on the
  phone shows), Save is on only when the draft differs from what is stored now, so old values are never written
  back. Whether phone edits arrive depends on signal-cli forwarding them; the app does not poll.
- **Pinned by**: ui/features/members/ProfileTrigger.test.tsx; ui/features/members/MemberList.rows.test.tsx ::
  keeps the card open when its member is made an admin; demoted; closes the card when its member leaves the
  group, and does not bring it back; shows them as "Unknown contact", so the section counts add up; leaves bidi
  controls out of the card label and the row menu label; ui/features/members/ProfileTrigger.test.tsx :: focuses
  the Message button when the sheet opens, not the private note; src/test/shell.test.tsx :: buildMemberSections;
  ui/features/groups/groups.test.tsx :: says "1 member" for a group of one; puts focus back in the member list
  after a request is approved, not on the sidebar; keeps focus on the checkbox, and drops them from the picks;
  a member action whose subject went; ui/features/settings/pages/ProfilePage.test.tsx :: follows a change made
  elsewhere in the fields that were not edited, and keeps an edit; leaves Save off when nothing was edited and the
  profile changed elsewhere; turns Save off when the stored profile catches up with the edit;
  journeys/test_dialogs.py :: profile_card_stays_open_when_its_member_is_made_admin,
  a_long_unbroken_profile_name_stays_inside_the_card,
  request_answered_on_the_phone_under_a_focused_approve_button,
  contact_added_on_the_phone_under_a_focused_add_members_checkbox,
  make_admin_question_closes_when_its_member_leaves_the_group, my_profile_follows_a_name_changed_on_the_phone.

### M18. Delete for me syncs with your other devices

A message deleted for yourself here is removed on your other linked devices (local first; a failed sync never
brings it back and reports no error; unsent messages and system lines are not synced). Only deletes from your own
other devices apply. A phone delete is applied by author and sent time (or the latest edit's time); a chat delete
up to the newest message the phone had, a full delete clearing the rest only when no real message remains; unsent
messages are kept; an open chat updates once. The local delete is stored first: if storage refuses (reported, not
thrown), nothing changes. The app never deletes a single attachment; one deleted on the phone is removed here
(matched by client uuid, else encrypted-blob digest), and a message left with nothing is deleted.

**Deleted messages stay deleted.** What you delete (here, elsewhere or by expiry) is kept in an encrypted
per-account record: single messages by author and sent time (newest 7,500), expired ones in their own list
(2,500), ids removed by chat deletes (newest 1,000 per delete, list of 2,500), and one "cleared up to" mark per
conversation, so none can push another out. Older-history paging, the background import and the first-sight seed
never write a message it names, also one not imported yet; sign-out and local erase remove it.

- A live message is checked against the per-message entries. The cleared mark is compared only with the Signal
  server's receive time (`serverReceivedTimestamp`, never a sender's clock): at or before it is a replay; with no
  server time only per-message entries apply.
- The mark is never later than when the delete happened (the smaller of the sent time and the delete's server
  time, else now), stored with that write time and clamped to it on load, so a sender's fast clock cannot hide
  later messages and a slow local clock never lowers it. A record without a write time is clamped to now if more
  than a day ahead. The archive paths, which only replay history, keep the cleared time.
- Recorded, not changed: an anchor message with a fast sender clock sits above the mark and is covered by its own
  tombstone.

**Attachment cleanup.** When a message leaves for good (delete for me, delete for everyone by another or an
admin, expiry, request or chat deleted, attachment deleted on the phone), signal-cli is told to remove the file,
preview, stored key and pending re-download, including hidden ones (quote thumbnails, shared-contact avatars). It
runs in the background, never delays the removal, logs failures without a toast, and leaves files another stored
message shows. Ids the shell would refuse (path, `..`, control character, over 512 bytes) are dropped and
reported. Failed batches retry (bounded, in memory), counting a try only when signal-cli answered with an error.
Removal and download of one id never interleave. Stories are not received (`--ignore-stories`). Not covered: your
own delete for everyone, "clear history" (re-imports), view-once media, quote thumbnails of an unstored message,
ids pending when the app closes.

- **Why**: user request.
- **Pinned by**: core/services/deleteSync.test.ts; core/services/deletedMessages.test.ts;
  core/services/deletedMessages.test.ts :: never lets a mark be later than when it was written; clamps a stored
  mark on load; keeps chat-delete tombstones in a budget of their own; stays small once sealed at its bound, so it
  cannot crowd out the other stored keys; keeps expired ids apart: filling their list never drops a delete the
  user made; reads a version 1 record; core/services/sendRaces.test.ts :: describe "deleting a message for me
  when storage fails"; core/services/messageRequests.test.ts :: the ids of a deleted request go to the
  chat-delete budget; core/services/syncReplay.test.ts :: describe "a replay after a restart"; describe "a chat
  deleted on the phone"; app/dataScope.test.ts :: includes the record of deleted messages;
  core/backend/signal-cli/SignalCliBackend.test.ts :: describe "SignalCliBackend: delete for me sync"; describe
  "SignalCliBackend: deleteAttachments"; core/backend/signal-cli/normalise/normalise.test.ts :: describe
  "normaliseReceive: delete for me synced from the phone"; core/backend/signal-cli/capabilities.test.ts ::
  describe "supportsDeleteSync"; describe "supportsAttachmentDelete"; core/services/attachmentCleanup.test.ts;
  core/persistence/MessageRepository.attachmentsInUse.test.ts.
- **Not pinned**: the Java side (signal-cli patches 0027 to 0029, signal-service-java 0004 and 0005; they run in
  `scripts/build-signal-cli.sh --test`). Past the list bounds the oldest entries drop and such a message could
  return. The bounds keep the record near 920 KB sealed, inside the origin's ~5 MB localStorage quota. A send
  never reuses signal-cli's received file, so cleanup cannot take a file in flight. A vault-evicted attachment
  keeps its encrypted copy ([ENCRYPTION.md](ENCRYPTION.md), "Attachment budget"), but the key is gone.

### M19. A reaction or pin that fails says so

A reaction, its removal, a pin or unpin that cannot be sent is taken back with an error toast ("Couldn't send
your reaction", "Couldn't remove your reaction", "Couldn't pin that message", "Couldn't unpin that message"). A
failed reaction undoes only itself (a later one that went through stays). Reactions to one message go out in
order; if a call gets no answer at all, those queued behind fail at once (a refusal does not fail them). A failed
earlier edit or delete never undoes a later one that went through; only the newest unfinished one undoes itself,
to what the backend last accepted.

- **Why**: failures used to vanish without a word.
- **Pinned by**: ui/features/chat/message/actions.test.tsx :: describe "a reaction or pin that could not be
  sent"; core/services/races.test.ts :: describe "overlapping reactions"; core/services/sendRaces.test.ts ::
  describe "reactions to the same message"; describe "reactions to one message during an outage"; describe
  "overlapping edits and deletes of one message".

### M20. Quick reply and quick edit keys

Mod+Up/Down reply to the previous/next message, Mod+Shift+Up/Down edit your previous/next one (ordinary
rebindable defaults; not with Alt or the other of Ctrl/Cmd). They work anywhere in the open chat (composer, also
Vim Insert and Normal, message list, message controls, inline editor), replacing the field's paragraph jump, and
nowhere else (dialogs, menus, pickers, suggestions, switcher, search, Settings, voice recording). **Reply**:
starts on the newest message R accepts, steps older/newer, Down past the newest cancels; at the oldest loaded it
asks for older history and stays. Typed text stays; focus stays in or goes to the composer. **Edit**: starts on
your newest message E accepts (M2), steps older/newer, stays on the oldest, closes past the newest. Text typed in
an edit left this way is kept for next time (Esc drops it). Closing from the inline editor focuses the composer
(list in Vim navigation). They never change Vim's mode.

- **Why**: user request.
- **Pinned by**: core/commands/commands.test.ts :: binds each default to the keys docs/KEYBOARD.md lists, and
  lists nothing else; core/stores/ui.test.ts :: closes an edit keeping its typed text, and just closes one with
  none; ui/features/chat/quickKeys.test.tsx; ui/plugins/vim/vim.integration.test.tsx :: describe "Vim mode: quick
  reply and edit keys"; journeys/test_keyboard.py :: quick_reply_keys_step_and_cancel; journeys/test_vim.py ::
  vim_normal_mode_quick_edit_key_opens_the_edit.

## P. Composer

### P1. Esc always makes progress

One rule, with Vim mode on or off (in Vim's Insert mode the first Esc is for Normal mode). Esc closes
suggestions, else leaves the composer in one press with the draft kept: to the message being answered, or else
to the **newest** message (blur if there is no list). Nothing typed or staged: the reply ends, or, without one,
an unread chat is marked read. Something typed: the reply stays, and Esc on the messages drops it before it
means anything else there. Esc on the reply bar's Cancel cancels the reply and returns to the field.

While recording, Esc stops and keeps the voice message (Vim too) with focus on it; there Esc leaves as above.
Under a second there is nothing to keep, and the field gets focus. Esc right after sending works: the newest
message becomes current.

- **Why**: user request. The jump to the newest message was once in Vim's composer code only and went off with it.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: describe "Escape leaves the field"; Esc on the
  reply bar's Cancel button cancels the reply and returns to the field; ui/plugins/vim/vim.integration.test.tsx
  :: describe "Vim mode: leaving the composer with / without modal editing";
  ui/features/chat/composer/Composer.voice.test.tsx :: Escape stops the recording and keeps it; Cancel, and
  Escape before a second has passed, discard the recording; journeys/test_vim.py ::
  vim_escape_stops_a_voice_recording, vim_leaves_the_composer_as_it_is_until_that_is_switched_on;
  journeys/test_composer.py :: esc_on_the_cancel_reply_button_cancels_the_reply; journeys/test_keyboard.py ::
  esc_from_the_composer, esc_goes_back_to_the_message_being_answered, esc_right_after_sending.

### P2. Composer buttons sit right of the field

In order: Stickers, Emoji, then one "More options" menu (Upload a file; Poll, groups only; Voice message, with
its shortcut, only while nothing is staged). Nothing sits left of the field in either shell. Files can still be
dragged or pasted.

- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: puts every button after the text field:
  Stickers, Emoji, then More options last; offers a file, a poll and a voice message in a group; offers no poll
  in a one-to-one chat, where Signal Desktop has none; leaves out the voice message while there is a draft to
  send; ui/features/chat/composer/StickerPicker.test.tsx :: puts the sticker button right before the emoji
  button; journeys/test_composer.py :: composer_buttons_sit_right_of_the_field,
  composer_buttons_sit_right_of_the_field_in_tui.

### P3. Enter sends

Enter sends, Shift+Enter adds a newline (swappable); Enter is ignored during IME composition. Text is sent
(and an edit saved) without leading and trailing blanks and empty lines; a blank-only body sends no text (staged
files go out; with none, nothing happens). Vim's Normal mode is not swapped (M13).

- **Why**: Signal parity and user request.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: sends on Enter and inserts a newline on
  Shift+Enter; swaps Enter and Shift+Enter with the setting; ignores Enter while an IME is composing (isComposing
  or keyCode 229); sends the text without its leading and trailing blanks and empty lines; sends no text with
  files when the body is only blanks, and nothing with neither; ui/features/chat/message/MessageEditor.test.tsx
  :: sends the edit without leading and trailing blanks and empty lines; closes without sending when only blanks
  were added.

### P4. Up in an empty composer edits your newest editable message

Up in an empty composer edits your newest editable message, skipping stickers, messages past the edit window and
ones still sending (unlike Signal Desktop, decided: no editing until sent); nothing if there is text. Up on the
message already open returns to it with what was typed. Editor text survives switching chats or starting another
edit (`parkedDrafts`, until the app closes; an untouched editor just closes). Save or cancel puts focus in the
composer (the message list with Vim navigation, M11). An edit on a message deleted for everyone closes with "This
message was deleted"; focus moves only if it was in the editor, to the row, else the composer.

- **Why**: user decisions and Signal parity.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: edits the last own message with Up in an empty
  composer; opens the newest message that can be edited, skipping stickers and ones too old; opens nothing on
  ArrowUp when every own message is past the window; does not start editing when there is text; keeps the text
  typed in its editor; closes, saying so, when it is deleted for everyone; closes, and focuses the composer, when
  the message is removed under the editor; skips a message still sending: Up opens the newest one that has been
  sent; core/stores/ui.test.ts :: gives every edit of the same message a session of its own; comes back with its
  text when its chat is opened again; is dropped when nothing was typed, and stays when the same chat is opened
  again; keeps the typed text of an edit that gives way to the edit of another message;
  ui/features/chat/message/MessageEditor.test.tsx :: takes focus each time the same message is edited again; is
  the composer after a save and after a cancel; journeys/test_keyboard.py :: reply_then_edit,
  edit_the_same_message_twice, saving_or_cancelling_an_edit_returns_focus_to_the_composer,
  unsaved_edit_text_survives_a_chat_switch, up_on_the_message_being_edited_keeps_its_text,
  starting_another_edit_keeps_the_first_editors_text; journeys/test_delete.py ::
  edit_closes_when_its_message_is_deleted_on_another_device.
- **Not pinned**: where focus lands in a restored edit; the "row went" focus is a unit test only.

### P5. A failed send restores the draft

Words, files and reply come back when a send throws before staging (and for stickers); text typed meanwhile is
not overwritten, even by a new composer after leaving and returning (the stored draft decides). After staging,
the failed message stays instead.

- **Why**: data safety.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: puts the words, the files and the reply back
  when a send throws; does not overwrite what was typed while a failing send was out; leaves the failed message,
  not a restored draft, when the send fails after staging it; does not overwrite a newer draft when the composer
  was reopened before the send failed; ui/features/chat/composer/StickerPicker.test.tsx :: puts the reply back
  when the sticker send throws before anything is staged.

### P5a. A reply follows its message

A reply ends when its message is deleted or expires (bar goes, draft stays). A message that only leaves the
loaded window keeps the reply, using the copy kept when it began. A reply is never sent without its quote while
the bar shows one; if the message is gone at send time, nothing is sent, the reply is cancelled, the draft stays.

- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: cancels the reply, and keeps the draft, when
  its message is removed; cancels the reply when its message is deleted for everyone; keeps the reply, and its
  quote, when its message only leaves the loaded window; never sends without its quote while the bar shows a
  reply.
- **Not pinned**: a message deleted on another device while its chat's window is closed (not seen; the reply
  stays and sends the kept quote).

### P6. Suggestions

`@` members, `:` emoji, `/` commands. Tab or Enter accepts (not Ctrl+Tab, nor modified Enter). An accepted emoji
adds no trailing space (mentions and commands do), so `:` suggestions also open right after an emoji or
`:name:`, besides start, space, bracket or quote; never after a letter or digit. Esc keeps it closed while typing
on; Vim: only in Insert. They open only from the user's own typing or caret move in the focused field (composer
and inline editor), never for restored text, and close on blur (clicking an option is not a blur).

- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: accepts a member mention with Tab and sends it
  as a mention range; does not accept a suggestion on Ctrl+Tab, only on a plain Tab; dismisses autocomplete with
  Escape and keeps it closed while typing on; suggests slash commands from the registry; closes when focus
  leaves the field, and waits for typing or the caret before reopening; stays shut for a draft that ends in a
  trigger until the user types; accepts a standard emoji with Enter without adding a space after it; does not
  accept a suggestion on Enter with { ctrlKey / metaKey / altKey } held; ui/features/chat/lib/lib.test.ts ::
  opens emoji suggestions right after an emoji or a :name: custom emoji, ignores lookalikes;
  ui/features/chat/message/MessageEditor.test.tsx :: opens suggestions only from typing in the focused field;
  journeys/test_composer.py :: suggestions_close_when_focus_leaves_the_composer,
  suggestions_stay_shut_when_a_draft_comes_back.

### P7. Drafts

Per conversation. Text and picked mentions are saved on the device and survive restart; staged files are part of
the draft but kept in memory only (a File cannot be stored), with previews valid until sent or removed. Removing
a staged file focuses the composer. A dismissed link preview stays dismissed for that URL until it leaves the
text and is pasted again. A chat the user deletes (request) or leaves (Leave, or Block of a group) drops draft
and files, only once the action succeeded; absence from a still-loading list never prunes. An empty placeholder
chat dropped from the list is not a delete: its files, unread count and read position stay with the id.

- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: persists the draft per conversation; keeps
  staged files when the user leaves the chat and comes back; puts focus in the composer when a staged file is
  removed; ui/features/chat/composer/chatSmallFixes.test.tsx :: forgets a dismissed link once it is out of the
  text, so pasting it again previews it; ui/features/chat/composer/ComposerLinkPreview.test.tsx :: dismisses the
  card, which stays hidden for that url while composing; core/stores/local.test.ts :: drops the draft, with its
  mentions, of a chat the user deleted; core/services/messageRequests.test.ts :: delete drops the draft that was
  typed for the chat; blocking a group drops the draft of the group it left; test/groupService.test.ts :: drops
  the draft of a group the user leaves, and only a successful leave does;
  ui/features/chat/composer/useAttachments.test.ts :: keeps what is staged for the chat while it is away,
  previews still valid; drops what is staged for a conversation when it is deleted, releasing the previews; keeps
  what is staged for a placeholder conversation that is only dropped from the list;
  core/services/ConversationDirectory.test.ts :: keeps the unread count of a dropped placeholder for the
  conversation that comes back; journeys/test_composer.py :: staged_file_survives_a_chat_switch,
  staged_image_keeps_its_preview_across_a_chat_switch, a_staged_file_is_sent_once_and_not_staged_again,
  removing_a_staged_file_puts_focus_in_the_composer.
- **Not pinned**: files across a restart (dropped by design).

### P8. Link previews when sending

On by default (existing installs too). The desktop fetches the first link's title, description and image as you
type and sends it. Nothing is fetched when the phone has previews off (even if the local setting is on) or while
that value is unread; no preview with files; edits keep it, refreshed or dropped with the link. A fetch whose
link is dismissed or changed, whose composer goes, or when previews are turned off, is aborted (the Rust command
cannot be cancelled, so its answer is dropped and the picture released).

- **Why**: Signal parity.
- **Pinned by**: ui/features/chat/composer/ComposerLinkPreview.test.tsx; core/stores/settings.test.ts ::
  defaults linkPreviews to on; migrates v3 settings to v4, turning linkPreviews on;
  core/services/services.test.ts :: drops the preview, for everyone, when the edit removes its link;
  ui/features/chat/message/MessageEditor.test.tsx.

### P9. Attachment limits

100 MB per file (oversize or empty refused when attached, keeping the valid ones, and again before staging or
forwarding, naming up to three) and 32 files per message, as Signal Desktop (composer keeps those that fit; send
service refuses more).

- **Your own file stays a file**: every sent file gets a local URL for its row, so pending or failed it shows
  normally, and Retry sends the original bytes.
- **Local URLs have one owner**: the send service from the moment `send` is called, releasing once when refused,
  unstageable, abandoned, discarded or replaced (the composer releases them if `send` is never reached). No
  `blob:` URL is ever written to storage.
- One send's files are read and encoded two at a time; no total cap. An image the webview cannot decode shows
  the file tile.
- **Pinned by**: core/services/sendLocalMedia.test.ts; core/persistence/MessageRepository.localUrls.test.ts ::
  never stores a blob: URL; ui/features/chat/composer/Composer.test.tsx :: releases the local URLs it made for a
  send that never started; gives every sent file, not only images, a local URL; refuses a too-large file with a
  message and keeps the rest of the drop; adds no attachment for an empty file, and counts many refused files;
  ui/features/forward/send.test.ts :: releases the local pictures of a forwarded file when its failed message is
  replaced; ui/features/chat/composer/AttachmentTray.test.tsx; core/backend/signal-cli/SignalCliBackend.test.ts
  :: prepares the files of one send two at a time; core/lib/mapLimit.test.ts;
  ui/features/chat/composer/useAttachments.test.ts :: keeps the files that fit under the per-message limit;
  core/services/services.test.ts :: a retry sends the failed message again with its file; refuses an oversize or
  empty file before staging anything; core/domain/limits.test.ts; journeys/test_composer.py ::
  a_failed_send_of_a_file_still_shows_the_file_and_retry_sends_it_again.

### P10. Paste

Ordinary text paste is the browser's. Web links stay text even with a URI list. Files paste only from a native
gesture (Linux native read), never twice; native errors surface without attachments. An ownerless clipboard does
not crash the app.

- **Why**: security audit; a crash.
- **Pinned by**: ui/features/chat/composer/Composer.test.tsx :: does not read the native clipboard for ordinary
  text; keeps copied web links as text even when they advertise a URI list; surfaces native clipboard errors
  without adding attachments; does not attach a file twice when both clipboard lists expose it;
  src-tauri/src/paste_gate.rs :: closed_until_a_gesture_opens_it; src-tauri/src/gtk_clipboard_guard.rs ::
  a_failed_request_reaches_the_caller_as_no_targets.
- **Not pinned**: the real WebKitGTK crash end to end.

### P11. Stickers in the composer

The button opens a picker (Recent, then installed packs), hidden when the backend cannot list packs. A click
sends at once (optimistic, outbox, retry), honouring a reply and leaving the draft. A received sticker's pack
dialog can install it; recents store identifiers only. PageUp/PageDown change pack keeping focus in the picker
at the same cell (else first, or the pack tab when empty), never the page (M15).

- **Why**: feature request.
- **Pinned by**: ui/features/chat/composer/StickerPicker.test.tsx; ui/features/chat/message/StickerPackDialog.test.tsx;
  core/stores/local.test.ts :: keeps the most recent stickers first, once each, capped;
  journeys/test_composer.py :: sticker_picker_page_keys_keep_focus_in_the_picker.

### P12. Polls

Created from More options in groups only; 2 to 10 options, question up to 100 characters, option up to 100
UTF-16 units; Ctrl+Enter sends. Vote and end are optimistic with rollback; only the author ends (after asking);
latest vote wins by `voteCount`; a half-written poll is kept per chat while the app runs, forgotten once sent.
Votes clicked while one is in flight show at once and are serialised, the newest replacing older waiting ones;
a failure restores what the server last accepted, with one toast. A vote sent before an end still counts if it
arrives after; one sent later never does. A vote is news only when that voter's choices change. Votes are applied
from whoever signal-cli delivers them for, without a membership check (a removed member's can arrive late).

- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/chat/composer/PollCreateDialog.test.tsx; ui/features/chat/composer/pollDraft.test.ts;
  core/domain/poll.test.ts; core/services/polls.test.ts; core/services/polls.test.ts :: describe "votes and ends
  that beat their poll"; ui/features/chat/message/PollCard.test.tsx;
  ui/features/chat/message/MessageItem.poll.test.tsx :: applies votes clicked while one is on its way at once,
  and sends the newest after it; puts the answer back to what the server last accepted when a later vote fails;
  closes the end question when the poll was ended elsewhere; ui/features/chat/composer/Composer.test.tsx :: keeps
  a half-written poll per chat across a chat switch, and forgets it once sent (P12).

### P13. Voice notes

The mic in an empty composer (and Mod+Shift+Y) records mono MP3 (96 kbit/s, LAME wasm) with timer, levels and
Cancel/Send, up to one hour; Esc stops and keeps it (P1); the mic is released on stop, cancel or leaving. Losing window focus
keeps the recording as a draft; it sends as a Signal voice message; a file next to a voice draft is refused.

- A recording under a second or with no audio is discarded silently (our rule, not Signal's).
- An encoder error stops recording, releases the mic and shows "stopped working".
- A read but undecodable note is remembered as having no waveform; a failed read is retried.
- **Pinned by**: ui/features/chat/composer/Composer.voice.test.tsx; ui/features/chat/voice/recorder.test.ts ::
  stops cleanly and reports it when the encoder throws; useVoiceRecorder.test.tsx :: throws away a recording under
  one second, throws away a recording that has no audio, reports an encoder failure mid-recording;
  waveformCache.test.ts :: loadWaveform; mp3Encoder.test.ts; journeys/test_composer.py ::
  voice_message_waits_for_the_permission_and_cancels, voice_message_refused_microphone_says_so.
- **Not pinned**: a real recording and the AudioWorklet at runtime; `src-tauri/src/mic_gate.rs` tests only the
  gate.

### P14. Custom emoji and emoticons

`:name:` autocompletes, inserts and renders inline (jumbo when alone). Text emoticons insert text; a typed
`:name:` expands at send, before markdown and mention ranges. Snowdrop users get the image through a hidden
field (official apps see `:name:`). Received emoji can be added with clash rename and duplicate detection, never
overwriting; 32-entry cap, shared. A sent message keeps its emoji: `Message.sentEmoji` holds `{ name, image }`
(SHA-256 of the data URI), each image stored once in the message repository (`putEmojiImage` / `readEmojiImage`,
encrypted IndexedDB `emojiImages`, never local storage). Removing an emoji changes neither; wiping history
(sign-out, Leave demo, clear) wipes the images. A name a message was not sent with stays text; older messages
resolve against the collection; an edit keeps the message's emoji.

- **Why**: user request.
- **Pinned by**: core/stores/customEmoji.test.ts; ui/features/chat/composer/CustomEmojiPanel.test.tsx;
  ui/features/chat/message/CustomEmojiCard.test.tsx; core/services/services.test.ts :: includes the sender own
  custom emoji used in the text, when the backend supports delivering them; keeps the emoji a message was sent
  with (P14); stores one image for any number of messages that use the same emoji (P14); never attaches
  customEmoji when the backend has not advertised support for it; core/persistence/emojiImages.test.ts;
  ui/features/chat/message/useCustomEmojiResolver.test.tsx; ui/features/settings/pages/CustomEmojiPage.test.tsx;
  journeys/test_composer.py :: removing_an_emoji_keeps_it_in_the_messages_already_sent.

### P15. Markdown and mentions

CommonMark-style bold, italic, strike, mono and `||` spoiler; `_` never intraword, but `*`, `~~`, `||` work
inside words (a lone `a||b` stays literal); fenced code; URLs atomic (a backslash ends one). Offsets are UTF-16
code units; body ranges capped at 500; mentions attach after markdown parsing; the draft format is honoured
regardless of the markdown setting. Slash commands follow that setting for the user's text and keep their own
formatting.

**Mentions.** Only a member picked from the "@" list is a mention; a typed "@Name" is plain text (it must not
notify). Picks are saved with the draft; emptying forgets them; deleting or editing one forgets that one only.
The edit is read from the textarea's real range (diffing only when none is known; adjacent identical mentions
then guess the later one). A removed token is stashed (20 max per draft or edit) and returns when the same label
returns by undo, redo, paste or drop, never by typing it; a new pick never takes a stashed one. Tokens are one
per occurrence; a typed label holds a "no token" place so pairing does not shift; occurrences past the list reuse
the last id.

**Round trip** (edit seed, forward, Copy as Markdown): ranges to markdown and back keeps text, every mention and
every style on non-space characters. What markdown cannot say is widened, never dropped (a style over part of
code or a URL covers all, so a spoiler stays hidden; edge-space styles are lost; ambiguous overlapping bold and
italic may drop one, falling back to spoilers and code). URLs over 2048 characters are cut there.

- **Why**: security audit; an edit once published a hidden spoiler and pinged the wrong person.
- **Pinned by**: core/domain/markdown.test.ts; core/domain/segments.test.ts;
  ui/features/chat/lib/toMarkdown.roundtrip.test.ts; ui/features/chat/lib/mentionEdits.test.ts;
  ui/features/chat/composer/useEditHint.test.tsx; ui/features/chat/message/MessageEditor.test.tsx :: keeps a
  picked mention through a delete that is undone while editing; ui/features/chat/composer/Composer.test.tsx ::
  keeps the mention through a delete that is undone, and through cut and paste; sends a typed @Name as plain
  text, and a restored draft as it was; keeps the mentions picked from the list with the draft; forgets the
  picked mentions when the draft is emptied; forgets the token of a mention deleted from the text;
  ui/features/chat/lib/lib.test.ts :: keeps each person their own id when two share a label; keeps the person
  picked last when the earlier same-named pick was deleted; tags a pick inserted before an earlier same-named
  pick with its own person; keeps one token per occurrence…; prunes the token of the deleted occurrence and
  keeps the others; core/domain/searchText.test.ts :: names the person once; core/services/services.test.ts ::
  attaches mentions after markdown parsing; honours the draft format regardless of the markdown setting;
  core/stores/local.test.ts :: keeps the mentions picked for a draft, and drops them with it; round-trips a
  draft with its picked mentions, and ignores malformed ones; core/plugins/plugins.test.ts :: Slash Basics keeps
  the typed text literal with markdown off, and keeps its own styling; journeys/test_composer.py ::
  picked_mention_stays_a_mention_when_the_draft_comes_back,
  typed_name_stays_plain_text_even_when_the_draft_comes_back,
  slash_command_keeps_typed_text_literal_with_markdown_off.

### P16. The wheel stays inside a popover

A wheel over a popover, picker, suggestion list or menu scrolls that surface only, also at its ends.
`useContainedWheel` (non-passive listener) scrolls the nearest scrollable element itself; pinch zoom and mostly
sideways wheels are left alone.

- **Why**: WebKit's threaded scrolling bypasses `overscroll-behavior: contain` (the chat scrolled behind the
  sticker picker on a touchpad).
- **Pinned by**: ui/hooks/useContainedWheel.test.tsx; journeys/test_composer.py ::
  wheel_over_the_sticker_picker_scrolls_it_not_the_chat (the harness cannot reproduce the bug itself).
- **Not pinned**: routing on a real touchpad; modals' own lists.

### P17. A clicked text field has a caret

Above 100% zoom WebKitGTK can focus a clicked textarea or input without a selection, so typing inserts nothing.
`useCaretOnClick` (in `App`) puts the caret at the end on mouseup when a clicked text field has none.

- **Pinned by**: ui/hooks/useCaretOnClick.test.tsx; journeys/test_appearance.py ::
  clicking_the_composer_zoomed_in_places_the_caret.
- **Not pinned**: caret position of a zoomed click when the field already had one.

## N. Notifications and catch-up

### N1. Hold notifications during catch-up

From each server connect (initial, reconnect, wake) until the queue is empty, no notification shows. Every move
into online from another state after the first connect counts (the first starts one catch-up, not two). With
`caughtUp` (builds 21+, ordered from 23) the hold ends only on it or a 2-minute ceiling, and an older
connection's `caughtUp` or a pre-sleep timer cannot end a newer hold. Hold starts and ends log reason and counts
only.

- **Why**: a flood of notifications after waking.
- **Pinned by**: core/services/catchUp.test.ts; core/services/catchUp.test.ts :: a brief drop that only reports
  connecting before coming back holds notifications too; the first connect starts one catch-up, not a second one
  when the stream reports online; core/services/NotificationService.test.ts :: silences messages processed while
  notifications are held for a catch-up; stays silent while notifications are held for a catch-up, then speaks
  again; core/services/eventPipeline.test.ts :: keeps holding notifications while the queue is still working
  through the backlog; core/backend/signal-cli/SignalCliBackend.test.ts (catchingUp ordering, see G1);
  journeys/test_notifications.py :: notifications_wait_for_the_end_of_catch_up; journeys/test_catch_up.py ::
  a_brief_drop_starts_a_catch_up_too.
- **Not pinned**: the real wake-from-sleep flood against a live signal-cli backlog.

### N2. The notification hold and the sidebar freeze are one flag pair

`NotificationService` reads `notificationsHeld` only, which always equals `catchingUp` (one tracker, S2).

- **Pinned by**: core/services/catchUp.test.ts :: with the capability the sidebar and the hold both last past
  the short ceiling, up to the long one; core/services/NotificationService.test.ts :: only the notification hold
  decides, not the sidebar catch-up flag.

### N3. Notification dating

A replayed envelope is dated by server receive time (memory only), else arrival here, never the sender's clock;
reactions and poll activity too. Long-offline replays are silenced by the gates (initial sync parks everything;
reconnect holds), not by time. A notification waiting for the platform is dropped if the service was restarted;
ones arriving before the plugin loaded wait for it.

- **Pinned by**: core/services/NotificationService.test.ts :: dates a message by when the server got it, not by
  the sender’s clock; dates a reaction and a poll vote by when the server got it; silences initial sync and old
  envelopes delivered after sync finishes; dates a message that comes with no server time by when it arrived
  here, not by the sender’s clock; core/services/eventPipeline.test.ts :: describe "notifications for messages
  the transport gave no server time"; describe "a stop and start while the platform loads";
  app/desktopNotifications.test.ts :: holds a notification shown before the plugin has loaded and delivers it
  once it has.

### N4. Who gets notified

Never own, system or deleted messages. Master switch and "nothing" mode apply; muted chats and spaces let only
mentions and boosts through; mentions-only needs a mention in groups (DMs notify). Quiet for the chat being
looked at (focused, visible, at the bottom); the open chat notifies when the window is hidden. A chat under
Settings or the photo viewer (full-screen overlays register with `coverChat` / `useChatCover`) is not looked at:
it notifies, is not marked read, sends no receipt. A marked-unread open chat counts as looked at (S8). One notion
serves notifications, keyword alerts, read on arrival and read tracking (`uiSelectors.viewing`, `chatCovered`).
Keyword toasts follow the catch-up hold (N1).

- **Why**: Signal parity.
- **Pinned by**: core/services/NotificationService.test.ts :: never notifies for own, system or deleted
  messages, or without permission; respects the master switch and the "nothing" mode; stays quiet for the
  conversation you are looking at (focused + visible + at the bottom); notifies for the open conversation when
  the tab is hidden; muted conversations (with expiry) and spaces only let mentions and boosts through;
  mentions-only mode: groups need a mention or boost; DMs still notify; notifies for the open conversation while
  Settings covers it, and is quiet again once it closes; stays quiet for the open chat the user marked unread;
  core/stores/ui.test.ts :: does not count a chat under Settings as looked at; does not count a chat under a
  registered full-screen overlay as looked at; core/services/readSync.test.ts :: a message in the open chat
  under Settings is not read on arrival, and sends no receipt;
  ui/features/chat/list/useReadTracking.test.tsx :: does not mark read under Settings, and reads once it closes
  (N4); ui/primitives/Lightbox.cover.test.tsx; core/plugins/plugins.test.ts :: Keyword Alerts raise no toast for
  replayed messages or during the catch-up hold; journeys/test_notifications.py :: looking_at_a_chat_is_quiet,
  a_message_in_the_open_chat_behind_settings_is_not_taken_as_seen,
  a_message_in_the_open_chat_behind_the_photo_viewer_is_not_taken_as_seen.
- **Not pinned**: the desktop notification itself (journeys record what the page asks for).

### N5. Notification content

Group title and author prefix; attachment-only reads "Photo", "Voice message" or the file name; previews off
hides text; a message request shows sender and "Message Request", never text; spoilers masked. A keyword is
added only where the text would show (not with previews off or for a request; the alert still fires). Blocked
people and groups never notify.

- **Why**: Signal Desktop parity; privacy.
- **Pinned by**: core/services/NotificationService.test.ts :: notifies for a new message with group title and
  author prefix; summarises attachment-only messages; shows the sender and "Message Request", never the text,
  for an unaccepted direct chat; hides text when previews are off and never reveals spoilers; names the sender
  and the group in the title for an unaccepted group; a keyword alert never names the keyword when previews are
  off or for a message request; never notifies for a message from a blocked sender, or in a blocked group.

### N6. Reaction and poll notifications

Reactions and votes on your messages notify under the message rules with Signal Desktop's wording, withdrawn
when removed or replaced; your own are silent.

- **Why**: feature request.
- **Pinned by**: core/services/NotificationService.test.ts :: names the reactor, the emoji and the message that
  was reacted to; withdraws it when the reaction is taken back; withdraws it when the reaction is replaced, and
  announces the new one; stays silent for old news, our own reactions, deleted messages and missing permission;
  names the voter and the question when someone votes on a poll of yours; core/services/activity.test.ts ::
  announces a reaction while the user is away and withdraws it when the phone reads it.

### N7. Notifications close when no longer valid

Closed when the chat is read here or on the phone, or the message is deleted or expires; reading an older
message leaves a newer one's up. One per conversation, replaced by the next.

- **Pinned by**: core/services/NotificationService.test.ts :: closes a message notification once the chat is
  read past it, here or on the phone; leaves a newer message’s notification when an older one is read; closes the
  notification of a message that was deleted or expired; replaces the previous notification of a conversation;
  platform/tauri/notifications.test.ts; src-tauri/src/notifications.rs (unit tests).

### N8. Clicking a notification does nothing on the desktop

On the desktop a notification only informs; clicking it does not open the chat (click-to-open was added and
reverted as not requested).

- **Pinned by**: platform/tauri/notifications.test.ts :: only informs: the click handler is never called or
  passed on (N8). The browser adapter's `onClick` is a different layer:
  core/services/NotificationService.test.ts :: clicking focuses the window and opens the conversation in its
  space.
- **Not pinned**: a click on a real desktop notification.

### N9. Notification permission UI

Settings > Notifications uses desktop wording, follows permission live (re-checked on focus), and names a
missing notification service only when the platform call failed.

- **Pinned by**: ui/features/settings/pages/NotificationsPage.test.tsx.

### N10. Startup steps run after every connect

Notifications, plugins, outbox restore and history import run after every successful connect, each isolated so
one failure does not stop the others; Retry really reconnects; the startup hold is sized once signal-cli's
version is known.

- **Pinned by**: app/createSnowdrop.test.ts :: runs every post-connect step when a Retry succeeds after a failed
  first connect; does not skip the other steps when one of them fails; core/services/PostConnect.test.ts;
  core/services/catchUp.test.ts :: is strict, with the long ceiling, on a build that orders catchingUp, though the
  version is only known after connecting.

### N11. Unread count to tray and title is debounced

Debounced and sent only on change.

- **Pinned by**: app/unreadSync.test.ts.

## D. Media, attachments, gallery, avatars

### D1. Expired attachments ask the phone only on click

An expired or missing attachment (chat, gallery) shows "Not on this device" with "Get from phone". Only a click
asks (at most three outstanding, about 2 minutes' wait; Retry asks again). Forwarding, a user action, asks too.

- **Why**: opening the gallery sent a burst of requests and phone notifications.
- **Pinned by**: ui/features/chat/message/Attachments.test.tsx :: a photo shows "Get from phone", asks nothing
  until clicked, then asks once and waits; a file card offers the same action and also asks nothing on render;
  ui/features/chat/message/useAttachmentUrl.test.tsx :: requests nothing on render, and exactly once per click;
  holds back clicks beyond the concurrency limit until an answer frees a place; times out ~2 minutes after
  asking, with no answer at all; leaves the spinner at once and Retry asks the phone again; backfillGate.test.ts;
  ui/features/chat/gallery/GalleryPanel.test.tsx :: shows a compact state, asks nothing on mount, and only the
  viewer button asks.

### D2. Failed downloads can be retried

Retry bypasses the cache and shows only where it can help. A media load error re-resolves once, then shows Retry;
audio Retry brings the player back. A dead own `blob:` URL (stored by an older version) is set aside and asked for
normally, once.

- **Pinned by**: ui/features/chat/message/useAttachmentUrl.local.test.tsx :: a stale blob: URL on an attachment;
  ui/features/chat/message/Attachments.test.tsx :: an <img> onError re-asks the backend, and shows Retry once that
  re-ask also fails; brings the voice player back when Retry succeeds after a failed download;
  ui/features/chat/message/useAttachmentUrl.test.tsx :: retry() re-resolves through the backend rather than any
  cached value; ui/features/chat/lib/lib.test.ts :: shows no Retry for permanent failures; offers Retry for
  failures another attempt could plausibly fix.

### D3. Full-quality sent images

Sent images keep their original in the encrypted local store (viewer shows it, forwarding sends it); previews are
sized for pixel density. Settings > Data & storage "Free up space" removes originals older than 30/90 days, a
year, or all, after a confirm naming the amount; never automatically. signal-cli cannot give your own sent files
back, so any with no transport URL (voice, video, file, undecodable image) is kept there too and plays after a
restart; an animated GIF shows from its original. "Free up space" removes photos only, never the only copy of a
voice note, video or file. No cap beyond the per-file limit.

- **Why**: user request.
- **Pinned by**: core/services/localAttachments.test.ts; core/services/sendLocalMedia.test.ts :: keeps the bytes
  of a sent voice note and file; core/persistence/MessageRepository.localUrls.test.ts :: keeps the only copy of a
  sent voice note; ui/features/chat/message/useAttachmentUrl.local.test.tsx :: a sent file that the transport
  cannot give back; core/backend/signal-cli/params.test.ts :: gives an animated GIF no still preview;
  ui/features/chat/message/useViewerAttachment.test.tsx; core/backend/signal-cli/thumbnail.test.ts;
  ui/features/settings/pages/SentPhotosRows.test.tsx; ui/features/forward/media.test.ts :: sends the original when
  it is kept.

### D4. Voice note playback

Received voice notes get a player (local waveform, scrub, speeds, unplayed dot, autoplay next). Playback
continues when scrolled away or on chat switch, with a mini player under the header; stops on delete, expiry,
sign-out, lock. Unnamed audio is a voice note (older Android). Slider keys (arrows, Page, Home/End) only seek,
without playing or marking played; pressing or dragging the bars starts it, as Signal Desktop. Closing the mini
player hands focus on (M15).

- **Why**: Signal Desktop parity; user request.
- **Pinned by**: ui/features/chat/voice/VoicePlayer.test.tsx :: exposes the position as a slider; the keys only
  move it (1 s and 5 s steps), the note stays unplayed; plays from where the keys put an unstarted note; seeks a
  paused note with the keys without resuming it, and a playing one plays on; ui/features/chat/voice/voicePlayback.test.ts,
  VoicePlayer, MiniPlayer, playbackGuard.test.tsx, nextVoice and voiceTrack tests;
  ui/features/chat/ConversationArea.test.tsx :: leaves the playing voice note alone when the conversation closes;
  ui/features/chat/message/Attachments.test.tsx :: treats audio with no file name as a voice note (older Android
  clients); core/domain/voiceNote.test.ts.

### D5. Gallery

Media, Audio, Links and Files tabs, grouped Today, Yesterday, This Week, This Month, then by month (midnight is
the later day). From header, details popover or palette, beside the chat (drawer when narrow), exclusive with
search; live; "go to message"; thumbnails load near the viewport; no file fetched until Download; a note shows
while history imports.

- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/chat/gallery/GalleryPanel.test.tsx; ui/features/chat/gallery/galleryLive.test.ts;
  core/domain/gallery.test.ts.

### D6. Avatars

Real contact, group and own avatars (contact photo preferred over profile photo), loaded lazily for what is on
screen, at most three calls, deduplicated, memory only, invalidated on profile or group change. A stranger's is
not fetched until the request is accepted ("View photo" reveals). Initials fall back; transparency flattens onto
white; your own and group photos survive restart.

- **Why**: Signal Desktop parity; privacy.
- **Pinned by**: ui/hooks/useAvatarSrc.test.tsx; core/backend/signal-cli/avatars.test.ts;
  core/backend/signal-cli/SignalCliBackend.avatars.test.ts; ui/features/conversation/PersonAvatar.test.tsx;
  ui/lib/avatarImage.test.ts :: flattens transparency onto white before drawing, so it does not turn black as a
  JPEG.

### D7. Message request media gate

Until accepted, others' media, stickers, avatar photos and link-preview images wait behind Download and links are
inert. Your own media and accepted chats are never held; accepting resolves everything at once.

- **Why**: Signal parity; privacy.
- **Pinned by**: ui/features/chat/message/messageRequestMedia.test.tsx.

### D8. Attachment cache

Object URLs are evicted past 64 MB or 200 entries, never while a mounted component retains one; an unmounted tile
aborts its download. A reconnect does not revoke a held URL (revoked on release); a second download revokes the
URL it replaces; invalid base64 from signal-cli is an `invalid-response` error; a kept copy's URL is revoked with
its tile.

- **Pinned by**: core/backend/signal-cli/params.test.ts :: evicts least-recently-used entries over the byte
  budget, skipping ones still in use; still evicts by entry count under the byte budget; a single file larger
  than the whole budget is kept while retained, and evicted on release; ships with a 200-entry and a 64 MB budget
  (D8); AttachmentResolver: overlapping downloads, clear() and bad data;
  ui/features/chat/message/useAttachmentUrl.local.test.tsx :: opens from the copy kept on this device;
  ui/features/chat/message/useAttachmentUrl.test.tsx :: retains on mount and releases on unmount, once each,
  regardless of retries; aborts the download when the tile unmounts.

### D9. Link preview fetching (Rust)

https only; every resolved address and redirect is checked against private, loopback, link-local, mapped, NAT64,
6to4 and Teredo ranges. Only `HTTPS_PROXY`/`https_proxy` is honoured (no local DNS with a proxy; it refuses
private targets; an unusable proxy fails rather than going direct). One deadline for the redirect chain; size
caps; at most four at once; declared charset decoded (BOM, Content-Type, meta in the first 1024 bytes, else
UTF-8); Signal's preview User-Agent.

- **Why**: security audit.
- **Pinned by**: src-tauri/src/link_preview.rs :: decodes_the_page_in_its_declared_charset;
  a_configured_proxy_is_never_asked_for_local_or_private_targets; the_deadline_covers_the_whole_redirect_chain;
  an_unusable_proxy_value_fails_instead_of_going_direct (and the other tests there).
- **Not pinned**: at most four at once (needs a gated fake fetcher).

### D10. No link-preview fetch in the browser build

The browser build never fetches previews, and the setting is hidden where the backend lacks
`link_preview_fetch` (fetching needs the desktop's guarded network access).

- **Pinned by**: ui/features/settings/pages/BehaviourPage.test.tsx :: is not offered when the backend has no
  link_preview_fetch (the browser build).

### D11. A voice note's waveform is never decoded blind

The length is read from the header first; a waveform is decoded only if it says at most 15 minutes and the file
is at most 14.4 MB (15 min at 128 kbit/s). Otherwise, or with no length within 3 s, flat bars; it still plays.

- **Why**: security audit: a 1 MB file unpacked to 200 MB of samples.
- **Pinned by**: ui/features/chat/voice/waveformCache.test.ts.
- **Not pinned**: a header that lies about length (the size limit bounds it).

## T. Settings, themes, appearance, safe mode

### T1. Safe mode

`snowdrop --safe` (browser: `?safe=1`) starts without imported themes, Custom CSS or any plugin, built-in and
required ones included (a second launch with `--safe` reloads the running window in safe mode). Stored choices
are untouched: Plugins switches still record a choice (to turn off the culprit) but start nothing, and a normal
start runs exactly the stored set. Settings > Plugins shows a notice and "Off in safe mode". Safe mode lasts
until opened normally (a reload keeps it). Holding Shift never triggers it (window-manager shortcuts did).

- **Why**: user request: a broken theme or plugin must be escapable.
- **Pinned by**: src-tauri/src/lib.rs :: safe_mode_only_with_the_exact_flag;
  safe_mode_url_replaces_the_query_and_keeps_the_page; ui/features/settings/rows/SafeModeHint.test.tsx;
  app/installBootHelpers.test.ts :: shows the safe-mode toast when started in safe mode; never reloads into safe
  mode from the keyboard or pointer; core/plugins/plugins.test.ts :: PluginRuntime safe mode;
  ui/features/settings/plugins/plugins.test.tsx :: Plugins page in safe mode.
- **Not pinned**: the second-launch reload, and a reload keeping safe mode (desktop end-to-end).

### T2. Theme import trial

An imported theme (tokens or CSS) is on probation and stays only on Keep; a 10 s countdown or leaving the Themes
page reverts it and restores a theme the import replaced. A revert restores the previous theme only while the
trial's theme is still active (a theme picked meanwhile stays; the import is still removed). Importing again
during a trial ends it first, so the new trial reverts to the pre-first-import theme; nothing is kept without
Keep.

- **Pinned by**: ui/features/settings/themes/ThemesPage.test.tsx; journeys/test_appearance.py ::
  a_theme_picked_during_an_import_trial_stays_when_leaving_the_page,
  reimporting_a_theme_during_its_trial_does_not_keep_it.

### T3. Theme and CSS sanitising

`@import` is always removed (a `data:` sheet too: it is never sanitised), as are `url()`, `image-set()` (and
`-webkit-`), `src()`, `image()`, `cross-fade()` and `element()` unless every target is inline `data:`/`blob:`
(strings and `url()` inside count as targets; a `var()` there counts as remote). One token stream both splits and
judges, so a `/*` in a string hides nothing. Themes and Custom CSS make no remote fetches; unknown tokens are
rejected; accent text moves to 4.5:1 contrast. Stored CSS is sanitised again at load (R11).

- **Why**: security.
- **Pinned by**: core/themes/sanitize.test.ts; core/themes/custom.test.ts; test/themeExport.test.ts;
  test/contrast.test.ts; test/tokens-sync.test.ts; test/styleHooks.test.ts.

### T4. Theme style tags stay put

Theme style tags are not detached and re-added on every apply (a WebKitGTK repaint bug left the chat on the old
theme).

- **Pinned by**: core/themes/themes.test.ts :: does not reposition its style tags when nothing has displaced
  them; journeys/test_appearance.py :: theme_switch_keeps_style_tags_and_repaints.
- **Not pinned**: the stale paint itself (never reproduced on demand).

### T5. TUI layout

Settings > Appearance > Layout > TUI boxes every region with a titled border (narrow sheets too: inset, title
whole), monospace, square corners, one message per line in aligned columns, a status line (conversation, unread,
connection, Vim mode). Jump-to-latest and new-messages are small corner chips; unread counts read `[3]`; the
standard shell is unaffected; boot paints the mirrored shell without a flash.

- **Why**: user request.
- **Pinned by**: core/themes/themes.test.ts :: sets data-shell="tui" only for the TUI shell;
  app/bootAppearance.test.ts; ui/features/shell/StatusLine.test.tsx; core/stores/settings.test.ts :: defaults
  the TUI shell to standard; core/plugins/api.p6.test.ts :: registers and tears down a status-line item;
  journeys/test_appearance.py :: tui_regions_are_boxed_and_titled, tui_messages_sit_in_aligned_columns,
  tui_jump_chip_sits_in_the_corner, tui_side_sheets_are_inset_panes_with_whole_titles.
- **Not pinned**: the boot paint.

### T6. Font size

`appearance.fontSize` 12 to 20 px (default 15) sets message text and scales the interface; old `fontScale`
migrates; zoom stays a percentage; TUI sizes are smaller (13 px text), scaled by the same setting.

- **Why**: user request.
- **Pinned by**: core/stores/settings.test.ts :: parses fontSize, clamping to 12-20 and rounding to a whole
  pixel; migrates v4 settings to v5.
- **Not pinned**: the TUI sizes (CSS).

### T7. Focus-composer-on-open is off by default

"Focus the message box when opening a conversation" is off by default; opening focuses the list's current row
(or keeps the sidebar row).

- **Why**: user request.
- **Pinned by**: core/stores/settings.test.ts :: defaults focusComposerOnOpen to off; test/shell.test.tsx ::
  highlights matches, opens with Enter and focuses the message list; focuses the composer instead when "Focus
  the message box…" is on.

### T8. Settings search finds every row

Every settings row has an index entry, no stale entries, every section rendered by id has one.

- **Pinned by**: ui/features/settings/pagesIndex.test.ts; ui/features/settings/search.test.ts.

### T9. Phone-following settings show their effective value

They show the effective value and that they follow the phone; changes write to the phone, not the local setting
(V1).

- **Pinned by**: ui/features/settings/pages/PrivacyPage.test.tsx;
  ui/features/settings/pages/BehaviourPage.test.tsx :: shows the phone’s value and writes a change back to it,
  not to the local setting.

### T10. Close to tray

Closing keeps Snowdrop in the tray when "Close to tray" (default on) and a tray exists; the setting shows only
with a tray. Tray Quit runs the normal close handshake. The Rust side defaults off until `createSnowdrop` mirrors
the setting (`app_set_close_to_tray`), so a close before that quits.

- **Why**: user request.
- **Pinned by**: core/stores/settings.test.ts :: defaults closeToTray to on;
  ui/features/settings/pages/BehaviourPage.test.tsx; src-tauri/src/tray.rs ::
  close_decision_hides_only_with_a_tray_and_the_setting_both_on.
- **Not pinned**: a first close before `createSnowdrop` mirrors the setting.

### T11. Start in tray

`--start-in-tray` keeps the window hidden if a tray is there or comes within 5 s (at login the bar can start
later); else the window is shown. A relaunch without the flag shows it, with it does nothing.

- **Why**: Signal Desktop parity.
- **Pinned by**: src-tauri/src/tray.rs :: only_the_flag_asks_to_start_in_the_tray,
  a_tray_that_comes_a_little_later_is_waited_for.
- **Not pinned**: the relaunch (desktop end-to-end).

### T12. Tray badge

Unread total (muted excluded) as a red badge with a digit, "9+" from ten; taskbar badge and "Snowdrop (3)"
title where supported; every tray command registered.

- **Why**: user request.
- **Pinned by**: src-tauri/src/tray.rs (badge tests); src-tauri/src/commands.rs ::
  registers_every_command_the_ui_invokes.

### T13. Plugins

A plugin crash is contained (failure chip, retry); a failing plugin never stops others or the app. Built in: Vim
mode, Clear URLs, Silent Typing (migrates to `sendTypingIndicators`), Keyword Alerts, Slash Basics. No permission
model: plugins are trusted compiled-in code (`ctx.stores` is read-only by type only).

- A typing guard, notification booster or send transform that keeps throwing is reported once (log and card)
  until Retry or off/on; a transform unsettled after 3 s is skipped likewise and the message sent without it. A
  command `enabled()` that throws counts as disabled, reported once.
- Transforms run on edits too; Slash commands are composer-only. Clear URLs removes only tracking `key=value`
  pairs (and an empty `?`), not in code.
- Reset to defaults resets the shown settings, keeps hidden state, and is off when only hidden state is stored.
- Message-list decorations (note badge, keyword chip) are not tab stops; their text is in the row for screen
  readers. `si` stays in Clear URLs.
- A `start` or `stop` unsettled after 3 s marks the plugin failed and tears down its registrations, so it never
  blocks quitting. After runtime stop nothing starts; a start re-checks safe mode, stop and switch after waiting
  on a hung hook; no second instance starts beside a timed-out one still running (it waits one more bound). Errors
  after stop are ignored.
- A duplicate id within one plugin in any registry fails its `start`; a keybind a core command holds loses and is
  reported once per start. Command ids like Object.prototype members are ordinary (own-property lookup).
- **Why**: plugin platform.
- **Pinned by**: core/plugins/runtime.lifecycle.test.ts; core/commands/commands.test.ts :: treats ids named like
  Object.prototype members as ordinary ids; treats an enabled() that throws as disabled; skips a command whose
  enabled() throws; core/plugins/plugins.test.ts; core/plugins/plugins.test.ts :: skips a transform that never
  settles; Clear URLs touches only the tracking parameters, and not URLs in code; core/plugins/api.p6.test.ts ::
  reports a typing guard, booster or transform that keeps throwing once, until Retry; rejects a duplicate id within
  one plugin in every registry; reports a plugin keybind that collides with a core one;
  ui/features/settings/plugins/*.test.tsx; core/stores/settings.test.ts :: resets a plugin to its defaults but
  keeps the keys it is told to; core/stores/settings.p4.test.ts; core/services/services.test.ts :: runs the draft
  pipeline on an edit too; ui/plugins/badges.test.tsx; journeys/test_keyboard.py ::
  clear_urls_also_cleans_a_link_added_in_an_edit.

### T13a. Keyword Alerts matching

Case-insensitive whole word, except keywords in scripts without spaces (Han, Hiragana, Katakana, Thai, Lao,
Khmer, Myanmar), which match as substrings. Setting capped at 1000 characters; each RegExp built once; the
highlight matches the same way.

- **Pinned by**: core/plugins/plugins.test.ts :: Keyword Alerts matches whole words and toasts; Keyword Alerts
  caps the keyword setting and compiles each keyword once.

### T14. Render errors are contained to the area

An error in the sidebar, chat, members, a dialog or a settings page shows "Something went wrong showing …" with
Try again there; chat and members reset on another conversation; chat header, mini player and connection banner
have their own areas. The root boundary is the last resort (Reload, Copy details).

- **Why**: user request after a whole-window crash.
- **Pinned by**: ui/lib/AreaErrorBoundary.test.tsx; ui/features/shell/AppShell.areas.test.tsx;
  ui/features/shell/ModalHost.areas.test.tsx; ui/features/settings/SettingsOverlay.areas.test.tsx;
  app/AppErrorBoundary.test.tsx; ui/features/chat/ChatColumn.areas.test.tsx.

### T15. The link screen works with a frozen `Object.prototype`

The device-link QR code is drawn with `uqr` (`qrcode` threw on a frozen prototype: blank window in production).

- **Pinned by**: ui/primitives/QrCode.frozen.test.ts :: imports and encodes a realistic link URI without
  throwing. Journeys also run the production build with a frozen prototype.

### T16. Diagnostics

Settings > Data & storage > Diagnostics: verbose logging, copy recent log, open log folder (desktop). Logs never
contain message text, names, numbers or keys. The stall detector logs "UI stalled <ms>" past 500 ms with a timer
heartbeat, not a rAF loop (which kept idle CPU near 25%).

- **Pinned by**: ui/features/settings/pages/DataPage.test.tsx; app/perf.test.ts; src-tauri/src/redact.rs.
- **Not pinned**: idle CPU (needs a journey).

### T17. Onboarding copy

The desktop links as "Snowdrop" (not "Snowdrop (Safari on Linux)") and says "window", not "tab". Signing in is
primary; the demo is a small secondary link with a persistent banner. The Connect form's daemon check belongs to
the address and form it started in: Back or editing aborts it and a late answer connects nothing.

- **Why**: user request.
- **Pinned by**: ui/features/onboarding/ConnectForm.test.tsx :: ignores a daemon answer for an address that was
  edited while it was checked; ignores a daemon answer that arrives after the form is gone;
  ui/features/onboarding/linkFlow.test.ts :: is plain "Snowdrop" in the desktop app, whatever the user agent says;
  ui/features/onboarding/LinkDevice.test.tsx; ui/features/onboarding/Welcome.test.tsx;
  ui/features/shell/DemoBanner.test.tsx; journeys/test_onboarding.py :: back_while_checking_the_daemon_does_not_connect.

### T18. The page fills the window at any zoom

Zoom (0.8 to 1.5) is CSS `zoom` on `html`; the page is exactly the window, no page scroll. Never size with
`vw`/`vh`/`dvh` (the zoom scales them again): use `calc(N * var(--snowdrop-vh))` and `--snowdrop-vw`. Radix and
the autocomplete list translate in window px, so `[data-radix-popper-content-wrapper]` is un-zoomed and its
surface re-zoomed (`styles/global.css`); divide Radix's available height by the zoom.

- **Why**: at 125% the composer was below the fold.
- **Pinned by**: ui/features/members/MemberList.test.tsx; journeys/test_appearance.py ::
  zoomed_in_page_fills_the_window, zoomed_out_page_fills_the_window, zoomed_page_fills_a_narrow_window,
  tui_zoomed_in_page_fills_the_window, tui_zoomed_out_page_fills_the_window,
  popovers_land_next_to_their_triggers_zoomed_in, popovers_land_next_to_their_triggers_zoomed_out,
  modals_toasts_and_drawers_stay_inside_the_window_zoomed_in, top_placed_dialog_stays_inside_the_window_zoomed_in.
- **Not pinned**: zooms other than 150% for modals, drawers and toasts.

### T19. Custom CSS: trial and size limit

Edits preview live but on probation as a theme import (T2): "Keep these styles?" with Keep, Revert and a 10 s
countdown each change restarts; without Keep it returns to the last kept CSS, so CSS that hides the bar cannot
stick; leaving the page or Settings reverts. Empty or kept CSS needs no trial (Reset clears). The bar sits in a
closed shadow root on a host whose inline `!important` styles (after `all: initial`) pin everything the trial CSS
could use to hide, move or relabel it, with its own plain system colours. Accepted residual: another element can
be drawn over it; the countdown is the backstop. Text capped at 100 kB (a larger paste is refused whole); line
numbers are one text node. Plugin settings numbers are clamped on blur or Enter, not per keystroke.

- **Why**: safety net; a huge paste froze the page.
- **Pinned by**: ui/features/settings/themes/CustomCssPage.test.tsx; ui/features/settings/themes/probation.test.tsx;
  ui/primitives/CodeEditor.test.tsx; ui/features/settings/plugins/plugins.test.tsx :: lets the value be typed
  freely and clamps it when the field is left; journeys/test_appearance.py :: custom_css_edits_stay_only_on_keep,
  custom_css_on_trial_cannot_relabel_the_keep_bar.
- **Not pinned**: the countdown in the real app (fake timers only).

### T20. Settings apply as made; explicit commit only with a reason

A change takes effect as made. A page commits explicitly only when the change goes to Signal or other devices,
restarts or reconnects the backend, or a half-typed value would be harmful. Such pages share
`rows/UnsavedBar.tsx` (region "Unsaved changes": Discard changes and commit, shown only with unsaved changes);
edits are kept outside the page (`settings/drafts.ts`), surviving leaving, search and closing, until saved or
discarded (nothing asks on Esc). The only such places: Profile (Save), Connection (Apply and reload), the
passphrase dialog (Save) and Export history (an action). Everything else is live.

- **Why**: user request: Settings mixed Save and live pages.
- **Pinned by**: ui/features/settings/drafts.test.tsx; ui/features/settings/pages/ProfilePage.test.tsx :: keeps
  unsaved edits when the page is left and opened again, until Discard;
  ui/features/settings/pages/ConnectionPage.test.tsx :: keeps an unapplied choice when the page is left and opened
  again, and Discard puts it back.

### T21. Confirmations

Confirm the sensitive (deleting data or messages, wiping or resetting many things, leaving, signing out,
blocking, what reaches other people), not a single local reversible change, a toggle or anything with Undo.
Confirmations use `ConfirmDialog` (R7) or a Modal; danger ones focus Cancel.

- **Confirm**: delete message (M3), pin/unpin (M7), end poll, delete a request chat, block/unblock, leave group,
  remove member or admin, revoke invite, reset group link, delete space, clear history, reset all settings, free
  up photos, erase local data, remove recovery key or passphrase, sign out / leave demo, apply a connection
  change, remove a custom emoji, Keybinds Reset all, Custom CSS Reset, plugin Reset to defaults.
- **No confirm** (user decisions): delete a failed unsent message, delete a category. Undo toast instead: delete
  an imported theme.
- **No confirm**: reset one shortcut, remove from space or folder, archive, mute, pin chat, toggles, mark
  (not) verified, discard a recording, attachment or link preview.
- **Why**: user request: ask for the sensitive, not for every action.
- **Pinned by**: ui/features/settings/pages/CustomEmojiPage.test.tsx :: asks before removing an emoji, focusing
  Cancel, and Cancel keeps it; ui/features/chat/composer/CustomEmojiPanel.test.tsx :: searches, inserts :name:
  and removes a personal image emoji; ui/features/settings/keybinds/KeybindsPage.test.tsx;
  ui/features/settings/pages/BlockedList.test.tsx :: lists blocked people;
  journeys/test_composer.py :: removing_an_emoji_keeps_it_in_the_messages_already_sent.

### T22. The shortcut sheet lists every way to zoom

Ctrl+/ shows Zoom in with its aliases (Ctrl+=, Ctrl++, Ctrl+Shift++; aliases vanish when Zoom in is rebound),
Zoom out (Ctrl+-), Reset zoom (Ctrl+0) and Ctrl+wheel or pinch (unaffected by rebinds).

- **Why**: user request.
- **Pinned by**: ui/features/shell/ShortcutsDialog.test.tsx; test/zoomKeys.test.tsx.

## V. Privacy, message requests and sync with the phone

### V1. The phone's privacy settings are authoritative

Read receipts, typing indicators, link previews and "show read receipts" follow the phone's values; changes here
go back through `updateConfiguration`. Nothing is sent before the first read on connect (receipts held, typing
and previews wait). With receipts off, others' read marks are hidden. A held receipt is decided as the chat is
when settings arrive (blocked or unaccepted: only the sync to your own devices). A local change beats a read
begun before it; a failed change reverts only if still the latest word, and to the last server-confirmed value
(which only moves forward); an older success after a newer failure shows what the phone has. A failed read's
retry is cancelled once a fresh one succeeds.

- **Why**: Signal Desktop parity; privacy.
- **Pinned by**: core/services/phonePrivacy.test.ts; core/services/phonePrivacy.test.ts :: describe "overlapping
  changes and reads"; goes back to what the server confirmed when two changes on one key both fail; shows what
  the phone has when the newest change fails before an older one succeeds; an older change that succeeds after a
  newer one did never overwrites what that one confirmed; core/stores/privacy.test.ts;
  ui/features/settings/pages/PrivacyPage.test.tsx.

### V2. Reading in Snowdrop marks messages read on the phone

Replying takes the normal read path (earlier unread get a receipt or read sync). With receipts off or in a
request, only a sync. Outcomes are summarised, failures logged (types and counts only).

- A read that could not be sent is kept in memory (200 per chat, 100 chats), resent on reconnect and with the
  next read, never twice; not across restarts or a stopped session.
- A phone read for a message not stored yet is kept (bounds as other early operations) and applied on arrival.
- **Pinned by**: core/services/readSync.test.ts; core/services/ReadStateService.test.ts :: describe "a read that
  could not be sent while the connection was down"; core/services/readSync.test.ts :: describe "a read sync that
  beats its message"; journeys/test_connection.py ::
  a_chat_read_during_an_outage_is_reported_once_the_connection_is_back.

### V3. Message requests

A DM is accepted for yourself, saved contacts or profile sharing; a group when someone known is in it; either
when you accepted it, sent anything in it (here, phone or history) or it pre-existed (grandfathered once). Until
accepted: no read receipts or typing, media behind Download, links inert, and a request bar (Accept, Delete,
Block; Unblock when blocked) replaces the composer. Accepting shares the profile, sends receipts for what was
read, never un-accepts. Delete keeps the chat gone unless a new message arrives; messages that could not be
removed are removed on next connect; their ids are remembered (M18) so a replay does not revive it. Accept,
delete, block and unblock of one chat run one at a time in order; a second Accept joins the first. A failed
repository read while noting a synced spam report is reported, never thrown.

- **Why**: Signal Desktop parity; privacy.
- **Pinned by**: core/domain/messageRequests.test.ts; core/services/messageRequests.test.ts;
  core/services/syncedAnswers.test.ts :: describe "overlapping calls on one request or safety number"; describe
  "a request deleted here"; ui/features/chat/message/messageRequestMedia.test.tsx.

### V4. Block and unblock

From conversation, header, member and profile menus with Desktop's confirmations. Blocking a group leaves it,
keeping history (not as only admin: choose a successor first). A blocked composer shows a notice; Settings >
Privacy lists blocked with a confirming Unblock; blocking syncs to the phone. Blocked messages never arrive
(signal-cli drops them: `IncomingMessageHandler.isMessageBlocked`; the demo does too). Blocking a direct chat
clears its unread on this device only (no receipt or read sync), whether blocked here or on the phone. Blocking
an already blocked chat (or unblocking) adds no second line. Nothing can be sent into a blocked chat (M1).

- **Why**: Signal Desktop parity; privacy.
- **Pinned by**: core/services/messageRequests.test.ts; core/services/messageRequests.test.ts :: describe
  "blocking a direct request"; ui/features/conversation/blocking.test.tsx;
  ui/features/settings/pages/BlockedList.test.tsx; core/backend/mock/MockBackend.test.ts :: drops a message from
  a blocked contact or in a blocked group.

### V5. Phone-side answers and verifications apply here

Request answers made on the phone (accept/unblock, block, delete, block-and-delete, reported spam) apply here
without sending anything, with the same timeline lines; replays never duplicate a line or undo a newer answer. A
phone verification writes "You marked your Safety Number with {name} as verified from another device" and never
verifies over an untrusted key.

- **Why**: user request.
- **Pinned by**: core/services/syncedAnswers.test.ts.
- **Not pinned**: the signal-cli side (patches 0023, 0024, 0026; `scripts/build-signal-cli.sh --test`).

### V6. Timeline lines

"You pinned a message", "{name} pinned a message", "{name} changed their profile name to {new}" (known contact,
really changed), "You accepted the message request", "You blocked this person". No live "Secure session reset"
(signal-cli always reports `isEndSession: false`; history still shows it). Each has a stable id; none notifies,
counts as unread or changes the read position (`appendLocalSystemLine`), and reading the chat sends no receipt
for a hand-written line.

- **Why**: Signal Desktop parity.
- **Pinned by**: core/services/timelineLines.test.ts; core/domain/misc.test.ts :: round-trips a system message id
  through parseMessageId; core/services/ReadStateService.test.ts :: appendLocalSystemLine;
  core/services/syncedAnswers.test.ts :: a safety number marked or cleared here; journeys/test_dialogs.py ::
  marking_verified_from_a_group_leaves_that_chats_unread_alone.

### V7. Safety numbers

View (QR and 60 digits), mark or clear verified (badge and lines). A changed key shows "Safety Number with X has
changed" with View Safety Number; a send stopped by it opens Safety Number Changes (review, or Send anyway
approves and retries); never verifies over an untrusted key. The dialog opens by itself only if the chat is open
and no key or pointer button was pressed since the send; otherwise the failed line's Review safety number and
Retry (gone if the chat was blocked, M1). "Not approved yet" follows live trust; Mark as verified keeps focus.
Only a new changed-number line makes a key untrusted (decided before storing); a replay does not undo a
verification; a read begun before a verify, clear, approve or newer read does not overwrite it.

- **Why**: security; Signal Desktop parity.
- **Pinned by**: ui/features/safety/safety.test.tsx; ui/features/chat/message/MessageNotes.safety.test.tsx;
  app/userInput.test.ts; app/createSnowdrop.test.ts :: a send refused over a changed safety number;
  ui/features/safety/safety.test.tsx :: stops saying the key is not approved once it is marked verified;
  ui/features/chat/list/SystemRow.test.tsx :: shows View Safety Number; core/services/syncReplay.test.ts :: does
  not flip a verified key to untrusted for a safety-number line already seen; flips a verified key to untrusted
  even when storing the line fails; src-tauri/src/rpc_guard.rs :: list_identities_takes_exactly_one_person;
  trust_takes_one_person_and_one_selector; core/services/syncedAnswers.test.ts :: a safety number read that began
  before a verify does not overwrite it; journeys/test_dialogs.py ::
  a_failed_send_opens_the_safety_number_dialog_when_the_user_is_idle,
  a_failed_send_does_not_take_focus_from_typing.

### V8. Recycled numbers

A number that moves to another account moves with it; accounts are never merged. A chat keyed by the old number
sends to its previous holder, or refuses if unknown; forked DMs fold into one writable conversation (the more
recently active id).

- **Why**: never send to the wrong person.
- **Pinned by**: core/backend/signal-cli/peers.test.ts; core/backend/signal-cli/SignalCliBackend.test.ts :: never
  sends from a chat keyed by a recycled number to the number’s new owner; refuses to send from a moved-number
  chat whose holder is unknown.

### V9. Early operations are held for 24 hours

Reactions, edits, deletes and votes for messages not stored yet are held 24 hours (capped overall and per
author) and applied when paging or import brings the message; a failed store puts them back. A vote or end that
beat its poll is parked and counts as news and writes its line when the poll arrives (P12). Parked votes are
forgotten when sync stops.

- **Pinned by**: core/services/PendingOpsBuffer.test.ts; core/services/services.test.ts :: applies a delete and a
  reaction held for a message that backfill brings in much later; keeps held operations when the page they were
  applied to fails to store; core/services/historyImport.test.ts :: applies a delete held for a message the import
  brings in; core/services/polls.test.ts :: forgets a held vote when the sync stops, so it is not news in the next
  run.

### V10. Profile editing

First and last name, about (emoji) and photo within Signal's limits (name 26 characters or 128 bytes, about 140
or 512, centre square, max 512 px JPEG); saves via `updateProfile` and refreshes; a local edit survives a stale
storage sync until uploaded; saves run one after another so a text save never drops a just-set photo.

- **Why**: user request.
- **Pinned by**: ui/features/settings/pages/ProfilePage.test.tsx; ui/features/settings/lib/profileFields.test.ts;
  core/services/profile.test.ts; core/services/profile.test.ts :: keeps a photo just set when a text-only save
  that started earlier finishes later.
- **Not pinned**: patch 0026 keeping a local edit over a stale record (Java suite).

### V11. New chat by contact, number or username

Ctrl/Cmd+N, with Desktop's not-found, rate-limit and country-code messages; nothing sent until the first
message; the new DM uses the id incoming messages resolve to, so it never forks.

- **Pinned by**: ui/features/newChat/NewMessageDialog.test.tsx; ui/features/newChat/model.test.ts;
  core/domain/recipient.test.ts.

### V12. Group management

Edit name, description, photo; add and remove; admins, requests, invite links, permissions, announcement groups
(notice instead of composer); leave (successor if last admin; left groups stay read-only with history). Gated by
role and permissions; "You added…" lines. Name at most 32 characters and 1024 bytes (description 480 and 8192;
bytes cap a single endless ZWJ sequence). Dialogs that become impossible close (M15). A re-list saying you are no
longer a member marks the group left and adds "You are no longer a member of this group."; an unjoined invite is
not listed. Edit sends only fields changed from dialog open. The service refuses removing or demoting yourself
(leave names a successor) and queues leave with edits. A left group stays left. A timed-out create that succeeded
can make a second group when retried (maybe-sent, no idempotency key).

- **Why**: Signal Desktop parity.
- **Pinned by**: ui/features/groups/groups.test.tsx; core/services/groupService.test.ts;
  core/backend/mock/MockBackend.test.ts :: keeps a left group left when a later update does not say so;
  test/groupService.test.ts; core/domain/groups.test.ts; core/backend/signal-cli/SignalCliBackend.test.ts :: a
  group update that says we are no longer a member.

### V13. Sign-out and erase

Sign-out keeps its dialog through the flow; failures restore the connection and show the error. It clears the
account's local data (notes, pins, drafts, requests, peers, cursors, recent stickers, custom emoji, backfill
markers, log files), keeping settings, themes, spaces. History is cleared only after the vault sign-out succeeds
(else flagged for next boot). A refused write (R10) fails the flow, staying signed in with persistence back on.
It reminds you to remove the linked device on the phone. Erase requires typing ERASE.

Leave demo clears `snowdrop.local:demo` (drafts, pins, mutes, archives, notes, requests, played notes, unread
reactions, stickers, emoji) before reload, keeping settings, themes, spaces. The palette and account-menu entry
match Settings: "Leave demo…", "Disconnect…" or "Sign out…".

- **Why**: user request; privacy.
- **Pinned by**: ui/features/settings/pages/signOutFlow.test.ts; app/createSnowdrop.test.ts :: names the
  palette’s sign-out command for the running backend, as Settings does; admin.clearAccountData on the demo drops
  its drafts but keeps its spaces; app/dataScope.test.ts; app/dataScope.test.ts :: for the demo, only its own
  local state; ui/features/settings/pages/SignOutDialog.test.tsx; app/App.test.tsx :: keeps the sign-out dialog up
  while the flow runs; app/createSnowdrop.signalCli.test.ts :: sign-out clears the account’s local data and keeps
  settings, spaces and other accounts; ui/features/settings/pages/EncryptionSection.test.tsx;
  journeys/test_onboarding.py :: leaving_the_demo_forgets_its_drafts.

### V14. The recovery key is never lost

The reveal stays open until you confirm you saved it (Esc and outside click do not dismiss) and says why. A
recovery key is stored only once confirmed: creating stages it in memory (an existing key stays valid; a staged
one drops on quit, unlock, erase, sign-out or a new create) and typing the last group commits, so closing early
never leaves a key nobody has; Replace warns the old key stops only after confirm; the code is never written. If
confirming fails (cannot write), "Discard this key" closes without confirming (Settings keeps the old key;
first-run returns to the offer, which is optional). The last unlock method cannot be removed. Passphrase fields
clear after save. One rule (8+ characters, space-only allowed). Switching recovery key / passphrase on unlock
clears the input, so a passphrase never shows in clear.

- **Why**: data loss: a key could be lost.
- **Pinned by**: ui/features/settings/pages/EncryptionSection.test.tsx :: creates a recovery key and requires the
  last group to confirm; replace warns the old key stops working, then creates a new one; lets the user discard a
  new key that could not be written, leaving the old one; keeps the new key on screen through Escape and outside
  clicks, and says why; disables removing the recovery key when it is the only unlock method;
  platform/tauri/desktop.test.ts :: storageConfirmRecovery; ui/features/onboarding/StorageSetup.test.tsx;
  ui/features/onboarding/StorageSetup.test.tsx :: offers Continue, then a recovery key that can be created,
  confirmed and continued; does not go on, and says so, when the recovery key could not be written; lets the user
  discard a recovery key that could not be written, and go back to the offer;
  ui/features/onboarding/UnlockScreen.test.tsx :: lets a passphrase made of spaces be submitted, as setup allows
  one; clears what was typed, so a passphrase never shows in the clear as a recovery key; src-tauri/src/storage.rs
  :: a_created_recovery_key_is_only_staged_until_it_is_confirmed,
  a_replacement_recovery_key_leaves_the_old_one_valid_until_it_is_confirmed,
  a_second_create_drops_the_first_staged_key, confirming_with_nothing_staged_is_refused,
  a_staged_recovery_key_is_gone_after_the_process_ends,
  a_failed_confirm_save_keeps_the_staged_key_for_another_try; src-tauri/src/keyslots.rs ::
  a_staged_recovery_slot_changes_nothing_until_committed.

### V15. Export history

Warns the file is readable by anyone and not a restore point; defaults to an encrypted export on desktop
(Argon2id, XChaCha20-Poly1305), plain behind the warning; disappearing messages left out; not called a backup.
Each message is built from a fixed field list (who, when, text and styles, reactions, edits, deleted, status,
system text, pinned, view-once, poll, quote text, preview title and description, sticker pack and number,
attachment type, name, size): no bytes, no URLs, no bookkeeping. A new field stays out until added.

- **Why**: security audit.
- **Pinned by**: ui/features/settings/pages/DataPage.test.tsx; core/services/historyExport.test.ts;
  src-tauri/src/export_crypto.rs.

### V16. Local storage is encrypted

Every encrypted `localStorage` key name is HMAC-blinded; outbox attachment rows keep no plaintext name or type;
side indexes (pins, timers, gallery kinds) are encrypted.

- **Why**: security audit.
- **Pinned by**: app/persistence.test.ts; `core/persistence/*`; src-tauri/src/keyslots.rs, storage.rs and
  `vault/*.rs`.

### V17. Bidi controls and invisible characters are stripped

Contact names (nickname, contact, profile, about), group titles, descriptions and member labels are cleaned once
on the way in: bidi controls (U+202A-202E, U+2066-2069, U+200E, U+200F, U+061C), zero-width space and word joiner
(U+200B, U+2060-2064), U+206A-206F, U+FEFF and blank fillers (U+3164, U+115F, U+1160, U+FFA0, U+17B4, U+17B5,
U+180E). ZWJ stays only between pictographs, ZWNJ only between letters. An emptied name falls back (number,
username, "Unknown"; "Unnamed group"). Notifications clean again; file names, preview text and quoted names lose
bidi controls (live and history). Names render `unicode-bidi: isolate`, bodies `dir="auto"`.

- **Why**: security audit: invisible names impersonate.
- **Pinned by**: core/lib/lib.test.ts :: removes bidi override, embedding and isolate controls; can neutralise a
  spoofed filename extension; stripInvisible; core/backend/signal-cli/normalise/received.test.ts :: names and
  titles from the directory; core/services/NotificationService.test.ts :: names and ids that come from other
  people; core/backend/signal-cli/history/messages.test.ts :: strips bidi controls from attachment, quote
  attachment and preview text; ui/features/chat/message/MessageBody.test.tsx :: sets dir="auto" so RTL text
  renders in its own direction.

### V18. Contacts and groups after linking

Groups are re-listed after the phone's sync and at 5, 20, 60 s and 3 min after connect. Settings > Connection has
"Sync contacts and groups"; conversations note that pre-linking history is unavailable; history attachments offer
"Get from phone"; import never resurrects deleted requests or ended polls. A forced listing during one in flight
queues exactly one more, and the 10-minute freshness window counts from that last request.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: re-lists groups too; keeps checking while
  there are no groups yet, so a late sync still lands; a forced reload while a listing is in flight;
  ui/features/settings/pages/ConnectionPage.test.tsx :: calls sendSyncRequest, then re-lists;
  ui/features/chat/list/ConversationIntro.test.tsx; core/backend/signal-cli/directory.test.ts :: queues one
  follow-up for any number of forced loads during a request, started after it ends.

### V19. A reaction is one emoji

Kept only as one emoji grapheme of at most 32 UTF-16 units (pictograph with modifiers, flag, keycap), else
dropped quietly, live, synced or imported; a pill is at most 120 px and clips. It applies only to a message of the
conversation it names, and an older one (by its time) than that person's applied one is ignored; a removal is not
remembered, so a replayed older reaction still lands.

- **Why**: security audit: a 960-character "reaction" painted a fake message.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: reactions; core/lib/lib.test.ts ::
  isReactionEmoji; core/services/services.test.ts :: keeps a reaction only when it is a single emoji, whichever
  backend delivered it; core/backend/signal-cli/history/messages.test.ts :: keeps only single-emoji reactions;
  core/services/activity.test.ts :: ignores a reaction that names another chat than the one the message is in;
  core/domain/misc.test.ts :: ignores a reaction or removal older than the one already applied for that author.
- **Not pinned**: the pill width.

### V20. What one received message may carry

From others: at most 32 attachments, one link preview, one quoted attachment, 1000 reactions (a member who
already reacted can still change); the rest dropped quietly; history too.

- **Why**: security audit: 500 attachments each mounted a card.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: how much one message may carry;
  core/backend/signal-cli/history/messages.test.ts :: caps attachments, previews, quote attachments and
  reactions; core/domain/misc.test.ts :: keeps at most MAX_REACTIONS_PER_MESSAGE reactions, but still lets a
  member change theirs.

### V21. A time that is not a real time is replaced

A message, edit, line or reaction time that is not a positive whole number of ms within 8.64e15 is replaced by
server receive time, else Snowdrop's (live and history); formatters give "" for such values. A time naming another
message must be a positive whole number, else that part is dropped.

- **Why**: security audit: a time of 9e15 crashed the view.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: a sender time outside the Date range;
  numbers a sender controls; core/backend/signal-cli/history/messages.test.ts :: replaces a sent time beyond the
  Date range by the receive time, else now; replaces a zero sent time; core/domain/misc.test.ts :: time formatters
  with a value outside the Date range.

### V22. What a sender's numbers and a sync message may do

A disappearing timer is clamped to 0..4294967295 s. A message, typing or request answer with an empty or
non-text group id is dropped, never read as a DM. A sync message (sent elsewhere, reads, request answer,
verification, delete) is acted on only from our own devices.

- **Why**: security audit.
- **Pinned by**: core/backend/signal-cli/normalise/received.test.ts :: numbers a sender controls; a sync message
  from someone else; core/backend/signal-cli/history/messages.test.ts :: clamps a timer to what the protocol can
  carry; core/backend/signal-cli/normalise/normalise.test.ts :: is not acted on when it does not come from the
  user’s own device.

## H. Desktop shell, startup, storage

### H1. Linux AppImage UI freezes

The AppImage does not bundle the GL/EGL loaders (a 4 to 5 s first paint of Settings on Intel and Hyprland), uses
a Snowdrop-owned GStreamer registry warmed at startup, and points GStreamer at the bundled plugin scanner.

- **Pinned by**: src-tauri/src/appimage.rs.
- **Not pinned**: the excluded libraries in the build config and first-paint timing (needs the packaged app).

### H2. Window state is not restored

No saved window state is restored (`tauri-plugin-window-state` removed: a tiling compositor's "maximized" flag
made the window cover other tiles).

- **Pinned by**: platform/tauri/windowState.test.ts.

### H3. signal-cli is installed outside the vault's legacy folder

Installed under `<app data>/bin/signal-cli/<version>/`, never the folder the vault treats as legacy plaintext.
Legacy migration needs a `data/` directory and never runs over a vault with a manifest; vault sync touches only
`data/`, `attachments/`, `avatars/`, `stickers/`.

- **Why**: the linked account was once wiped on every launch.
- **Pinned by**: src-tauri/src/storage.rs :: legacy_detection_requires_a_data_subdirectory;
  migration_is_skipped_when_the_vault_already_has_a_manifest; sign_out_keeps_the_installed_signal_cli_binary;
  src-tauri/src/vault/sync.rs :: walk_skips_entries_outside_the_allowlisted_top_dirs.
- **Not pinned**: the account surviving a launch end to end (the vault e2e test needs `SNOWDROP_E2E_SIGNAL_CLI`).

### H4. The vault never deletes unviewed media

Media is restored lazily; a sync drops only media the session materialised and which then went missing. A WAL
database with a non-empty WAL is copied even if its `.db` is unchanged; media loads never wait on a sync.

- **Why**: data loss: every unviewed image was deleted after the first sync.
- **Pinned by**: src-tauri/src/vault/session.rs :: fresh_start_sync_does_not_delete_unhydrated_media;
  evicted_media_survives_a_subsequent_sync; sync_drops_media_actually_deleted_after_being_materialized;
  a_wal_only_change_is_synced_and_an_idle_wal_is_not_recopied;
  hydration_during_the_first_ever_sync_waits_instead_of_failing; src-tauri/src/vault/sync.rs ::
  syncs_a_wal_mode_database_with_an_open_writer.

### H5. Java signal-cli by default; native is opt-in

Native only with `SNOWDROP_SIGNAL_CLI_NATIVE=1` (it hung on `getHistoryDirectory` with a real account);
`SNOWDROP_SIGNAL_CLI_JVM=1` forces Java; Settings > Connection says which runs; a native failure is remembered for
that build.

- **Why**: user decision: native is shelved and opt-in.
- **Pinned by**: src-tauri/src/native_build.rs :: nothing_installed_or_not_asked_for_means_no_native_build;
  a_failure_is_remembered_for_that_build_only; src-tauri/src/config.rs ::
  resolves_configured_then_native_then_patched_then_downloaded_then_bundled_then_path.

### H6. signal-cli starts in parallel with the window

The shell remembers the last spawn-mode connect (never an account number) and starts signal-cli once storage is
open; the frontend reuses the child. Skipped for external daemons, no account or locked storage; erase and
sign-out clear it.

- **Why**: user request (startup speed).
- **Pinned by**: src-tauri/src/startup.rs.
- **Not pinned**: the startup-time benefit.

### H7. Quitting and relaunching

A new instance waits at most 10 s for the previous teardown. Quit does not wait on unanswered requests. The
close handshake flushes the last encrypted write (3 s fallback). Teardown runs every step even if one throws and
always disconnects; a backend attach finishing after teardown began is undone. The close handler is unregistered
when the storage gate unmounts.

- **Why**: data safety.
- **Pinned by**: platform/tauri/closeHandshake.test.ts; app/DesktopBootedApp.dispose.test.tsx;
  app/DesktopBootedApp.test.tsx; app/createSnowdrop.faulty.test.ts :: undoes a backend attach that finishes after
  dispose already ran; dispose runs every cleanup and disconnects the backend even when one cleanup throws;
  app/platform.test.ts :: returns a function that unregisters the handler; app/StorageGate.test.tsx ::
  unregisters the close handshake on unmount.
- **Not pinned**: the 10 s single-instance wait.

### H8. Microphone and paste are gated by gestures

The mic is granted only right after a real click or key press and every other webview permission is denied;
clipboard files need a native paste gesture; WebKit DNS prefetching is off.

- **Why**: security audit.
- **Pinned by**: src-tauri/src/mic_gate.rs; src-tauri/src/paste_gate.rs; src-tauri/src/webview_privacy.rs;
  app/indexHtml.test.ts :: turns DNS prefetching off, so visible link hosts are never resolved ahead of a click.

### H9. The signal-cli RPC is allow-listed in Rust

Only methods the UI calls are allowed (never one nothing calls); account-destroying and config methods and params
signal-cli would read as host file paths (in every spelling) are rejected; `updateConfiguration`,
`updateProfile`, `getAvatar`, `trust`, `listIdentities` are restricted to documented fields. (Exception: H19.)

- **Why**: security audit.
- **Pinned by**: src-tauri/src/rpc_guard.rs; src-tauri/src/commands.rs :: allows_every_method_the_ui_actually_calls;
  rejects_account_destroying_and_config_methods.

### H10. Cancel on quit or unmount

Long calls take a caller signal. Aborted before dispatch: not sent; after, for a mutating call: maybe sent (M4).
A Rust-side cancel ends the wait with "aborted" and never triggers the hang fallback.

- **Pinned by**: src-tauri/src/cancel.rs; platform/tauri/TauriTransport.test.ts; core/lib/abort.test.ts;
  app/deferredBackend.test.ts.

### H11. Retry reconnects; the user is never sent to the link screen

A remembered account that fails to load restarts signal-cli with backoff (2, 5, 15, 30 s), then reconnects every
minute; the user is never routed to the link screen. The offline banner promises only that a failed message can
be retried (nothing resends itself). A stream that gave up stores "connection lost" ("Lost the connection to the
signal-cli daemon.", Retry). For `unreachable`, `timeout`, `connection-lost`, `internal` and `io`, Snowdrop
reconnects itself (2, 4, 8, 16, 32, then 60 s, up to 10% jitter, reset on success; "Retrying automatically.";
Retry tries now). Errors needing the user are not retried; `account-unavailable` keeps its 60 s retry. Stops on
`SyncService.stop()` (sign-out, leave demo, backend replaced).

- **Why**: the link screen showed after a network blip.
- **Pinned by**: ui/features/chat/ConnectionBanner.test.tsx :: offline copy promises only what happens: a failed
  message can be retried; says the connection was lost when the event stream gave up; says it is retrying by
  itself while a try is planned; core/services/reconnect.test.ts; core/services/services.test.ts :: retries
  account-unavailable automatically every 60s, never routing to the link screen; a failed reconnect reports the
  error, and the next Retry tries again; platform/tauri/TauriTransport.test.ts :: retries a subscription while
  signal-cli is restarting, and gives up when it is missing; src-tauri/src/process.rs ::
  backs_off_exponentially_up_to_a_cap; journeys/test_connection.py ::
  the_banner_for_a_stream_that_gave_up_says_something_specific.

### H12. Logging

One redacted log (phone numbers, UUIDs, `sgnl://` URIs, long base64, home directory masked; control and bidi
characters stripped; capped; mode 0600; one 1 MiB rotation). Expected setup states log once at info; erase and
sign-out remove logs.

- **Why**: privacy.
- **Pinned by**: src-tauri/src/redact.rs; src-tauri/src/applog.rs; app/createSnowdrop.signalCli.test.ts :: logs
  "no account yet" once, at info, not three times; core/services/services.test.ts :: logs an expected setup state
  once, at info, instead of as an error.

### H13. Data directories are 0700

Data directories 0700, `signal-cli.log` 0600 (existing installs fixed too).

- **Why**: security audit.
- **Pinned by**: src-tauri/src/config.rs :: secure_dir_locks_a_directory_to_its_owner;
  secure_dir_fixes_a_directory_left_over_from_an_earlier_install.

### H14. Links open in the system browser

Only web and mail links open, in the system browser; the app navigates nowhere. The shell enforces this on the
main webview (`navigation.rs`, `on_navigation`): the app's own origins (`tauri://localhost`,
`http(s)://tauri.localhost`, the dev server in dev, and their `blob:` URLs, needed by `<a download>`) load;
`http(s)` is refused and handed to the browser through the same checks; all else is refused (logged without the
URL). New windows open nothing. Stray drops are cancelled (`app/strayDrops.ts`). Accepted residual: a URL the
`url` crate cannot parse passes Tauri's glue before the hook.

- **Why**: security audit: a dropped file or "Open Link" could replace the app with a fake unlock screen.
- **Pinned by**: src-tauri/src/commands.rs :: opens_only_web_and_mail_links; src-tauri/src/navigation.rs;
  app/strayDrops.test.ts; platform/tauri/TauriTransport.test.ts :: opens web links in the system browser instead of
  navigating; journeys/test_composer.py :: a_file_or_link_dropped_outside_the_chat_is_cancelled,
  a_file_dropped_on_the_chat_is_still_staged.
- **Not pinned**: the native context menu and a real file drop in the running app.

### H15. Linux notifications

One per conversation, replaced in place and closed when stale; markup escaped only where the server renders it;
one D-Bus connection.

- **Pinned by**: src-tauri/src/notifications.rs; platform/tauri/notifications.test.ts.

### H16. Storage gate and boot

Failed boot or status query offers "Try again". Unlock offers "Check keyring again" when no recovery key or
passphrase exists. An unreadable encrypted web cache is discarded when storage needs setup. Erase stops
persistence only after `eraseAll` succeeds; a failed restart shows a retry, never the destructive button again;
passphrase fields are cleared.

- **Why**: users were stranded.
- **Pinned by**: app/StorageGate.test.tsx; ui/features/onboarding/UnlockScreen.test.tsx, StorageSetup.test.tsx,
  StorageUnavailable.test.tsx and RestartRequiredScreen.test.tsx; ui/features/settings/pages/EncryptionSection.test.tsx.

### H17. Two storage tiers: config files and the encrypted store

Every persisted key is classified `config` or `private` in one table (`core/stores/settingsTiers.ts`; other data
in `PERSISTED_DATA_TIERS`). `config` only if its value cannot hold a conversation id, number, UUID, name, URL,
path or message text (look, behaviour toggles, keybinds, plugin on/off, themes, custom CSS); everything else and
unknown is `private`. Mixed keys are split (`plugins.*.enabled` config, `.settings` private). Desktop config is
plain files in `$XDG_CONFIG_HOME/snowdrop/` (`config.json`, `themes/*.json`, `custom.css`), written atomically
(symlinks stay), watched, and untrusted on read (import validation, sanitiser); a bad file keeps the last good
values and shows a notice. The first run moves keys out of the encrypted store only after the files are written
and read back; an existing `config.json` wins. Erase all local data deletes the folder (unlinking, never
following, a symlink); sign-out keeps it. The browser keeps everything in its storage.

- **Why**: dotfile tools (HyDE wallbash) must manage the look; nothing in the config tier may leak who you talk to.
- **Pinned by**: core/stores/settingsTiers.test.ts; app/persistedDataTiers.test.ts; app/configTier/*.test.ts;
  app/createSnowdrop.configTier.test.ts; src-tauri configdir.rs and storage.rs tests; EncryptionSection.test.tsx.

### H18a. Message details on every normal message

Offered on every message that did not fail (menu, More button, Ctrl+Enter, so Vim too). Shows what Signal Desktop
shows and Snowdrop knows: Sent, Received (others', local time received), Disappears in, From or recipients by
Read by / Delivered to / Sent to / Not delivered with dates, Files with name, type, size; clock format setting.
Not shown: View edits, copy timestamp, sealed-sender, safety number button, Viewed and Pending groups.

- **Pinned by**: core/domain/messageActions.test.ts; ui/features/chat/message/MessageDetails.test.tsx;
  MessageItem.test.tsx :: offers Message details on someone else's message too; core/domain/misc.test.ts :: says
  how long is left; journeys/test_dialogs.py :: message_details_for_our_message_and_for_one_from_someone_else.

### H18. One grouped message layout, profile pictures on by default

One chat layout: a sender change starts a group with a header (name, decorations, time); later messages sit at
one fixed content indent with their time in the gutter on hover or focus. Tight spacing, no row padding, 56px
gutter. There is no density setting: a stored `appearance.density` is ignored (config.json notes "Ignored
appearance.density" once, never errors or rewrites it). `showAvatarsInCompact` migrates to `showAvatars`
(boolean kept, else default). The TUI keeps one-line rows (`oneLine`, `data-oneline`) and never shows pictures.

**Pictures** (`appearance.showAvatars`, config tier) are on by default: a round 32px photo or initials, top
aligned with the name, on header rows only; clicking opens the author popover. The gutter keeps 56px (48px below
760px) with pictures off, so the indent never moves; then a reply draws no connector curve and a system line
starts at the text indent. The setting governs every picture of a person in the message list through one
component (`chat/message/ChatAvatar.tsx`: `ChatAvatar`, `ChatConversationAvatar`, `useShowAvatars`): gutter,
reply quote (16px colour dot without photo), poll voters, message details, message results (search, pinned,
mentions) and the conversation intro; off renders no avatar element. A chat file may not import `PersonAvatar` or
`ConversationAvatar` (a test reads the sources). Not governed: everything outside the message list.

**One vertical scale** (`--snowdrop-space-*`, in list padding as the virtualiser ignores margins): whatever starts
something (group, day separator, unread divider, system line) opens with 8px above and nothing below; inside a
message, attachments, reactions, previews, polls, stickers and quote are 4px apart. Day separator and unread
divider 28px.

**The gutter fits its time**: 64px with 12-hour times (`data-clock12`) and it grows with fonts above 15px; the
time keeps 4px from the text.

- **Why**: user decisions: a fixed indent reads better than the old compact mode; pictures on by default and the
  setting honoured everywhere in a chat.
- **Pinned by**: MessageItem.layout.test.tsx; message/ChatAvatar.test.tsx; core/stores/settings.test.ts and
  settingsTiers.test.ts; app/configTier/configFile.test.ts; bootAppearance.test.ts; QuoteHeader.test.tsx;
  journeys/test_layout.py (also :: the_gutter_time_fits_beside_the_message_in_12_hour_time,
  the_gutter_time_fits_at_the_largest_font_size). The journey harness seeds settings at the current schema version
  (an older seed is migrated, resetting `fontSize` and forcing link previews on).

### H18b. Zoom baseline, zoom and font steps, zoom keys, settings that stay put

The page is scaled by a base of 0.9 (`ZOOM_BASE`, `core/themes/zoom.ts`) so Zoom 100% looks like the old 90%:
`html { zoom }` = stored zoom x base (`effectiveZoom`, default `--snowdrop-zoom` 0.9); the list un-zoom (C3),
popovers, `--snowdrop-vw/vh` and `useMediaQuery` breakpoints follow. `appearance.zoom` (1 = 100%) is clamped to
0.67 to 2. **Zoom** is a dropdown (67, 75, 80, 90, 100, 110, 125, 150, 175, 200%) and **Font size** a dropdown
(12 to 18, 20, 24 px; default 15); an off-step value keeps working and shows the nearest step. Sliders remain only
where they do not move the layout (Saturation, plugin numbers): one that rescales the page runs from the pointer.

Zoom keys: Ctrl+= (Ctrl++, Ctrl+Shift+=) up, Ctrl+- down, Ctrl+0 100%, stepping from the nearest step, clamped,
working in the composer, Vim and over dialogs (`global`), rebindable (the extras are `aliases`, only while the
default key is kept), with a percentage notice. Ctrl/Meta + wheel steps one notch. The theme picker is a section
collapsed by default (UI state). Deleting a theme can be undone.

**Settings stay put**: every control keeps focus and stays within 2px when used (`journeys/test_settings_ux.py`,
full tier); exemptions are named in `EXEMPT` there (Zoom, Font size, Layout) plus file/colour choosers and
disabled controls. A settings row keeps its control at the top when its description follows its value
(`valueDescription`).

- **Why**: user decision.
- **Pinned by**: core/themes/zoom.test.ts; themes.test.ts :: applies the zoom under the base scale;
  core/stores/settings.test.ts; app/zoomCommands.test.ts; commands.test.ts; src/test/zoomKeys.test.tsx;
  vim.integration.test.tsx; AppearancePage.test.tsx; ThemeCards.test.tsx; shell.test.tsx; SettingRow.test.tsx;
  journeys/test_settings_ux.py and the zoom journeys in test_appearance.py and test_layout.py.

### H19. Large attachments go to signal-cli by path (patch 0030)

In spawn mode a file over 8 MiB goes by path, not as a base64 data URI. The shell stages it in
`$XDG_RUNTIME_DIR/snowdrop/outgoing` (0700, RAM-backed, same checks as the runtime dir; one 0700 folder of 128
random bits per file; files 0600), removes it when the send answers either way, and sweeps at start and exit.
`rpc_guard` accepts a path only for `attachment(s)`, only a regular file the scratch module staged
(`<root>/<32 hex>/<name>`, no links, no `..`). No RAM-backed folder: inline. Browser and external daemons use data
URIs and refuse over 14,000,000 bytes unless the backend reports patch 30+ (`largeRequests`, cap 100 MB). Patch
0030 answers a refused request line with -32700 and keeps running, and raises the string limit to 150,000,000.

- **Why**: a ~15 MB data URI passed signal-cli's JSON string limit and it exited, crashing every large send. A
  disk temp file is ruled out (RAM-only rule).
- **Pinned by**: src-tauri `attachment_scratch` and `rpc_guard` tests; SignalCliBackend.test.ts ("a big file");
  attachmentScratch.test.ts; patch 0030's JsonRpcReaderTest; the daemon-tier journey sending a ~20 MB video.

## G. signal-cli patches and their wire rules

Patch numbers were squashed and renumbered over time; numbers in code refer to the `history.N` version string.
The Java suites live in the patches and run with `scripts/build-signal-cli.sh --test`, not Vitest.

### G1. Ordered catching-up signal

The patched signal-cli announces `catchingUp` on the receive thread per new connection (after its first read,
before any envelope) and `caughtUp` when the queue drains. Build 21+ has the signal, 23+ ordered.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: reports the catching-up signal only on build
  21 or later; reports the ordered catching-up signal only on build 23 or later; maps a receiveCatchingUp SSE event
  to the catchingUp backend event, in order; still emits catchingUp at once, ahead of a held queue; a caughtUp from
  an earlier catch-up does not end a newer one.

### G2. Reading in Snowdrop syncs to the phone

Reading sends `sendReceipt --sync-only` on new builds; an older build never gets a sync-only call, because it
would send a real receipt.

- **Why**: privacy.
- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: asks signal-cli for syncOnly on a build with
  patch 0019; never sends a sync-only read to an older build; core/services/readSync.test.ts :: receipts off:
  sync-only, and an old signal-cli sends nothing at all.

### G3. A linked device does not blank your username

A linked device's account-record re-upload leaves username and username link as the primary wrote them.

- **Not pinned**: Java patch suite only (no Vitest test).

### G4. Attachment backfill timing

A failed download can be fetched again; pointers are stored before download; backfill requests stay pending up to
3 minutes in signal-cli, past the UI's 2, so Retry resends.

- **Pinned by**: ui/features/chat/message/useAttachmentUrl.test.tsx (D1, D2);
  ui/features/chat/message/backfillTiming.test.ts (the patch's window is longer than 2 and at most 10 minutes).

### G5. Attachment memory limits

`getAttachment` streams into the output; heap `-XX:MaxRAMPercentage=50` (no fixed `-Xmx`); temp files in
`<config>/snowdrop-tmp` (0700), never `/tmp`; periodic G1 cycles; `MALLOC_ARENA_MAX=2` on Linux unless set.

- **Why**: large attachments ran the daemon out of memory.
- **Pinned by**: src-tauri/src/config.rs :: spawn_env_caps_malloc_arenas_on_linux_when_unset;
  spawn_env_never_overrides_an_existing_malloc_arena_max; spawn_env_is_a_no_op_off_linux;
  core/backend/signal-cli/launchFlags.test.ts.
- **Not pinned**: the streaming (Java suite).

### G6. Stickers load on a real account

`retrieveSticker` re-reads after a pack download (bounded retries without the patch); `installKnownStickerPack`
installs by id and the key never crosses RPC; history stickers register uninstalled and unsynced.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: retries once for a live sticker; registers a
  history sticker pack, then gives a pre-0016 daemon its second call; stays bounded and reports the first failure
  when the sticker never resolves; lists installed packs, drops the key, and leaves out uninstalled ones.

### G7. Custom emoji delivery

Field 9000 is carried to the JSON-RPC envelope with its attachments downloaded; the deferred backend forwards it.

- **Pinned by**: app/deferredBackend.test.ts :: passes every argument of every member through unchanged, and
  returns the result; exposes every ChatBackend member; core/backend/signal-cli/params.test.ts :: adds customEmoji
  as {name, attachment} pairs.
- **Not pinned**: the serialised JSON (Java suite).

### G8. Profile edit updates the storage-service record

A profile edit updates the storage-service account record, and a stale remote record does not put the old name or
photo back before the upload lands.

- **Not pinned**: Java patch suite only.

### G9. Phone-side answers reach Snowdrop

Request answers and verifications reach Snowdrop; spam and block-and-spam are decoded; a group block applies
locally only.

- **Pinned by**: core/services/syncedAnswers.test.ts (TypeScript side).
- **Not pinned**: Java decoding.

## R. Data integrity and robustness

### R1. Never delete data on a wrong key or unreadable row

Unreadable stored messages do not block writes; `get` treats an unreadable row as absent, as mutations and pages
do (also custom emoji images, replaced by a new put); an unreadable message past its plaintext expiry is purged.
Unreadable outbox entries are skipped and kept, and one failing to restore does not stop others. A send
acknowledged but not stored retries the commit, shows as sent under its real id and is never resent. A stored
version that is not a whole number from 0 is corrupt: backup kept, defaults used, migration never loops.

- **Why**: data safety.
- **Pinned by**: core/services/services.test.ts :: one outbox entry failing to restore does not stop the others;
  retries the commit, so a transient failure leaves a normal sent message; is shown as sent, never offered for
  resend, and is completed on the next start; is completed after a restart even when the repository could not take
  the sent state; core/persistence/keyValue.test.ts :: treats a stored version that is not a whole number from 0 as
  corrupt; treats a stored version far below zero as corrupt;
  core/persistence/IdbMessageRepository.integrity.test.ts :: get treats an unreadable row as absent instead of
  throwing; purges an unreadable row whose expiry is past due, and keeps one that is not due;
  core/persistence/emojiImages.test.ts :: replaces a row it cannot read instead of keeping it forever;
  core/persistence/* tests; core/persistence/MessageRepository.test.ts (same contract in memory) :: lists expired
  messages soonest first, whatever order they were stored in; lists imported timers oldest first, by seq; moves a
  message to the conversation its update names; counts a duplicate id in one backfill batch once when numbering.

### R2. Deleting a conversation

Removes queued sends and abandons in-flight ones; remotely deleted messages drop previews, custom emoji and
failed recipients. A conversation gone for good loses what the interface held (open editor, parked edits, reply,
scroll position, unread marker, "scrolled up"; one list, `PER_CONVERSATION_STATE`) and its unread count and read
cursor, so it reopens clean.

- **Why**: data safety.
- **Pinned by**: core/stores/ui.test.ts :: loses all its per-conversation state, and the editor does not come back;
  closes an edit that is open in it; covers every per-conversation map the store has;
  core/stores/conversations.test.ts :: drops their unread and read cursors too; core/services/services.test.ts ::
  does not recreate a message in a conversation deleted while its send was in flight; core/domain/misc.test.ts ::
  a remote delete leaves no link preview, custom emoji or failed-recipient residue.
- **Not pinned**: `gone` ids are not cleared if the same id is stored again (no path does).

### R3. A failed delete for everyone restores the content

Without resurrecting a reaction removed meanwhile.

- **Pinned by**: core/services/services.test.ts :: a failed delete for everyone brings the content back and keeps
  what changed meanwhile; a failed delete does not bring back a reaction someone took back meanwhile.

### R4. Per-account local state

Spaces, pins, notes, drafts persist per scope (`demo` or `signal-cli:<account>`). Rebinding on account discovery
merges what was done under the pending placeholder, never from one real account into another; legacy keys migrate
once; switching account or daemon clears cached history first.

- **Why**: demo data appeared in a real account.
- **Pinned by**: app/dataScope.test.ts; app/createSnowdrop.signalCli.test.ts;
  ui/features/settings/pages/ConnectionPage.test.tsx :: clears this computer’s cached history before reloading,
  with a note in the confirm dialog.

### R5. Reload waits for encrypted settings writes

After switching backend, naming an account or a reset.

- **Pinned by**: app/createSnowdrop.test.ts :: waits for an asynchronously persisting store before reloading.

### R6. Event order

Incoming events apply in order through two queues; read receipts go out in their own ordered chain; initial sync
waits at most 5 s for the contact refresh, applying messages arriving meanwhile after; `caughtUp` is stamped with
its catch-up and queued behind earlier messages.

- **Pinned by**: core/services/eventPipeline.test.ts; core/services/checkpoint.test.ts;
  app/createSnowdrop.faulty.test.ts :: keeps connecting while listContacts is slow, parking live messages and
  applying them once ready.

### R7. Confirm dialogs

Show busy, cannot be dismissed while working, show a refusal inline, close when done, focus Cancel for danger.

- **Pinned by**: ui/primitives/ConfirmDialog.test.tsx.

### R8. Resource budgets

At most 8 conversations' history windows in memory; avatars and attachments within budgets; typing triggers no
vault sync. A load ending on a window never loaded leaves none behind, and one resolving after close and reopen is
discarded.

- **Pinned by**: core/services/services.test.ts :: closes the least-recently-opened conversation past the cap; a
  load that resolves after its conversation was closed and reopened is not current;
  core/stores/messages.test.ts :: leaves no stub window behind once the load that was in flight ends; D8.
- **Not pinned**: the shipped avatar budget (D6) and "typing never triggers a vault sync".

### R9. Typing indicators

Throttled, TTL expiry, cleared when the author's message lands; first name, never yourself; not sent to a request
or before the first privacy read.

- **Why**: Signal parity; privacy.
- **Pinned by**: core/stores/typing.test.ts; core/services/services.test.ts :: throttles typing and honours the
  setting and guards; expires typing indicators and clears them when the author’s message lands;
  ui/features/chat/lib/lib.test.ts :: describes one, two and several typers by first name, never yourself.

### R10. A refused storage write is not silent

A write a flow waits for fails the flow: `admin.persist()` (reload, Leave demo, Disconnect, sign-out) rejects and
the user stays (V13); the encrypted store's `flush()` rejects while a refused key is unwritten and tells
`createSnowdrop`. A background write that fails never breaks its change; one toast per session ("Couldn’t save
your changes: storage is full or blocked.") and it stays pending. A flow failing after `clearAccountData` turns
persistence back on (`admin.resumePersistence`; not erase or quit). A legacy plaintext value is removed only with
its encrypted write. A half-failed persistence open closes what it opened.

- **Why**: data loss: a full store failed silently.
- **Pinned by**: core/persistence/keyValue.test.ts :: when storage refuses a write;
  core/persistence/hydratedKeyValue.test.ts :: when the underlying storage refuses a write; keeps a legacy
  plaintext value when its encrypted write is refused, and flush rejects; removes a legacy plaintext value once its
  encrypted write succeeded; app/persistence.test.ts :: closes the database it opened when hydrating the storage
  fails; app/createSnowdrop.test.ts :: when storage refuses writes; the exit flush swallows a refused write, keeps
  the change pending, and stores it once writes work; ui/features/settings/pages/signOutFlow.test.ts :: turns
  persistence back on when a step after clearAccountData fails; stays in the app with an error when storage refuses
  the cleared choice; journeys/test_onboarding.py :: leaving_the_demo_with_storage_full_says_so.

### R11. Stored data is untrusted

Parsers treat keys `Object.prototype` has (`constructor`, `__proto__`) as ordinary, even under the frozen
prototype (one such plugin id once dropped every setting). An unknown stored theme id is the default theme,
selected. Stored Custom CSS and imported theme CSS pass the T3 sanitiser again at load.

- **Why**: security.
- **Pinned by**: core/stores/settings.test.ts :: stored data; core/stores/local.test.ts :: parses keys that
  Object.prototype already has; core/stores/spaces.test.ts :: stored spaces; core/services/sentMarkers.test.ts ::
  reads stored keys that Object.prototype already has; core/services/historyImport.test.ts :: stored import state.

### R12. Reset all settings resets what it says

Resets theme and appearance, keybinds, plugins, imported themes and Custom CSS; keeps privacy switches,
notifications, accessibility and connection, and the confirmation says "Your privacy, notification and
accessibility settings are kept."

- **Why**: privacy: switches a user turned off came back on.
- **Pinned by**: core/stores/settings.test.ts :: reset; ui/features/settings/pages/DataPage.test.tsx :: says what
  is kept, and keeps the privacy and notification switches when it resets; journeys/test_dialogs.py ::
  reset_all_settings_keeps_the_privacy_switches_the_user_turned_off.

### R13. A listing never overwrites a newer local change

A contact or group listing in flight when an event changed a conversation does not put the old value back or
announce it; replies from before a reconnect are dropped. A failed group re-list is retried once, else re-listed
on next use, still writing "The group was updated." and acknowledging. A contact refresh for the same unknown
sender or sync type at most once per ten minutes.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: listings that were in flight when an event
  landed; a group re-list that fails; refreshes an unknown author or sync type triggers;
  core/backend/signal-cli/directory.test.ts :: drops a single-group reply that was in flight across a reset.

### R14. An unreadable event, and a failed connect

An event the adapter cannot read through its own bug is logged by failure kind only (never its message) and the
resume position moves on. A failed connect leaves nothing behind. A Rust-failed stream is stopped before Retry (no
double events). A backend chunk that failed to load shows `error` and is imported again. A send failing for a
recipient with no number or ACI is reported as unknown contact; kinds named like Object.prototype members are
"unknown" or `internal`.

- **Pinned by**: core/backend/signal-cli/SignalCliBackend.test.ts :: an event that cannot be read; a connect that
  fails; platform/tauri/TauriTransport.test.ts :: SignalCliBackend over the desktop transport; maps the error kind
  to internal, not to an Object.prototype member; app/deferredBackend.test.ts :: an adapter that fails to load;
  app/backends.test.ts :: connectBackend after a failed load; core/backend/signal-cli/params.test.ts ::
  recipientFailures; summariseReadReplies; a receipt type named like an Object.prototype member.

## A. Accessibility

### A1. The app's Reduce motion wins over the OS, both ways

Settings > Accessibility > Reduce motion: system, on, off. On stops all motion; off keeps it even when the OS asks
for less. One place: `global.css` zeroes animation and transition durations and delays (third-party too) and the
duration tokens drop to 0 (`tokens.css`). A stylesheet answering the OS preference prefixes every selector in its
`@media (prefers-reduced-motion: reduce)` block with `:root:not([data-reduced-motion='off'])` and also stops for
`[data-reduced-motion='on']` (or is covered globally); the bare media query is never used.

- **Pinned by**: ui/styles/reducedMotion.test.ts; journeys/test_appearance.py ::
  toast_does_not_move_with_reduce_motion_on, reduce_motion_on_leaves_no_element_with_a_transition.

### A2. Every new message is announced once, and by one region

`LiveAnnouncer` alone announces, batched. Its two polite regions take turns (write the empty one, clear the
other), so identical text is still announced without a timer. The "N new messages" bar is an ordinary control, not
a live region. It follows the conversation whether or not the list is scrolled past the divider.

- **Pinned by**: ui/features/chat/list/LiveAnnouncer.test.tsx; ui/features/chat/list/NewMessagesBar.test.tsx;
  journeys/test_notifications.py :: two_identical_messages_are_both_announced,
  a_burst_below_the_new_messages_bar_is_announced_once_or_twice.

### A3. A toggle says its state one way

A button whose label says what pressing does (mute, search, member list and media buttons, a reaction pill) has no
`aria-pressed` (`IconButton labelSaysState`); one with a constant label (Emoji/My emoji, filter tags, "Pinned"
entries) keeps it.

- **Pinned by**: ui/primitives/IconButton.test.tsx; ui/features/sidebar/UserPanel.test.tsx :: has a mute button
  whose label says what it does; ui/features/chat/gallery/GalleryPanel.test.tsx :: has no aria-pressed on the
  header buttons whose label changes with their state; ui/features/chat/list/MessageList.test.tsx :: outlines own
  reactions and toggles on click.

### A4. Small ARIA rules

Gallery tabs name `aria-controls` only on the rendered tab's panel; the "Emoji collection" switch is a
`role="group"`; `danger` confirm dialogs are `alertdialog` (decided in `Modal`), else `dialog`. Left as they are:
caret-only composer focus, `aria-modal` (Radix hides the rest), no forced-colours rules, skip link or zoom shortcut.

- **Pinned by**: ui/features/chat/gallery/GalleryPanel.test.tsx :: opens from the header with four tabs;
  ui/primitives/EmojiPicker.test.tsx; ui/primitives/ConfirmDialog.test.tsx :: is an alertdialog when it asks about
  something destructive; journeys/test_dialogs.py :: leave_group_asks_in_an_alertdialog.

---

## Shared logic

Logic that could drift apart; each side is tested, not always across sides.

1. "Is the user looking at this chat": `SyncService.isViewing`, `NotificationService`, `useReadTracking` (C7).
2. Follow slack: `slackFor()` (`bottomPin.ts`) is shared by the pin and Virtuoso's threshold; the jump pill,
   `scrolledUp`, read tracking and follow-own-send each judge "at bottom" separately.
3. Attention: `attentionOf`, the `core/stores/views.ts` counts, the sidebar's collapsed visibility and keyboard walk.
4. Message actions: `MESSAGE_ACTIONS` covers key, command, menu and bar with intended differences; `SendService`
   re-checks the edit and delete windows.
5. Edit and delete limits: constants in `domain/editing.ts`, but the 48 h incoming drop is in `SyncService` and the
   delete window in `SendService` and `messageActions`.
6. Wording: `messageSummary` feeds notifications and announcer; the sidebar uses `conversation/preview.ts`
   (`messageWording.test.tsx` compares).
7. Links: `chat/lib/links.ts` (bare domains), composer preview extraction (explicit http(s)), `link_preview.rs`
   (https).
8. Backfill timing: UI about 2 min (`useAttachmentUrl`, `forward/media.ts`), signal-cli 3 min; "three outstanding"
   in `backfillGate` and three avatar calls are separate constants.
9. Build thresholds (`capabilities.ts`): `catchingUpSignal` 21, `orderedCatchingUp` 23, `deleteSync` 27, on the
   `history.N` number, so a re-squash changes gating.
10. Focus-on-open: `focusTargets`, the Vim policy, `focusComposerOnOpen` and each `openConversation` caller; nothing
    enumerates openers.
11. Phone-following settings: `stores/privacy.ts`, `PhonePrivacyService`, `usePhoneSetting`, `PrivacyPage`,
    `BehaviourPage`, `ComposerLinkPreview` each handle "not yet read".

Left as is: a browser-killed IndexedDB connection is only logged (a reload recovers);
`PendingOpsBuffer.restore()` does not re-apply age and per-author limits.

## Video

`SteadyVideo` is the only `<video>` in the app.

- **One engine error is not a bad file.** WebKitGTK 2.54 now and then calls a good file invalid
  (`MEDIA_ERR_SRC_NOT_SUPPORTED`, "atom has bogus size" in GStreamer's log): data from a read it dropped for a seek
  leaks into the next read. Seen in about 1 open in 45 at 20 MB and 1 in 10 to 15 at 43 MB, wherever the file keeps
  its index. The same URL plays the next time, so it is loaded again on the spot, from where it was; only the fourth
  failure at one place counts, and then the file is downloaded once more before "Couldn't display".
- **A retry never takes a URL away from another place that shows it**: the tile and the viewer share one
  (`AttachmentResolver`), and revoking it made each fail in turn.
- **Opening the viewer again is another try** at a video that could not be displayed.
- **One size from the start**: the message's width and height, fitted to the viewer in code; without them the video is
  not seen until its size is known. Not a blank poster of that size: it loads too, and the box is 300 x 150 till then.
- Pinned by `SteadyVideo.test.tsx`, `Lightbox.test.tsx`, `Attachments.test.tsx`, `params.test.ts` and
  `journeys/test_video.py`. The engine's own fault can't be made to happen, so the journey raises the error itself.

## Not pinned

G3 and G8 have no test (Java suite only). Other gaps are noted in their entries. Behaviour with no journey yet:
C2 (not reproducible in the runner), H1 (needs the packaged AppImage), and parts of M15 (narrow drawers: the member
drawer and things other than an archived row).
