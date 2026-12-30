"""Sending (DECISIONS C3): the list follows your own message to the bottom, wherever you were, however the page is set up, and ends on it with the usual gap under it."""
from functools import partial
from pathlib import Path

from common import AT_BOTTOM, COMPOSER, DISTANCE, LAST_MESSAGE, MESSAGE, PNG, SCROLLER, fill, open_conversation, painted, quiet, scroll_to_distance, send, stage_file
from harness import journey as _journey

SHOTS = Path(__file__).parent / 'shots'

# Sending is about the list moving to the new message: a user has motion on (the follow is a smooth scroll).
journey = partial(_journey, motion=True)

# The newest message is fully inside the list's visible area.
LAST_IN_VIEW = f"""(() => {{
  const m = {LAST_MESSAGE}.getBoundingClientRect();
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  const c = document.querySelector({COMPOSER!r}).getBoundingClientRect();
  return m.top >= s.top - 1 && m.bottom <= s.bottom + 1 && m.bottom <= c.top + 1;
}})()"""


def type_and_enter(page, text):
    """What the user does: click the composer, type, press Enter. Returns at once, without waiting for the send."""
    page.click(COMPOSER)
    page.type_fast(text)
    page.key('Enter')


def sent_and_shown(page, text, within=2500, animations=True):
    """The message `text` is the newest and fully in view within `within` ms, and stays so, also once its send has completed."""
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r}) && {LAST_IN_VIEW}', within)
    page.expect_stays(painted(LAST_IN_VIEW), 1000)
    page.wait_for(f'!{LAST_MESSAGE}.hasAttribute("data-pending")')
    quiet(page, animations=animations)
    page.expect_stays(painted(f'{LAST_IN_VIEW} && {DISTANCE} < 3'), 1000)


@journey()
def send_a_message(page):
    """Type and press Enter: the message lands at the bottom, in view, and the composer keeps focus."""
    open_conversation(page, 'dm-priya')
    send(page, 'hello from the journey', keys=True)
    page.wait_for(LAST_IN_VIEW)
    page.expect(f'document.activeElement === document.querySelector({COMPOSER!r})', 'the composer lost focus')


@journey()
def sending_in_a_long_chat_shows_the_message_with_no_further_input(page):
    """A chat long enough to scroll, at its bottom: type and send; the new message is fully above the composer within a short time and stays there."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    type_and_enter(page, 'a message that must be seen')
    sent_and_shown(page, 'a message that must be seen')


@journey()
def sending_a_little_scrolled_up_shows_the_message(page):
    """Scrolled up by less than half a page (the end just out of view), sending shows the new message in full."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    half = page.eval(f'Math.round(document.querySelector({SCROLLER!r}).clientHeight / 2)')
    scroll_to_distance(page, half - 60)
    type_and_enter(page, 'sent from a little way up')
    sent_and_shown(page, 'sent from a little way up')


@journey()
def sending_far_up_still_shows_the_message(page):
    """Even well up the history, sending shows the new message (sending scrolls to it wherever the reader was)."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop = 0; return 1;')
    quiet(page)
    page.wait_for(f'{DISTANCE} > 400')
    type_and_enter(page, 'sent from far up')
    sent_and_shown(page, 'sent from far up', 4000)


@journey()
def sending_an_image_whose_height_settles_later_shows_it_in_full(page):
    """A message with a picture: its row changes height once the picture has loaded, and the list still ends on it."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    stage_file(page, 'p.png', image=True)
    type_and_enter(page, 'with a picture')
    sent_and_shown(page, 'with a picture')


@journey()
def sending_several_quickly_ends_on_the_last(page):
    """Three messages sent one right after the other: the list ends on the last one, in view."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.click(COMPOSER)
    for n in (1, 2, 3):
        page.type_fast(f'quick {n}')
        page.key('Enter')
    sent_and_shown(page, 'quick 3', 3000)


@journey()
def sending_from_a_chat_opened_at_its_unread_divider_shows_the_message(page):
    """A chat opened at its unread divider far above the end: answering without scrolling shows the new message in full."""
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 70, text: 'while you were away' })")
    page.wait_for("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 70")
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    quiet(page, animations=False)
    page.expect(f'{DISTANCE} > 300', 'the chat opened at its end, not at the divider')
    type_and_enter(page, 'answering the unread')
    sent_and_shown(page, 'answering the unread', 4000, animations=False)


@journey()
def a_tall_draft_under_a_list_at_its_end_keeps_the_end_in_view_and_sends(page):
    """A draft of several lines typed fast (the composer grows under the list a line at a time) leaves the newest message in view; sending it ends on the new message."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.click(COMPOSER)
    for n in range(1, 6):
        page.type_fast(f'line {n} of the draft')
        page.key('Enter', ['shift'])
    page.type_fast('last line of the draft')
    page.wait_for(f'document.querySelector({COMPOSER!r}).clientHeight > 100')
    page.wait_for(f'{LAST_IN_VIEW} && {AT_BOTTOM}', 3000)
    page.expect_stays(f'{LAST_IN_VIEW} && {AT_BOTTOM}', 800)
    page.key('Enter')
    sent_and_shown(page, 'last line of the draft', 3000)


RICH_HISTORY = f"""(async () => {{
  const id = __journey.conversationId('dm-priya');
  const peer = id.slice(3);
  const png = 'data:image/png;base64,{PNG}';
  const long = 'A longer message that wraps over several lines in the list, the way a real conversation does. '.repeat(4);
  let at = Date.now();
  for (let i = 1; i <= 36; i++) {{
    at += 1;
    const kind = i % 6;
    const attachments = kind === 3
      ? [{{ id: 'rich-' + i, contentType: 'image/png', fileName: 'p' + i + '.png', size: 300, url: png, width: 640, height: 480 }}]
      : kind === 5
        ? [{{ id: 'rich-' + i, contentType: 'image/png', fileName: 'p' + i + '.png', size: 300, url: png }}]
        : [];
    __journey.emit('message', {{
      id: peer + ':' + at, conversationId: id, authorId: peer, sentAt: at, receivedAt: at,
      body: kind === 1 ? long : kind === 2 ? 'ok' : 'rich ' + i,
      ranges: [], attachments, reactions: [], status: 'read', kind: 'normal',
    }});
    await new Promise((r) => setTimeout(r, 15));
  }}
  return 1;
}})()"""


def rich_history(page):
    """A conversation like a real one: long wrapped messages, short ones, pictures with and without known dimensions."""
    page.eval('return (void ' + RICH_HISTORY + ', 1)')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("rich 36")', 30000)


def slow_send_in_a_long_chat(page, delay, text):
    """A real signal-cli answers a send after hundreds of ms to seconds (the mock answers at once)."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval(f'__journey.setSendDelay({delay})')
    type_and_enter(page, text)
    sent_and_shown(page, text, 2500)


@journey()
def sending_in_a_realistic_history_after_a_slow_answer_shows_the_message(page):
    """A history of long, short and picture messages (some pictures settle their height late), a send answered after a second."""
    open_conversation(page, 'dm-priya')
    rich_history(page)
    page.wait_for(AT_BOTTOM, 6000)
    quiet(page)
    page.eval('__journey.setSendDelay(1000)')
    type_and_enter(page, 'sent into a real history')
    sent_and_shown(page, 'sent into a real history', 2500)


@journey()
def answering_a_few_unread_messages_over_a_slow_answer_shows_the_message(page):
    """A chat with a few unread messages (the New divider a few rows above the end): sending a reply reads them, the divider goes, and the reply stays in view."""
    open_conversation(page, 'dm-ines')
    fill(page, 'dm-ines', 30)
    page.wait_for(AT_BOTTOM)
    open_conversation(page, 'dm-priya')
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 3, text: 'while you were away' })")
    page.wait_for("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 3")
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    quiet(page)
    page.eval('__journey.setSendDelay(1000)')
    type_and_enter(page, 'answering the few unread')
    sent_and_shown(page, 'answering the few unread', 3000)


def open_long_chat(page):
    """The 400-message chat (stored history in pages of 50, as a real account has), opened with Ctrl+K."""
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast('Engineering')
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.querySelectorAll({MESSAGE!r}).length > 0')
    page.wait_for(AT_BOTTOM)
    quiet(page, animations=False)


@journey(query='mockBulkMessages=400&mockLatencyMs=60')
def sending_in_a_long_stored_chat_over_a_slow_answer_shows_the_message(page):
    """A chat with 400 stored messages (older pages still unloaded), slow history and a send answered after a second."""
    open_long_chat(page)
    page.eval('__journey.setLoadDelay(300)')
    page.eval('__journey.setSendDelay(1000)')
    type_and_enter(page, 'into the long stored chat')
    sent_and_shown(page, 'into the long stored chat', 2500, animations=False)


@journey()
def sending_after_reading_up_the_list_and_wheeling_back_down_shows_the_message(page):
    """The reader wheels up a few messages, wheels back to the end, types and sends (answered after a second): the new message is in view."""
    open_conversation(page, 'dm-priya')
    rich_history(page)
    page.wait_for(AT_BOTTOM, 6000)
    page.eval('__journey.setSendDelay(1000)')
    page.scroll(SCROLLER, -500)
    page.scroll(SCROLLER, 2000)
    page.wait_for(AT_BOTTOM, 3000)
    type_and_enter(page, 'back from reading up')
    sent_and_shown(page, 'back from reading up', 3000)


@journey()
def a_slow_send_with_a_picture_shows_the_message(page):
    """A picture sent over a slow answer: its pending row is in view while it waits, and the settled row is too."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval('__journey.setSendDelay(1000)')
    stage_file(page, 'p.png', image=True)
    type_and_enter(page, 'slow picture')
    sent_and_shown(page, 'slow picture', 2500)


@journey()
def several_slow_sends_end_on_the_last(page):
    """Three messages sent one after the other, each answered after a second: the list ends on the last, in view."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval('__journey.setSendDelay(1000)')
    page.click(COMPOSER)
    for n in (1, 2, 3):
        page.type_fast(f'slow {n}')
        page.key('Enter')
    sent_and_shown(page, 'slow 3', 4000)


@journey()
def a_tall_draft_sent_over_a_slow_answer_shows_the_message(page):
    """A draft of several lines, sent and answered after a second: the composer shrinks back and the message is still in view."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval('__journey.setSendDelay(1000)')
    page.click(COMPOSER)
    for n in range(1, 6):
        page.type_fast(f'line {n} of the slow draft')
        page.key('Enter', ['shift'])
    page.type_fast('last line of the slow draft')
    page.wait_for(f'{LAST_IN_VIEW} && {AT_BOTTOM}', 3000)
    page.key('Enter')
    sent_and_shown(page, 'last line of the slow draft', 3000)


@journey()
def a_slow_reply_shows_the_message(page):
    """A reply (the composer shows the quoted message, and loses the bar when it is sent) answered after a second."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval('__journey.setSendDelay(1000)')
    page.eval('const rows = document.querySelectorAll("[data-snowdrop=message]"); rows[rows.length - 1].focus(); return 1;')
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")', 3000)
    type_and_enter(page, 'replying slowly')
    sent_and_shown(page, 'replying slowly', 3000)


@journey()
def a_send_answered_after_a_second_still_shows_the_message(page):
    """Real signal-cli takes about a second to answer a send: the message is in view while it waits, and still after the row settles."""
    slow_send_in_a_long_chat(page, 1200, 'answered slowly')


@journey()
def a_send_answered_within_the_follow_scroll_still_shows_the_message(page):
    """The answer lands while the smooth follow of the pending row is still moving."""
    slow_send_in_a_long_chat(page, 120, 'answered mid-scroll')


def send_twice_in_a_long_chat(page):
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    for n in (1, 2):
        type_and_enter(page, f'zoomed {n}')
        sent_and_shown(page, f'zoomed {n}')


@journey(settings={'appearance': {'zoom': 1.25}})
def sending_zoomed_in_a_quarter_shows_the_message(page):
    """Zoom 125%: the list's own measure of its height agrees with its scroll position, so the end of the list is the end: sending, twice, ends on the new message, in view."""
    send_twice_in_a_long_chat(page)
    page.shot(SHOTS / 'send-zoomed.png')


@journey(settings={'appearance': {'zoom': 1.5}})
def sending_zoomed_in_by_half_shows_the_message(page):
    """Zoom 150%: sending, twice, ends on the new message, in view."""
    send_twice_in_a_long_chat(page)


@journey(settings={'appearance': {'zoom': 0.8}})
def sending_zoomed_out_shows_the_message(page):
    """Zoom 80%: sending, twice, ends on the new message, in view."""
    send_twice_in_a_long_chat(page)


# The gap under the newest message in layout px (DECISIONS C3: one value, the footer's 20 px).
GAP_UNDER_NEWEST = f"""(() => {{
  const m = {LAST_MESSAGE}.getBoundingClientRect();
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  return (s.bottom - m.bottom) / parseFloat(getComputedStyle(document.documentElement).zoom);
}})()"""


def at_every_zoom(zoom):
    """Registers the journey for one page zoom (the Appearance steps, and 0.95 as the slider once stored)."""

    def zoomed_chat_follows_and_sends(page):
        # Clicked by script: at 175% and 200% the window is narrow and the sidebar a drawer whose footer covers the lower rows.
        conversation = page.eval("__journey.conversationId('dm-priya')")
        page.eval(f'const _ = 0; document.querySelector(\'[data-conversation-id="{conversation}"]\').click(); return 1;')
        page.wait_for(f'!!document.querySelector({COMPOSER!r}) && document.querySelectorAll({MESSAGE!r}).length > 0')
        fill(page)
        page.wait_for(AT_BOTTOM, 4000)
        quiet(page)
        page.expect(f'Math.abs({GAP_UNDER_NEWEST} - 20) <= 2', 'the gap under the newest message is not the footer\'s 20 px after the arrivals were followed')
        type_and_enter(page, 'sent at this zoom')
        sent_and_shown(page, 'sent at this zoom')
        page.expect(f'Math.abs({GAP_UNDER_NEWEST} - 20) <= 2', 'the gap under the sent message is not the footer\'s 20 px')

    zoomed_chat_follows_and_sends.__name__ = f'at_zoom_{int(round(zoom * 100))}_arrivals_and_a_send_end_on_the_newest_message'
    zoomed_chat_follows_and_sends.__doc__ = f'Page zoom {zoom}: after 40 arrivals the list ends on the newest message with the usual gap, and so does a send.'
    return journey(settings={'appearance': {'zoom': zoom}})(zoomed_chat_follows_and_sends)


for _zoom in (0.67, 0.75, 0.8, 0.9, 0.95, 1, 1.1, 1.25, 1.5, 1.75, 2):
    at_every_zoom(_zoom)


@journey()
def sending_after_many_two_line_messages_at_100_percent_ends_fully_in_view(page):
    """Two-line rows are 37.1 px, not 37: a virtualiser that rounds each row leaves the end of 60 of them several px short. The arrivals are followed to the end, and a send ends fully in view above the composer."""
    open_conversation(page, 'dm-priya')
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', count: 60, spacingMs: 10, text: 'first line\\nsecond line' }), 1)")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("second line 60")', 30000)
    page.eval('new Promise((r) => setTimeout(r, 1500))')
    page.expect(f'{DISTANCE} < 3', 'the arrivals were not followed to the very end')
    page.expect(f'{LAST_IN_VIEW}', 'the newest two-line message is not fully in view')
    type_and_enter(page, 'sent after the two-line rows')
    sent_and_shown(page, 'sent after the two-line rows')


@journey()
def a_chat_opened_again_ends_at_its_very_end(page):
    """A long chat left and opened again (its rows measured at a different time than the first mount) settles at its very end, not a few px short: the newest message fully above the composer, which a send then keeps."""
    open_conversation(page, 'dm-ines')
    fill(page, 'dm-ines', 30)
    # Read to the end before leaving: a chat left with its newest arrivals unseen opens again at its unread divider instead (C7).
    page.wait_for(AT_BOTTOM)
    page.wait_for('__journey.state().conversations.find((c) => c.key === "dm-ines").unread === 0')
    open_conversation(page, 'dm-priya')
    fill(page, 'dm-priya', 30)
    open_conversation(page, 'dm-ines')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("filler 30")')
    page.eval('new Promise((r) => setTimeout(r, 700))')
    page.expect(f'{DISTANCE} <= 1', 'the reopened chat settled short of its end')
    page.expect(LAST_IN_VIEW, 'the newest message is not fully in view')
