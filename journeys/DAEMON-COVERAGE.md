# Daemon-tier coverage map

The mock tier (`test_*.py` without `daemon`, 290 `@journey` functions; a run counts 301 with the generated variants) drives Snowdrop through `__journey` fakes. The daemon tier
(`test_daemon*.py`, run with `npm run journeys -- --backend daemon`) drives the same build against the real snowdrop-daemon and
`fake-signal`. 41 daemon journeys existed before this map, round 1 added 10 and round 2 added 12 (63 now).

## UI-only mock files (no daemon version needed)

| File | Journeys | Why |
|---|---|---|
| test_appearance.py | 25 | themes, zoom, TUI shell, custom CSS, reduce motion |
| test_layout.py | 12 | spacing, gutters, pictures on or off |
| test_keyboard.py | 41 | focus and key handling (the backend only supplies messages the mock can fake as well) |
| test_vim.py | 15 | vim mode |
| test_sidebar.py | 35 | rows, spaces, archive, drawer, narrowing (local state) |
| test_list.py | 19 | scrolling, jumps, jumbo emoji (local rendering) |
| test_scrolling.py | 5 | scroll and unread position |
| test_send.py | 23 | where the list ends up after a send (the daemon tier has one such journey, `sending_in_a_long_daemon_chat...`, for the real round trip) |
| test_config_tier.py | 4 | config.json and theme files |
| test_settings_ux.py | 1 | settings focus |
| test_onboarding.py | 4 | the demo, storage errors |
| test_dialogs.py | 63 | focus and closing rules of dialogs; the backend events they use (phone blocks, edits, leaves) are the sync events covered below |
| test_composer.py | 20 | staging, drafts, pickers (backend-dependent parts are covered below) |

## Backend-dependent areas

"Mock" names the mock journeys; "Daemon" the daemon journey that covers the same behaviour on the real daemon.
"added" is round 1, "added (2)" round 2.

| Area | Daemon journeys | Status |
|---|---|---|
| Send text, reply, quote | `we_reply_and_the_contact_receives_it`, `a_reply_reaches_the_contact_as_a_quote...` | covered |
| Send edit, delete for everyone | `an_edit_reaches...`, `deleting_for_everyone_reaches...` | covered |
| Send delete for me | `deleting_a_message_for_me_removes_it_here_and_tells_our_phone` | added |
| Send reaction | `a_reaction_from_the_hover_bar...` | covered |
| Send mention (group) | `a_mention_picked_in_a_group...` | covered |
| Send attachment, 20 MB video | `a_file_with_a_caption...`, `a_20_mb_video...` (the size is checked) | covered |
| Send sticker | `a_sticker_picked_from_the_picker...` | covered |
| Send voice note | none | mock-only: the journey browser has no microphone |
| Send link preview | `a_link_we_send_carries_its_preview_to_the_contact` | added (2). Snowdrop builds the preview and passes it with the send; the daemon fetches no page. The journey build answers the page fetch with a made-up preview for example domains only and contacts nothing |
| Receive link preview | `a_link_preview_a_contact_sends_shows_as_a_card` | added (2) |
| Failed send, retry | `a_send_the_server_refuses_fails_and_retry_delivers_it` | added |
| Untrusted identity on send | `a_contact_who_reinstalls...`, `send_anyway_after_a_contacts_key_changed...` | covered, send anyway added |
| Receive text, quote, mention, file, image, edit, delete, sticker, reaction | `test_daemon_receiving.py`, `test_daemon.py` | covered |
| Receive voice note | `a_voice_note_from_a_contact_is_drawn_as_a_voice_note` | added |
| Receive view-once | `a_view_once_picture_says_to_open_it_on_the_phone...` | added (the app shows a note, no picture) |
| Typing, delivery and read receipts | `a_typing_indicator...`, `delivery_and_read_receipts...`, `typing_in_the_composer...`, `opening_a_chat_sends_read_receipts...` | covered |
| Catch-up banner | `messages_queued_before_the_page_connects...` | by design the daemon sends no catching-up signal over HTTP (D31); the app's own quiet-period hold is covered there. Mock `test_catch_up.py` journeys (6) use signals the daemon does not send |
| Connection lost and back | `a_dropped_connection_then_a_new_message...`, `the_daemon_going_away_shows_the_banner...` | covered, banner added |
| Expiry, disappearing timers | `setting_the_disappearing_timer...`, `a_contact_setting_the_disappearing_timer...`, `a_message_under_a_disappearing_timer_goes...` | covered, expiry added |
| Notifications | `a_message_in_another_chat_is_announced...` | added (mock `test_notifications.py`: hold rules on the mock catch-up are mock-only) |
| Message requests: accept, delete | `accepting_...`, `deleting_a_message_request...`, `a_strangers_message_is_a_message_request` | covered |
| Block, unblock | `blocking_a_contact_and_unblocking...` | covered |
| Contacts: names, pictures | `a_contacts_profile_name_and_picture_show...`, `our_phones_contact_list_names_and_pictures_a_contact`, `a_contact_who_renames_themself...` | added (2) |
| Safety numbers: change line, verify | `a_contact_who_reinstalls...`, `a_safety_number_marked_verified_is_unverified_again...` | covered, verify added (2) |
| Groups: create, rename, add and remove members, leave | `test_daemon_groups.py` | covered |
| Groups: members changed by someone else | `a_member_added_and_one_removed_by_someone_else...` | added |
| Groups: picture, making an admin, announcement-only (both sides), group link on and off | `a_photo_chosen_for_a_group...`, `making_a_member_an_admin...`, `letting_only_admins_send...`, `a_group_where_only_admins_may_send...`, `turning_the_group_link_on_and_off...` | added (2) |
| Account: profile name, photo | `test_daemon_account.py` | covered |
| Account: username (set, remove) | none | no surface: Snowdrop only finds others by username |
| Account: list of linked devices | none | no surface: Snowdrop only tells you where the phone lists them |
| Settings: read receipts | `turning_off_read_receipts...` | covered |
| Settings: typing indicators | `turning_off_typing_indicators...` | added (also checks nothing is sent after) |
| Settings: sealed sender | none | mock-only: the setting has no page control |
| History transferred at link | `linking_to_a_phone_that_hands_over_its_history_shows_the_older_messages` | added (2) |
| Onboarding and linking | `linking_snowdrop_to_a_phone...` | covered |

## Findings

- Round 1: fake-signal's clock started at the fake's start time and ticked 1 ms per message, so messages looked sent before the page
  launched and the app (correctly) did not announce them. Fixed in the fake (`Clock::live`).
- The member-list journey took 22 s because the fake's group edits sent no group update message, so the list only caught up on
  Snowdrop's later group listings (5 s and 20 s after connecting). Real clients send the message. Fixed in the fake; a user does
  not wait that long.
- Snowdrop bug: one message in a transferred history with a sent time no number can hold (sender-chosen) failed the whole chat,
  which stayed on loading placeholders. Fixed in `signal-cli/history` (`sentTime`).
- Daemon bug: `updateGroup` took an avatar only as a file path, while Snowdrop sends a `data:` URI (as signal-cli accepts), so
  setting a group photo failed. Fixed in the daemon (`sending/editing.rs`).
- Daemon bug: a contacts sync was announced before it was applied, so Snowdrop could re-list too early and keep the old names
  (seen once in four tier runs). Fixed in the daemon (`Hooks::contacts_syncs`).
- Journey helper race: Escape in the composer of a still-unread chat marks it read and stays there, by design. `focus_message`
  now waits for the chat to be read.
- For a decision: a member we remove is not sent the group update, as under signal-cli (daemon DECISIONS D54). Their app learns
  of it when it next fetches the group.
