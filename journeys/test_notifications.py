"""When Snowdrop speaks (DECISIONS N1, N4). The page's `Notification` is a recording stand-in (`notifications=True`): what the app
asks it to show is what a desktop notification would be. Window focus goes in as the GTK focus event a real window gets."""
from common import (
    DISTANCE,
    LAST_MESSAGE,
    SCROLLER,
    SLACK,
    fill,
    open_conversation,
    quiet,
    scroll_to_distance,
    select_space,
    send,
    settle,
)
from harness import journey

HELD = '__journey.state().notificationsHeld'
COUNT = 'window.__notified.length'
SAYS = lambda text: f'window.__notified.some((n) => n.body.includes({text!r}))'


def says(page, text):
    return page.eval(SAYS(text))


def quiet_for(page, ms=700):
    """The number of notifications does not grow for `ms`."""
    shown = page.eval(COUNT)
    page.expect_stays(f'{COUNT} === {shown}', ms)


# ------------------------------------------------------------------ N1


@journey(query='journeyCatchUp=held', notifications=True)
def notifications_wait_for_the_end_of_catch_up(page):
    """During a held catch-up (at launch, and again on a later reconnect) arrivals in any chat show no notification; the end of the catch-up does not replay them; a message after it does."""
    page.expect(HELD, 'no hold at the start of the catch-up')
    for conversation in ('dm-oren', 'dm-ines', 'dm-rafferty'):
        page.eval(f'void __journey.deliver({{ conversation: {conversation!r}, count: 3, spacingMs: 100, text: "backlog" }})')
        page.expect_stays(f'{HELD} && {COUNT} === 0', 900)

    page.eval('__journey.caughtUp()')
    page.wait_for(f'!({HELD})')
    quiet_for(page)  # the held ones are not announced late
    page.expect(f'{COUNT} === 0', 'the backlog was announced after the catch-up')

    page.eval('void __journey.deliver({ conversation: "dm-oren", text: "after the catch-up", exact: true })')
    page.wait_for(SAYS('after the catch-up'))
    page.expect(f'{COUNT} === 1')

    # A later connect (wake from sleep): held again until its own end.
    page.eval('__journey.startCatchUp()')
    page.wait_for(HELD)
    page.eval('void __journey.deliver({ conversation: "dm-ines", count: 3, spacingMs: 100, text: "slept through" })')
    page.expect_stays(f'{HELD} && {COUNT} === 1', 900)
    page.eval('__journey.caughtUp()')
    page.wait_for(f'!({HELD})')
    page.eval('void __journey.deliver({ conversation: "dm-ines", text: "awake again", exact: true })')
    page.wait_for(SAYS('awake again'))
    page.expect(f'{COUNT} === 2 && !{SAYS("slept through")}')


# ------------------------------------------------------------------ N4


def arrive(page, conversation, text):
    page.eval(f'void __journey.deliver({{ conversation: {conversation!r}, text: {text!r}, exact: true }})')


@journey(notifications=True)
def looking_at_a_chat_is_quiet(page):
    """Window focused, chat open and at the bottom: a message there shows nothing, and neither does your own send. The same chat scrolled up, another chat, and the window blurred each do show one."""
    open_conversation(page, 'dm-priya')
    page.expect('__journey.state().windowFocused', 'the app does not think its window is focused')

    arrive(page, 'dm-priya', 'seen as it came')
    page.expect_stays(f'{COUNT} === 0', 500)
    send(page, 'my own message')
    page.expect_stays(f'{COUNT} === 0', 400)

    # Another chat: announced.
    arrive(page, 'dm-oren', 'in another chat')
    page.wait_for(SAYS('in another chat'))
    page.expect(f'{COUNT} === 1')

    # The same chat, scrolled away from the newest message: announced.
    fill(page)
    slack = page.eval(SLACK)
    scroll_to_distance(page, slack + 100)
    page.wait_for('__journey.state().scrolledUp')
    arrive(page, 'dm-priya', 'while scrolled up')
    page.wait_for(SAYS('while scrolled up'))
    page.expect(f'{COUNT} === 2')

    # Back at the bottom: quiet again.
    page.eval(f'const s = document.querySelector("[data-snowdrop=message-pane] [data-virtuoso-scroller]"); s.scrollTop = s.scrollHeight; return 1;')
    page.wait_for(f'!__journey.state().scrolledUp && {DISTANCE} < 3')
    quiet(page)
    arrive(page, 'dm-priya', 'at the bottom again')
    page.expect_stays(f'{COUNT} === 2', 500)

    # The window loses focus (the user is in another app): the open chat is announced; refocused, quiet.
    page.window_focus(False)
    page.wait_for('!__journey.state().windowFocused')
    arrive(page, 'dm-priya', 'window blurred')
    page.wait_for(SAYS('window blurred'))
    page.expect(f'{COUNT} === 3')
    page.window_focus(True)
    page.wait_for('__journey.state().windowFocused')
    arrive(page, 'dm-priya', 'window back')
    page.expect_stays(f'{COUNT} === 3', 500)


@journey(notifications=True)
def a_message_in_the_open_chat_behind_settings_is_not_taken_as_seen(page):
    """The chat is open and Settings covers the whole window: a message arriving in that chat is not "looked at" (N4), so it stays unread and is announced."""
    open_conversation(page, 'dm-priya')
    page.wait_for('__journey.state().windowFocused')
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    quiet(page)
    arrive(page, 'dm-priya', 'while in settings')
    page.wait_for(SAYS('while in settings'))
    quiet(page)
    page.expect("__journey.state().conversations.find((c) => c.key === 'dm-priya').unread === 1", 'the message was marked read under Settings')
    page.expect(SAYS('while in settings'), 'the message behind Settings was not announced')


@journey(notifications=True)
def a_message_in_the_open_chat_behind_the_photo_viewer_is_not_taken_as_seen(page):
    """The chat is open at its newest message and a photo viewer covers the whole window: a message arriving in that chat is not "looked at" (N4, another full-screen overlay), so it stays unread and is announced, as it is behind Settings."""
    select_space(page, 'Work')
    open_conversation(page, 'orchard-design')
    tile = '[data-open-attachment]'
    page.wait_for(f'!!document.querySelector({tile!r})')
    quiet(page)
    page.eval(f'(document.querySelector({tile!r}).focus(), 1)')
    page.key('Enter')
    page.wait_for('!!document.querySelector("[role=dialog] img")')
    # The photo was near the newest message, but the list behind the viewer may not have reached its end by itself
    # (the viewer opened from a tile): put it at the end so the only thing that can make the arrival unseen is the cover.
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop = s.scrollHeight; return 1;')
    page.wait_for('!__journey.state().scrolledUp && __journey.state().windowFocused')
    quiet(page)
    arrive(page, 'orchard-design', 'behind the photo')
    page.wait_for(SAYS('behind the photo'))
    quiet(page)
    page.expect("__journey.state().conversations.find((c) => c.key === 'orchard-design').unread === 1", 'the message behind the photo viewer was read unseen')
    page.expect(SAYS('behind the photo'), 'the message behind the photo viewer was not announced')


# The screen-reader announcements: the message list's pair of polite live regions (the bar is not one).
ANNOUNCER = '[data-announcer]'
WATCH = lambda selector: f"""
const node = document.querySelector({selector!r});
window.__announced = [];
new MutationObserver(() => window.__announced.push(node.textContent)).observe(node, {{ childList: true, characterData: true, subtree: true }});
return 1;"""


@journey()
def two_identical_messages_are_both_announced(page):
    """Priya says "ok", and again "ok" a few seconds later: a screen reader hears both (the region's text must change, or be cleared between, for an announcement to fire)."""
    open_conversation(page, 'dm-priya')
    page.eval(WATCH(ANNOUNCER))
    for _ in range(2):
        page.eval("return (__journey.deliver({ conversation: 'dm-priya', count: 1, text: 'ok', exact: true }), 1)")
        settle(page, 2200)
    page.wait_for('window.__announced.length === 2', 1000)


NEW_BAR = '[data-snowdrop=new-messages-bar]'


@journey()
def a_burst_below_the_new_messages_bar_is_announced_once_or_twice(page):
    """Opened at 80 unread and scrolled past the divider: ten more messages arrive 150 ms apart. The announcements stay batched (the announcer says one line; the bar is not a live region and may not speak ten times)."""
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 80, text: 'while away' })")
    page.wait_for("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 80", 10000)
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    quiet(page, 30)
    page.eval(f'(document.querySelector({SCROLLER!r}).scrollTop += 700, 1)')
    quiet(page)
    page.wait_for(f'!!document.querySelector({NEW_BAR!r})', 3000)
    page.expect(f'!document.querySelector({NEW_BAR!r}).closest("[role=status], [aria-live]")', 'the new-messages bar is a live region')
    page.eval(WATCH(ANNOUNCER))
    page.eval("return (__journey.deliver({ conversation: 'dm-ines', count: 10, spacingMs: 150, text: 'burst' }), 1)")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("burst 10")', 10000)
    settle(page, 2500)  # the announcer's throttle is 1.5 s: what it would say about the burst has been said by then
    page.expect('window.__announced.length >= 1 && window.__announced.length <= 2', 'the announcer changed ' + str(page.eval('window.__announced.length')) + ' times for ten messages')


KEYWORD_ALERTS_NO_PREVIEW = {
    'notifications': {'showPreview': False},
    'plugins': {'keyword-alerts': {'enabled': True, 'settings': {'keywords': 'sourdough'}}},
}


@journey(notifications=True, settings=KEYWORD_ALERTS_NO_PREVIEW)
def a_keyword_alert_does_not_name_the_keyword_when_previews_are_off(page):
    """With "Show message previews" off, a message holding a keyword still raises its notification, but the body stays "New message": neither the keyword nor the text appears."""
    open_conversation(page, 'dm-priya')
    arrive(page, 'dm-oren', 'bring the sourdough tomorrow')
    page.wait_for(f'{COUNT} === 1')
    page.expect('window.__notified[0].body === "New message"', 'the notification said more than "New message"')
