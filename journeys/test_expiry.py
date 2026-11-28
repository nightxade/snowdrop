"""Disappearing messages: what the screen does when a message's time is up (DECISIONS C23, M15)."""
from common import deliver_disappearing, open_conversation, open_menu, quiet, settle
from harness import journey

FOCUS_ON_PAGE = 'document.activeElement !== document.body'


@journey()
def message_menu_open_when_the_message_expires_keeps_focus_off_the_page(page):
    """A message's menu is open (Ctrl+Enter on it) when the message's time is up: the row and the menu go, and focus goes on to something that stays, never the page (M15)."""
    open_conversation(page, 'dm-priya')
    _, _, row = deliver_disappearing(page, 'dm-priya', 'goes while its menu is open', 6000)
    page.click(row)
    page.key('Enter', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    page.wait_for(f'!document.querySelector({row!r})', 15000)
    quiet(page)
    page.expect('!document.querySelector("[role=menu]")', 'the menu of an expired message is still open')
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the message menu closed under the user')


@journey()
def reaction_picker_open_when_the_message_expires_keeps_focus_off_the_page(page):
    """The reaction picker is open on a message (+) when the message's time is up: the picker goes with it, and focus goes on to something that stays, never the page (M15)."""
    open_conversation(page, 'dm-priya')
    _, _, row = deliver_disappearing(page, 'dm-priya', 'goes while its picker is open', 6000)
    page.click(row)
    page.key('+')
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.wait_for(f'!document.querySelector({row!r})', 15000)
    quiet(page)
    page.expect('!document.querySelector("[role=dialog]")', 'the reaction picker of an expired message is still open')
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the reaction picker closed under the user')


@journey(slow=True)
def a_message_with_a_long_timer_goes_when_its_time_is_up(page):
    """A message that disappears 35 s after it is read (past the 30 s beat of the periodic purge) is gone within a few seconds of its time, not up to half a minute later (C23)."""
    open_conversation(page, 'dm-priya')
    _, _, short = deliver_disappearing(page, 'dm-priya', 'sets the purge beat', 2000)
    page.wait_for(f'!document.querySelector({short!r})', 10000)  # the purge ran: its next beat is 30 s from now
    _, _, late = deliver_disappearing(page, 'dm-priya', 'due between two beats', 35000)
    for _ in range(5):  # a script may run only 10 s
        settle(page, 7900)
    page.expect(f'!document.querySelector({late!r})', 'a message due after 35 s was still there 4 s past its time')
