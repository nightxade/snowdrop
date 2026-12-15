"""Sending (DECISIONS C3): the list follows your own message to the bottom, wherever you were, however the page is set up, and ends on it with the usual gap under it."""
from functools import partial
from pathlib import Path

from common import AT_BOTTOM, COMPOSER, DISTANCE, LAST_MESSAGE, SCROLLER, fill, open_conversation, quiet, scroll_to_distance, send, stage_file
from harness import journey as _journey

SHOTS = Path(__file__).parent / 'shots'

# Sending is about the list moving to the new message: a user has motion on (the follow is a smooth scroll).
journey = partial(_journey, motion=True)

# The newest message is fully inside the list's visible area.
LAST_IN_VIEW = f"""(() => {{
  const m = {LAST_MESSAGE}.getBoundingClientRect();
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  return m.top >= s.top - 1 && m.bottom <= s.bottom + 1;
}})()"""


def type_and_enter(page, text):
    """What the user does: click the composer, type, press Enter. Returns at once, without waiting for the send."""
    page.click(COMPOSER)
    page.type_fast(text)
    page.key('Enter')


def sent_and_shown(page, text, within=2500, animations=True):
    """The message `text` is the newest and fully in view within `within` ms, and stays so, also once its send has completed."""
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r}) && {LAST_IN_VIEW}', within)
    page.expect_stays(LAST_IN_VIEW, 1000)
    page.wait_for(f'!{LAST_MESSAGE}.hasAttribute("data-pending")')
    quiet(page, animations=animations)
    page.expect_stays(f'{LAST_IN_VIEW} && {DISTANCE} < 3', 1000)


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
    """Scrolled up by less than half a page (inside the follow slack), sending shows the new message in full."""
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
