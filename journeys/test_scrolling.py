from common import JUMP_PILL, MESSAGE, SCROLLER, LAST_MESSAGE, fill, open_conversation, quiet, send, settle
from functools import partial

from harness import Gdk, pump
from harness import journey as _journey

# These journeys are about scrolling, jumps and rows that move: they run with motion on.
journey = partial(_journey, motion=True)

# The message whose top edge is nearest the scroller's middle, remembered by id.
PICK_ANCHOR = f"""(() => {{
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  const mid = s.top + s.height / 2;
  const rows = [...document.querySelectorAll({MESSAGE!r})];
  rows.sort((a, b) => Math.abs(a.getBoundingClientRect().top - mid) - Math.abs(b.getBoundingClientRect().top - mid));
  return rows[0].getAttribute('data-message-id');
}})()"""


def top_of(message_id):
    return f'document.querySelector(\'[data-message-id="{message_id}"]\')?.getBoundingClientRect().top'


def at_bottom():
    return f'(() => {{ const s = document.querySelector({SCROLLER!r}); return !!s && s.scrollHeight - s.scrollTop - s.clientHeight < 3; }})()'


@journey()
def receive_while_scrolled_up(page):
    """Scrolled up in a long chat, arrivals don't move the view and the jump pill appears; at the bottom they are followed."""
    open_conversation(page, 'dm-priya')
    fill(page)

    page.scroll(SCROLLER, -700)
    page.wait_for(f'!{at_bottom()}')
    anchor = page.eval(PICK_ANCHOR)
    before = page.eval(top_of(anchor))
    page.eval("__journey.deliver({ conversation: 'dm-priya', count: 3, spacingMs: 250, text: 'while away' })")
    page.wait_for(f'!!document.querySelector({JUMP_PILL!r})')
    page.expect_stays(f'Math.abs({top_of(anchor)} - {before}) < 2', 1000)

    page.click(JUMP_PILL)
    page.wait_for(at_bottom())
    page.wait_for(f'!document.querySelector({JUMP_PILL!r})')
    page.eval("__journey.deliver({ conversation: 'dm-priya', count: 2, spacingMs: 200, text: 'at the bottom' })")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("at the bottom 2")')
    # The follow is a smooth scroll: it takes a moment to reach the end, then it must hold it.
    page.wait_for(at_bottom())
    page.expect_stays(at_bottom(), 600)


UNREAD = "__journey.state().conversations.find((c) => c.key === 'dm-priya').unread"
DISTANCE = f'(() => {{ const s = document.querySelector({SCROLLER!r}); return s.scrollHeight - s.scrollTop - s.clientHeight; }})()'


@journey()
def scrolled_part_way_back_stays_unread(page):
    """Arrivals while scrolled up stay unread when the reader comes back near the end but the newest are still below the fold; they are read once the end is on screen."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.scroll(SCROLLER, -900)
    page.wait_for(f'{DISTANCE} > 500')
    page.eval("__journey.deliver({ conversation: 'dm-priya', count: 3, spacingMs: 100, text: 'while away' })")
    page.wait_for(f'{UNREAD} === 3')

    # Back down to just short of the end (within half a page, newest messages out of view).
    slack = page.eval(f'Math.round(document.querySelector({SCROLLER!r}).clientHeight / 2)')
    # Placed directly: wheel steps still animating under load can overshoot to the end on the way, and
    # touching the end reads the chat, which is not what this checks.
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop = s.scrollHeight - s.clientHeight - {slack - 60}; return 1')
    quiet(page)
    page.expect(f'{DISTANCE} > 10 && {DISTANCE} <= {slack}', 'the scroll reached the end; the journey needs to stop short of it')
    page.expect_stays(f'{UNREAD} === 3', 800)

    page.scroll(SCROLLER, 600)
    page.wait_for(at_bottom())
    page.wait_for(f'{UNREAD} === 0')


@journey()
def arrivals_while_the_window_is_away_stay_unread(page):
    """At the bottom of the open chat with the window unfocused (the user in another app), arrivals stay unread; focusing the window reads them."""
    open_conversation(page, 'dm-priya')
    page.wait_for(at_bottom())
    page.window_focus(False)
    page.wait_for('!__journey.state().windowFocused')
    page.eval("__journey.deliver({ conversation: 'dm-priya', count: 2, spacingMs: 100, text: 'while away' })")
    page.wait_for(f'{UNREAD} === 2')
    page.expect_stays(f'{UNREAD} === 2', 1500)

    page.window_focus(True)
    page.wait_for(f'{UNREAD} === 0')


# The temporary diagnostic (DECISIONS C3a): what the app logs when the list is left short of the end it holds.
WARNS = 'window.__warns'
RECORDS = f'{WARNS}.filter((w) => w.includes("list-end-short"))'


def capture_warnings(page):
    page.eval('const real = console.warn; window.__warns = []; console.warn = (...a) => { window.__warns.push(a.join(" ")); real.apply(console, a); }; return 1')


def drag_select_up(page):
    """Presses on a message, drags up to select, and with the button held the list scrolls up (WebKit does not
    autoscroll a selection in the offscreen window, so the scroll it would make is made by script)."""
    pane = page.rect(SCROLLER)
    x, foot = pane['x'] + pane['w'] / 2, pane['y'] + pane['h'] - 40
    held = page.mods | Gdk.ModifierType.BUTTON1_MASK
    page._move_to(x, foot)
    page._pointer_event(Gdk.EventType.BUTTON_PRESS, x, foot, button=1)
    pump(30)
    for i in range(1, 6):
        page._pointer_event(Gdk.EventType.MOTION_NOTIFY, x, foot - 60 * i, state=held)
        pump(30)
        page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop -= 40; return 1')
    page.expect('String(getSelection()).length > 0', 'the drag selected nothing')
    settle(page, 900)
    page._pointer_event(Gdk.EventType.BUTTON_RELEASE, x, foot - 300, button=1, state=held)
    pump(30)


def at_end_after_an_arrival(page):
    open_conversation(page, 'dm-priya')
    fill(page)
    capture_warnings(page)
    page.eval("__journey.deliver({ conversation: 'dm-priya', text: 'one more', exact: true })")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("one more") && {at_bottom()}')
    settle(page, 900)


@journey()
def a_list_left_short_of_its_end_is_recorded_once(page):
    """Moved 100 px short with no input after an arrival: one record naming the scroll nobody asked for, and the list is not moved."""
    at_end_after_an_arrival(page)
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop -= 100; return 1')
    page.wait_for(f'{RECORDS}.length === 1', 3000)
    page.expect(f'/ short=(99|100|101)(\\.\\d)? .* cause=unasked-scroll .* events .*,arrival,.*,unasked-scroll,/.test({RECORDS}[0])', 'the record does not say why')
    page.expect_stays(f'{RECORDS}.length === 1 && Math.abs({DISTANCE} - 100) < 2', 1200)


@journey()
def the_record_says_when_rows_were_drawn_again(page):
    """A reaction, then the list left short by nobody: the record has the rows changing before the scroll."""
    at_end_after_an_arrival(page)
    page.eval(f'''const id = {LAST_MESSAGE}.getAttribute("data-message-id"), at = id.lastIndexOf(":");
      __journey.emit('reaction', {{ conversationId: __journey.conversationId('dm-priya'), targetAuthorId: id.slice(0, at),
        targetSentAt: Number(id.slice(at + 1)), reaction: {{ authorId: id.slice(0, at), emoji: "\N{PARTY POPPER}", at: 1 }}, remove: false }}); return 1''')
    settle(page, 900)
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop -= 100; return 1')
    page.expect_soon(f'{RECORDS}.length === 1', 'nothing was recorded')
    page.expect(f'/,rows-changed,.*,unasked-scroll,/.test({RECORDS}[0])', 'the record does not say that rows changed: ' + str(page.eval(RECORDS)))


@journey()
def reading_and_a_normal_exchange_record_nothing(page):
    """An arrival, a send, a wheel up and a drag selection that scrolls up leave no record."""
    at_end_after_an_arrival(page)
    send(page, 'a reply')
    page.wait_for(at_bottom())
    settle(page, 900)
    page.scroll(SCROLLER, -60)
    settle(page, 900)
    page.scroll(SCROLLER, 4000)
    page.wait_for(at_bottom())
    settle(page, 900)
    drag_select_up(page)
    page.wait_for(f'{DISTANCE} > 100')
    settle(page, 900)
    page.expect(f'{RECORDS}.length === 0', 'a record was written for a reader\'s own move')
