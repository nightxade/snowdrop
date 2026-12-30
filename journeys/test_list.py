"""The message list's own behaviour in real layout: following new messages, settling rows, history paging."""
from common import (
    AT_BOTTOM,
    COMPOSER,
    DISTANCE,
    JUMP_PILL,
    LAST_MESSAGE,
    MESSAGE,
    SCROLLER,
    SLACK,
    click_text,
    emit,
    fill,
    is_current,
    open_conversation,
    quiet,
    send,
    scroll_to_distance,
    settle,
)
from functools import partial

from harness import journey as _journey

# These journeys are about scrolling, jumps and rows that move: they run with motion on.
journey = partial(_journey, motion=True)


def top_of(message_id):
    return f'document.querySelector(\'[data-message-id="{message_id}"]\')?.getBoundingClientRect().top'


MIDDLE_MESSAGE = f"""(() => {{
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  const mid = s.top + s.height / 2;
  const rows = [...document.querySelectorAll({MESSAGE!r})];
  rows.sort((a, b) => Math.abs(a.getBoundingClientRect().top - mid) - Math.abs(b.getBoundingClientRect().top - mid));
  return rows[0].getAttribute('data-message-id');
}})()"""


def open_via_switcher(page, name):
    """Ctrl+K, a name, Enter: the way to a chat that is not in the home list (it is in another space)."""
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast(name)
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.querySelectorAll({MESSAGE!r}).length > 0')


# Ends once the list has not moved for ten frames: a wheel's scroll glides on after the last notch.
STILL = (
    f'const s = document.querySelector({SCROLLER!r}); let top = s.scrollTop, same = 0; '
    'while (same < 10) { await new Promise(requestAnimationFrame); same = s.scrollTop === top ? same + 1 : 0; top = s.scrollTop; } '
    'return 1;'
)


def wheel_up(page, px):
    """The reader turns the wheel up from the end, a little: the newest message is partly out of sight, and well
    within half a page. The list is at rest there."""
    page.wait_for(AT_BOTTOM)
    page.scroll(SCROLLER, -px)
    page.eval(STILL)
    page.expect(f'{DISTANCE} >= {px} - 2 && {DISTANCE} < {SLACK}', f'not a little way up: {page.eval(DISTANCE)}')


def react(page, from_end):
    """Someone reacts to the message `from_end` back from the newest: its row grows."""
    rows = f'[...document.querySelectorAll({MESSAGE!r})]'
    target = page.eval(f'{rows}.at({-1 - from_end}).getAttribute("data-message-id")')
    author, _, sent_at = target.rpartition(':')
    emit(page, 'reaction', {
        'conversationId': page.eval('__journey.conversationId("dm-priya")'),
        'targetAuthorId': author,
        'targetSentAt': int(sent_at),
        'reaction': {'authorId': author, 'emoji': '\N{PARTY POPPER}', 'at': 1},
        'remove': False,
    })
    page.wait_for(f'document.querySelector(\'[data-message-id="{target}"]\').textContent.includes("\N{PARTY POPPER}")')


@journey()
def a_reader_a_little_way_up_is_never_pulled_down(page):
    """A small turn of the wheel up from the end, and the message being read stays exactly where it is when a message arrives (the jump pill says so), when someone reacts to the newest one and when the composer grows. Back at the end, the next message is followed."""
    open_conversation(page, 'dm-priya')
    fill(page)
    wheel_up(page, 80)
    anchor = page.eval(MIDDLE_MESSAGE)
    before = page.eval(top_of(anchor))
    held = f'Math.abs({top_of(anchor)} - {before}) < 2'

    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', text: 'below you' }), 1)")
    page.wait_for(f'!!document.querySelector({JUMP_PILL!r})')
    page.expect_stays(held, 800)
    react(page, 0)
    page.expect_stays(held, 800)
    page.click(COMPOSER)
    for _ in range(6):
        page.key('Enter', ['shift'])
    page.wait_for(f'document.querySelector({COMPOSER!r}).clientHeight > 100')
    page.expect_stays(held, 800)

    page.scroll(SCROLLER, 4000)
    page.wait_for(f'{AT_BOTTOM} && !document.querySelector({JUMP_PILL!r})')
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', text: 'followed again' }), 1)")
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("followed again") && {AT_BOTTOM}')


@journey()
def a_reader_who_goes_up_with_the_keys_is_never_pulled_down(page):
    """Going a few messages up with the arrow keys, until the newest is partly out of sight, is leaving the end too: a message that arrives moves nothing."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    page.eval(f'return ({LAST_MESSAGE}.focus(), 1)')
    for _ in range(60):  # it moves once the focus is past the top of the view
        page.key('ArrowUp')
        page.eval(STILL)
        if page.eval(f'{DISTANCE} > 30'):
            break
    page.expect(f'{DISTANCE} > 30 && {DISTANCE} < {SLACK}', f'not a little way up: {page.eval(DISTANCE)}')
    anchor = page.eval(MIDDLE_MESSAGE)
    before = page.eval(top_of(anchor))
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', text: 'below you' }), 1)")
    page.wait_for(f'!!document.querySelector({JUMP_PILL!r})')
    page.expect_stays(f'Math.abs({top_of(anchor)} - {before}) < 2', 800)


@journey()
def a_message_out_of_sight_below_a_reader_a_little_way_up_is_unread(page):
    """A message that arrives below a reader who is a little way up stays unread until they come down to it."""
    unread = "__journey.state().conversations.find((c) => c.key === 'dm-priya').unread"
    open_conversation(page, 'dm-priya')
    fill(page)
    wheel_up(page, 80)
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', text: 'below you' }), 1)")
    page.wait_for(f'{unread} === 1')
    page.scroll(SCROLLER, 4000)
    page.wait_for(f'{AT_BOTTOM} && {unread} === 0')


@journey()
def a_list_moved_by_nobody_still_follows(page):
    """A list that lost its end by itself (moved by script, with no input) goes on following: the next message brings the end back into view."""
    open_conversation(page, 'dm-priya')
    fill(page)
    scroll_to_distance(page, 100)
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', text: 'and back' }), 1)")
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("and back") && {AT_BOTTOM}')


NEWEST_IN_VIEW = f"""(() => {{
  const m = {LAST_MESSAGE};
  const s = document.querySelector({SCROLLER!r});
  if (!m || !s) return false;
  const a = m.getBoundingClientRect(), b = s.getBoundingClientRect();
  return a.top >= b.top - 2 && a.bottom <= b.bottom + 2;
}})()"""


# A row that is measured late (an image or a font arriving after it rendered): the newest one grows by 400 px.
GROW_NEWEST = f"""const m = {LAST_MESSAGE}; m.style.minHeight = (m.getBoundingClientRect().height + 400) + 'px'; return 1;"""


@journey()
def opened_at_the_bottom_stays_there(page):
    """A chat opened at its end holds the end when its newest row grows after it was measured, and when the composer grows under it: the newest message is still whole and in view."""
    open_conversation(page, 'dm-priya')
    page.wait_for(NEWEST_IN_VIEW)
    page.expect_stays(NEWEST_IN_VIEW, 600)
    page.eval(GROW_NEWEST)
    page.wait_for(f'{NEWEST_IN_VIEW} && {AT_BOTTOM}')
    page.expect_stays(f'{NEWEST_IN_VIEW} && {AT_BOTTOM}', 800)
    # The composer growing shrinks the list: it was holding the end, so it still does.
    page.click(COMPOSER)
    for _ in range(6):
        page.key('Enter', ['shift'])
    page.wait_for(f'document.querySelector({COMPOSER!r}).clientHeight > 100')
    page.wait_for(f'{NEWEST_IN_VIEW} && {AT_BOTTOM}')


@journey()
def opened_at_the_unread_divider_is_not_pulled_down(page):
    """A chat opened at its first unread message is not pinned to the bottom while its rows settle, even when its end lies within half a page: the view stays at the divider (also when a row below grows) and the unread messages stay unread."""
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 45, text: 'while you were away' })")
    page.wait_for("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 45")
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    page.eval('new Promise((r) => setTimeout(r, 500))')  # rows settle
    top = page.eval(f'document.querySelector({SCROLLER!r}).scrollTop')
    page.eval(GROW_NEWEST)
    page.expect_stays(f'Math.abs(document.querySelector({SCROLLER!r}).scrollTop - {top}) < 2 && {DISTANCE} > 200', 1500)
    page.expect("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 45", 'the unread messages were marked read unseen')


@journey()
def composer_growing_under_a_scrolled_up_reader_keeps_their_place(page):
    """A reader scrolled well above the end who types a long message in the composer (it grows under the list) is not pulled down: the message being read stays where it was and the list is not re-pinned to the end (C5)."""
    open_conversation(page, 'dm-priya')
    fill(page)
    scroll_to_distance(page, page.eval(SLACK) + 400)
    anchor = page.eval(MIDDLE_MESSAGE)
    top = page.eval(top_of(anchor))
    scroll_top = page.eval(f'document.querySelector({SCROLLER!r}).scrollTop')
    page.click(COMPOSER)
    for _ in range(6):
        page.key('Enter', ['shift'])
    page.wait_for(f'document.querySelector({COMPOSER!r}).clientHeight > 100')
    held = f'Math.abs({top_of(anchor)} - {top}) < 3 && Math.abs(document.querySelector({SCROLLER!r}).scrollTop - {scroll_top}) < 3 && {DISTANCE} > 100'
    page.wait_for(held)
    page.expect_stays(held, 800)


# The unread divider is in view, near the top edge of the list (it opens a little below it, not at it).
DIVIDER_NEAR_TOP = f"""(() => {{
  const d = document.querySelector('[data-snowdrop=new-divider]');
  const s = document.querySelector({SCROLLER!r});
  if (!d || !s) return false;
  const gap = d.getBoundingClientRect().top - s.getBoundingClientRect().top;
  return gap >= 0 && gap < 100;
}})()"""
INTRO = '!!document.querySelector("[data-snowdrop=conversation-intro]")'


def opened_at_the_divider_with_older_history(page, count):
    page.eval(f"__journey.deliver({{ conversation: 'dm-ines', count: {count}, text: 'while you were away' }})")
    page.wait_for(f"__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= {count}")
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    page.wait_for(DIVIDER_NEAR_TOP)
    page.eval('new Promise((r) => setTimeout(r, 1500))')  # the rows settle, and any older page would have landed
    page.expect(DIVIDER_NEAR_TOP, 'the view is no longer at the unread divider')
    page.expect(f"__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= {count}", 'the unread messages were marked read unseen')
    # The reader moves the list up: the older history loads then, and the conversation's start is reachable.
    for _ in range(8):
        page.scroll(SCROLLER, -3000)
        if page.eval(INTRO):
            break
    page.expect(INTRO, 'the older history did not load once the reader scrolled up')


@journey()
def opened_at_the_unread_divider_stays_when_older_history_loads(page):
    """A chat with 70 unread messages and older history behind them opens at its divider and stays there: the divider is the first row loaded, and an older page that landed would move it (it is wherever the loaded unread run starts), so the page waits for the reader to scroll up, which then loads it."""
    opened_at_the_divider_with_older_history(page, 70)


@journey()
def opened_at_a_short_unread_run_stays_when_older_history_loads(page):
    """With 45 unread messages (a run a little taller than the list, in this layout) the divider is not the first row, so the reader is further from the edge: the chat opens at the divider and stays there while rows settle."""
    opened_at_the_divider_with_older_history(page, 45)


@journey(query='mockBulkMessages=400')
def scrolling_up_loads_older_messages_without_a_jump(page):
    """In a long chat, scrolling up to a screen or two from the top of what is loaded brings in older messages before the reader reaches it, and the message being read does not move when they arrive."""
    open_via_switcher(page, 'Engineering')
    page.wait_for(AT_BOTTOM)
    page.scroll(SCROLLER, -600)  # a real wheel to start with
    page.eval('__journey.setLoadDelay(300)')
    scroller = f'document.querySelector({SCROLLER!r})'
    for page_no in range(1, 4):
        # Near the top of what is loaded, but not at it: inside the prefetch distance, not at the wall.
        page.eval(f'const s = {scroller}; s.scrollTop = 1200; return 1;')
        page.eval('new Promise((r) => setTimeout(r, 250))')
        height = page.eval(f'{scroller}.scrollHeight')
        anchor = page.eval(MIDDLE_MESSAGE)
        before = page.eval(top_of(anchor))
        page.wait_for(f'{scroller}.scrollHeight > {height} + 500', 20000)
        page.eval('new Promise((r) => setTimeout(r, 400))')  # the new rows settle
        page.expect(f'Math.abs({top_of(anchor)} - {before}) < 3', f'page {page_no}: the message being read moved when older ones arrived')
        page.expect(f'{scroller}.scrollTop > 300', f'page {page_no}: the view was thrown to the top')


@journey(query='mockBulkMessages=400')
def second_far_back_search_result_is_reached(page):
    """History loaded back through a long chat, Ctrl+F finds 18 messages; the oldest result is clicked and the list lands on it; the field is used again and a middle result is clicked: the list lands on that one too, with focus on it (C14)."""
    open_via_switcher(page, 'Engineering')
    scroller = f'document.querySelector({SCROLLER!r})'
    intro = 'document.querySelector("[data-snowdrop=conversation-intro]") !== null'
    last = page.eval(f'{scroller}.scrollHeight')
    for _ in range(60):
        page.eval(f'const _ = 0; {scroller}.scrollTop = 0; return 1')
        # Older messages come in as the top is reached, until the start of the chat (its intro) shows.
        page.wait_for(f'{scroller}.scrollHeight !== {last} || {intro}', 5000)
        if page.eval(intro):
            break
        last = page.eval(f'{scroller}.scrollHeight')
    page.eval(f'const _ = 0; {scroller}.scrollTop = {scroller}.scrollHeight; return 1')
    quiet(page, animations=False)
    results = 'document.querySelectorAll("[data-snowdrop=search-panel] [data-search-result]")'
    for pick in (-1, 12):
        if pick == -1:
            page.key('f', ['ctrl'])
        else:
            page.click('[data-snowdrop=search-panel] input')
        field = 'document.querySelector("[data-snowdrop=search-panel] input")'
        page.wait_for(f'document.activeElement === {field}')
        # The old query is selected outright: a Ctrl+A under load could arrive before the field had it.
        page.eval(f'const _ = 0; {field}.select(); return 1')
        page.key('BackSpace')
        page.wait_for(f'{field}.value === ""')
        page.type_fast('quick recap')
        page.wait_for(f'{results}.length === 18')
        page.eval(f'const r = [...{results}].at({pick}); r.setAttribute("data-journey-pick", ""); r.scrollIntoView({{ block: "center" }}); return 1')
        quiet(page, animations=False)
        page.click('[data-journey-pick]')
        page.eval('const _ = 0; document.querySelector("[data-journey-pick]")?.removeAttribute("data-journey-pick"); return 1')
        page.wait_for(ON_A_MESSAGE, 10000)
        quiet(page, animations=False)
        page.expect_stays(ON_A_MESSAGE, 300)
        if pick == -1:
            page.expect(ON_A_MESSAGE, 'the oldest found message was not reached')
        else:
            page.expect(ON_A_MESSAGE, 'the second found message was not reached')


ON_A_MESSAGE = f'document.activeElement?.closest({MESSAGE!r}) != null'


NEWEST_ID = f'document.querySelector({SCROLLER!r}) && ({LAST_MESSAGE})?.getAttribute("data-message-id")'


@journey(query='mockBulkMessages=400')
def newer_pages_load_while_scrolling_down_after_a_jump(page):
    """After a jump to a message far back, scrolling down with the wheel brings in newer pages before the reader reaches the end of what is loaded, until the newest message is reached (C6)."""
    open_via_switcher(page, 'Engineering')
    page.wait_for(AT_BOTTOM)
    newest = page.eval(NEWEST_ID)
    page.key('f', ['ctrl'])
    field = 'document.querySelector("[data-snowdrop=search-panel] input")'
    page.wait_for(f'document.activeElement === {field}')
    page.type_fast('quick recap')
    results = 'document.querySelectorAll("[data-snowdrop=search-panel] [data-search-result]")'
    page.wait_for(f'{results}.length > 0')
    page.eval(f'const r = [...{results}].at(-1); r.setAttribute("data-journey-pick", ""); r.scrollIntoView({{ block: "center" }}); return 1')
    quiet(page, animations=False)
    page.click('[data-journey-pick]')
    page.eval('const _ = 0; document.querySelector("[data-journey-pick]")?.removeAttribute("data-journey-pick"); return 1')
    page.wait_for(ON_A_MESSAGE, 20000)
    quiet(page, animations=False)
    page.expect(f'({NEWEST_ID}) !== {newest!r}', 'the jump did not leave the present: nothing to page in')
    for _ in range(80):
        if page.eval(f'({NEWEST_ID}) === {newest!r} && {DISTANCE} < 400'):
            break
        page.scroll(SCROLLER, 4000)
        settle(page, 60)
    page.expect_soon(f'({NEWEST_ID}) === {newest!r}', 'scrolling down never brought in the newest messages')


@journey(query='mockBulkMessages=400')
def sending_after_a_jump_far_back_shows_the_new_message(page):
    """After a jump to a message far back (the list no longer ends at the present), typing and sending brings the list to the present and ends on the new message, in view (C3)."""
    open_via_switcher(page, 'Engineering')
    page.wait_for(AT_BOTTOM)
    newest = page.eval(NEWEST_ID)
    page.key('f', ['ctrl'])
    field = 'document.querySelector("[data-snowdrop=search-panel] input")'
    page.wait_for(f'document.activeElement === {field}')
    page.type_fast('quick recap')
    results = 'document.querySelectorAll("[data-snowdrop=search-panel] [data-search-result]")'
    page.wait_for(f'{results}.length > 0')
    page.eval(f'const r = [...{results}].at(-1); r.setAttribute("data-journey-pick", ""); r.scrollIntoView({{ block: "center" }}); return 1')
    quiet(page, animations=False)
    page.click('[data-journey-pick]')
    page.eval('const _ = 0; document.querySelector("[data-journey-pick]")?.removeAttribute("data-journey-pick"); return 1')
    page.wait_for(ON_A_MESSAGE, 20000)
    quiet(page, animations=False)
    page.expect(f'({NEWEST_ID}) !== {newest!r}', 'the jump did not leave the present')
    page.click(COMPOSER)
    page.type_fast('sent from far back')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("sent from far back") && {NEWEST_IN_VIEW}', 5000)
    page.expect_stays(NEWEST_IN_VIEW, 1500)
    page.wait_for(f'!{LAST_MESSAGE}.hasAttribute("data-pending")')
    quiet(page, animations=False)
    page.expect_stays(f'{NEWEST_IN_VIEW} && {AT_BOTTOM}', 1000)




HOVER_BAR = '[data-snowdrop=hover-bar]'


def under_pointer(page):
    """JS for the message row under the pointer, which `page.hover` left at the centre of the list."""
    r = page.rect(SCROLLER)
    x, y = r['x'] + r['w'] / 2, r['y'] + r['h'] / 2
    return f'document.elementFromPoint({x}, {y})?.closest({MESSAGE!r})'


@journey()
def hover_follows_a_pointer_the_list_scrolls_under(page):
    """With the pointer still, rows scroll under it, even far enough for the hovered row to leave the page: one row shows the hover bar at a time, the one under the pointer, and the old one is not still hovered when it comes back."""
    open_conversation(page, 'dm-priya')
    fill(page, count=150)  # grouped rows are short: enough to carry the hovered row out of range
    page.hover(SCROLLER)  # the centre of the list: some row is under it
    row = under_pointer(page)
    one_bar = f'document.querySelectorAll({HOVER_BAR!r}).length === 1 && {row}?.querySelector({HOVER_BAR!r}) !== null'
    page.wait_for(one_bar)
    scroller = f'document.querySelector({SCROLLER!r})'
    page.scroll(SCROLLER, -250)
    page.wait_for(one_bar, 3000)
    first = page.eval(f'{row}.getAttribute("data-message-id")')
    page.expect_stays(f'document.querySelectorAll({HOVER_BAR!r}).length === 1 && document.querySelectorAll("[data-message-active]").length === 1', 300)
    # The hovered row is carried out of the rendered range, then back, the pointer still where it was.
    page.eval(f'const s = {scroller}; window.__top = s.scrollTop; s.scrollTop = s.scrollTop - 2500; return 1;')
    page.wait_for(f'!document.querySelector(\'[data-message-id="{first}"]\')', 3000)
    # Where the jump ends depends on the fonts: on a date line there is no row under the pointer, so go a little on.
    page.eval(f'if (!{row}) {scroller}.scrollTop -= 60; return 1;')
    page.wait_for(one_bar, 3000)
    page.eval(f'const s = {scroller}; s.scrollTop = window.__top + 70; return 1;')
    page.wait_for(f'!!document.querySelector(\'[data-message-id="{first}"]\')', 3000)
    page.wait_for(one_bar, 3000)
    page.expect_stays(f'{one_bar} && document.querySelectorAll("[data-message-active]").length === 1', 400)


def reply_to_current(page, text):
    """With a message current: R, the reply, Enter, and wait for it to be sent."""
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.type_fast(text)
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r}) && !{LAST_MESSAGE}.hasAttribute("data-pending")')


@journey()
def one_row_flashes_after_a_jump(page):
    """Clicking a quote flashes the message it quotes; clicking another quote while that one still flashes moves the flash: never two rows flashing."""
    open_conversation(page, 'dm-priya')
    send(page, 'alpha')
    send(page, 'bravo')
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('ArrowUp')  # alpha
    page.wait_for(is_current(1))
    reply_to_current(page, 'to alpha')
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('ArrowUp')  # bravo
    page.wait_for(is_current(1))
    reply_to_current(page, 'to bravo')
    ids = page.eval(f'[...document.querySelectorAll({MESSAGE!r})].slice(-4).map((e) => e.getAttribute("data-message-id"))')
    alpha, bravo, to_alpha, to_bravo = ids
    flashing = '[...document.querySelectorAll("[data-flash]")].map((e) => e.getAttribute("data-message-id"))'
    page.click(f'[data-message-id="{to_bravo}"] [data-snowdrop=message-quote] button')
    page.wait_for(f'{flashing}.includes({bravo!r})')
    page.click(f'[data-message-id="{to_alpha}"] [data-snowdrop=message-quote] button')  # inside the first flash's 1.6 s
    page.wait_for(f'{flashing}.includes({alpha!r})')
    page.expect_stays(f'{flashing}.length <= 1', 1000)
    page.expect(f'{flashing}.length === 1 && {flashing}[0] === {alpha!r}', 'the flash did not move to the message quoted last')


def body_of(text):
    """JS for the message body that reads exactly `text`."""
    return (
        f'[...document.querySelectorAll({MESSAGE!r} + " [data-snowdrop=message-body]")]'
        f'.find((b) => b.textContent.trim() === {text!r})'
    )


FONT_PX = 'parseFloat(getComputedStyle(%s).fontSize)'


@journey()
def jumbo_emoji_are_shown_large(page):
    """A message of just emoji is shown large, at least twice the size of a plain line."""
    open_conversation(page, 'dm-priya')
    for text in ('😀🎉', 'a plain line'):
        page.eval(f"__journey.deliver({{ conversation: 'dm-priya', exact: true, text: {text!r} }})")
    page.wait_for(f'!!{body_of("a plain line")}')
    page.expect(f'{FONT_PX % body_of("😀🎉")} > 2 * {FONT_PX % body_of("a plain line")}', 'an emoji-only message is not shown large')


@journey()
def jumbo_exceptions_and_inline_custom_emoji(page):
    """A heart with its emoji selector is large, a message of digits or plain text is not, and a custom emoji in a sentence flows inline at the size of the text."""
    open_conversation(page, 'dm-priya')
    for text in ('\u2764\ufe0f', '2024', 'a plain line'):
        page.eval(f"__journey.deliver({{ conversation: 'dm-priya', exact: true, text: {text!r} }})")
    page.eval("__journey.deliver({ conversation: 'dm-priya', customEmoji: true, text: 'party time :partyblob: again' })")
    plain = FONT_PX % body_of('a plain line')
    page.wait_for(f'!!{body_of("a plain line")} && {LAST_MESSAGE}?.textContent.includes("again")')
    page.expect(f'{FONT_PX % body_of(chr(0x2764) + chr(0xfe0f))} > 2 * {plain}', 'an emoji with the selector is not shown large')
    page.expect(f'{FONT_PX % body_of("2024")} === {plain}', 'digits alone are shown large')
    inline = f'{LAST_MESSAGE}.querySelector("[data-snowdrop=message-body]")'
    page.wait_for(f'!!{inline}.querySelector("img")')
    page.expect(
        f'(() => {{ const b = {inline}, i = b.querySelector("img"); const ib = i.getBoundingClientRect(), bb = b.getBoundingClientRect();'
        f' const px = parseFloat(getComputedStyle(b).fontSize); const lines = bb.height / parseFloat(getComputedStyle(b).lineHeight);'
        ' return getComputedStyle(i.parentElement).display.startsWith("inline") && ib.height > px && ib.height < 1.5 * px && lines < 1.5 && ib.top >= bb.top - 1 && ib.bottom <= bb.bottom + 1; })()',
        'the custom emoji does not sit in the line of text',
    )


COLOR_OF_TOKEN = """(token) => { const p = document.createElement('span'); p.style.color = `var(${token})`;
  document.body.appendChild(p); const c = getComputedStyle(p).color; p.remove(); return c; }"""


@journey()
def pending_message_is_muted_with_a_clock(page):
    """While a message is still sending its text is muted (not faded) and it carries a clock; once sent it reads like any other message."""
    open_conversation(page, 'dm-priya')
    page.eval('__journey.setSendDelay(2500)')
    page.click(COMPOSER)
    page.type_fast('on its way')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("on its way") && {LAST_MESSAGE}.hasAttribute("data-pending")')
    body = f'{LAST_MESSAGE}.querySelector("[data-snowdrop=message-body]")'
    color = f'getComputedStyle({body}).color'
    token = f'({COLOR_OF_TOKEN})'
    page.expect(f'{color} === {token}("--snowdrop-text-muted")', 'the pending text is not in the muted colour')
    page.expect(f'getComputedStyle({LAST_MESSAGE}).opacity === "1" && getComputedStyle({body}).opacity === "1"', 'a pending message is faded')
    page.expect(f'!!{LAST_MESSAGE}.querySelector(\'[class*="_pendingMark_"] svg\') && {LAST_MESSAGE}.textContent.includes("Sending")', 'a pending message has no "Sending" clock')
    page.wait_for(f'!{LAST_MESSAGE}.hasAttribute("data-pending")', 6000)
    page.expect(f'{color} === {token}("--snowdrop-text") && !{LAST_MESSAGE}.querySelector(\'[class*="_pendingMark_"]\')', 'the sent message still looks pending')


# ------------------------------------------------------------------ live events from the network


@journey()
def reaction_on_a_message_above_the_view_does_not_move_the_reader(page):
    """Reading older messages with the chat scrolled up, rows above the view change size (reactions, a tall edit, a delete): the message being read stays where it is."""
    open_conversation(page, 'dm-priya')
    fill(page, 'dm-priya', 60)
    page.wait_for(AT_BOTTOM)
    page.scroll(SCROLLER, -1350)  # window px: 1500 layout px at the default zoom
    quiet(page, animations=False)
    reading = page.eval(f"""(() => {{
      const top = document.querySelector({SCROLLER!r}).getBoundingClientRect().top;
      return [...document.querySelectorAll({MESSAGE!r})].find((m) => m.getBoundingClientRect().top >= top).getAttribute('data-message-id');
    }})()""")
    above = page.eval(f"""(() => {{
      const ids = [...document.querySelectorAll({MESSAGE!r})].map((m) => m.getAttribute('data-message-id'));
      return ids.slice(0, ids.indexOf({reading!r})).slice(-3);
    }})()""")
    page.expect(f'{len(above)} >= 2', 'the journey needs rendered messages above the one being read')
    before = page.eval(top_of(reading))
    conversation = page.eval('__journey.conversationId("dm-priya")')
    for message in above:
        author, _, sent = message.rpartition(':')
        emit(page, 'reaction', {'conversationId': conversation, 'targetAuthorId': author, 'targetSentAt': int(sent),
                                'reaction': {'authorId': author, 'emoji': '🎉', 'at': int(sent) + 10}, 'remove': False})
        settle(page, 300)
    page.expect_soon(f'Math.abs({top_of(reading)} - {before}) < 2', 'the message being read moved when messages above it got reactions')
    # Two changes back to back, closer together than the list's quiet period.
    for message in above[:2]:
        author, _, sent = message.rpartition(':')
        emit(page, 'reaction', {'conversationId': conversation, 'targetAuthorId': author, 'targetSentAt': int(sent),
                                'reaction': {'authorId': author, 'emoji': '👍', 'at': int(sent) + 20}, 'remove': False})
        settle(page, 30)
    settle(page, 400)
    page.expect_soon(f'Math.abs({top_of(reading)} - {before}) < 2', 'the message being read moved when two messages above it changed in quick succession')
    first, last = above[0].rpartition(':'), above[-1].rpartition(':')
    emit(page, 'messageEdited', {'conversationId': conversation, 'authorId': first[0], 'targetSentAt': int(first[2]),
                                 'body': 'a much longer edit ' * 60, 'ranges': [], 'editedAt': int(first[2]) + 1000})
    settle(page, 300)
    page.expect_soon(f'Math.abs({top_of(reading)} - {before}) < 2', 'the message being read moved when a message above it was edited to a tall one')
    emit(page, 'messageDeleted', {'conversationId': conversation, 'authorId': last[0], 'targetSentAt': int(last[2])})
    settle(page, 300)
    page.expect_soon(f'Math.abs({top_of(reading)} - {before}) < 2', 'the message being read moved when a message above it was deleted')




# ------------------------------------------------------------------ marked unread and the new-messages bar (S8)

DINES = "__journey.state().conversations.find((c) => c.key === 'dm-ines')"
PRIYA = "__journey.state().conversations.find((c) => c.key === 'dm-priya')"


def mark_unread_from_its_row(page, key):
    """The chat's own sidebar row, Shift+F10, "Mark as unread" (a keyboard user's way, focus staying out of the chat)."""
    row = f'[data-snowdrop=sidebar] [data-conversation-id="{page.eval(f"__journey.conversationId({key!r})")}"]'
    page.eval(f'(document.querySelector({row!r}).focus(), 1)')
    page.wait_for(f'document.activeElement === document.querySelector({row!r})')
    page.key('F10', ['shift'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    click_text(page, '[role=menu] [role=menuitem]', 'Mark as unread')
    page.wait_for('!document.querySelector("[role=menu]")')


@journey()
def marked_unread_open_chat_holds_until_the_reader_interacts(page):
    """"Mark as unread" on the chat that is open holds while messages arrive in it (they are not read for the user); the first scroll, key in the list, or typing in the chat ends it, and what arrived is read then."""
    open_conversation(page, 'dm-priya')
    quiet(page, animations=False)
    steps = (
        ('a scroll', lambda: page.scroll(SCROLLER, 50)),
        ('a key in the list', lambda: (page.eval(f'([...document.querySelectorAll({MESSAGE!r})].at(-1).focus(), 1)'), page.key('ArrowDown'))),
        ('typing', lambda: (page.eval(f'(document.querySelector({COMPOSER!r}).focus(), 1)'), page.type('x'))),
    )
    for name, interact in steps:
        mark_unread_from_its_row(page, 'dm-priya')
        page.wait_for(f'{PRIYA}.hasUnread === true')
        page.eval("__journey.deliver({ conversation: 'dm-priya', text: 'arrives while marked unread' })")
        page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("arrives while marked unread")')
        page.expect_stays(f'{PRIYA}.hasUnread === true', 800)
        interact()
        page.wait_for(f'{PRIYA}.hasUnread === false && {PRIYA}.unread === 0', 3000)
        page.eval("new Promise((r) => setTimeout(r, 200))")


@journey()
def marked_unread_open_chat_is_cleared_by_reopening_it(page):
    """"Mark as unread" on the open chat, then the chat is left and opened again: the flag is gone."""
    open_conversation(page, 'dm-priya')
    quiet(page, animations=False)
    mark_unread_from_its_row(page, 'dm-priya')
    page.wait_for(f'{PRIYA}.hasUnread === true')
    open_conversation(page, 'dm-ines')
    open_conversation(page, 'dm-priya')
    page.wait_for(f'{PRIYA}.hasUnread === false', 3000)


BAR = '[data-snowdrop=new-messages-bar]'


@journey()
def new_messages_bar_comes_back_for_messages_that_arrive_after_mark_as_read(page):
    """A chat opened at its 80 unread messages, scrolled past the divider: the bar says 80 new messages; "Mark as read" hides it; two more messages arrive while the reader is still scrolled up: the bar returns and says 2 (what is unread now)."""
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 80, text: 'while you were away' })")
    page.wait_for(f'{DINES}.unread >= 80')
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    page.wait_for(DIVIDER_NEAR_TOP)
    quiet(page, 30, animations=False)
    page.wait_for(DIVIDER_NEAR_TOP)
    # Past the divider, well short of the end (80 grouped rows are only ~1700 px tall).
    page.eval(f'(document.querySelector({SCROLLER!r}).scrollTop += 300, 1)')
    quiet(page, animations=False)
    page.wait_for(f'!!document.querySelector({BAR!r})', 3000)
    page.expect(f'parseInt(document.querySelector({BAR!r}).textContent) === {DINES}.unread && {DINES}.unread >= 80', 'the bar does not count the unread messages')
    click_text(page, f'{BAR} button', 'Mark as read')
    page.wait_for(f'!document.querySelector({BAR!r}) && {DINES}.unread === 0', 3000)
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 2, text: 'after you marked it read' })")
    page.wait_for(f'{DINES}.unread === 2', 3000)
    page.wait_for(f'!!document.querySelector({BAR!r})', 3000)
    page.expect(f'document.querySelector({BAR!r}).textContent.startsWith("2 new messages")', 'the bar does not say how many are unread now')


