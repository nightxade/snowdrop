"""
The daemon tier, the connection and what tells us about it: the daemon going away and coming back, and a notification for
a message that arrives while we look elsewhere.
"""
from daemon_steps import ARRIVAL_MS, CONNECTION_BANNER, chat_shows, open_chat, until, wait_for_row
from harness import journey


@journey(backend='daemon')
def the_daemon_going_away_shows_the_banner_and_coming_back_clears_it_and_catches_up(page, world):
    """The daemon stops while the chat is open: the connection banner shows. It starts again: the banner goes, and a message the contact sent meanwhile arrives once."""
    ada = world.contact('Ada')
    page.open()
    ada.says('before')
    open_chat(page, ada)
    page.wait_for(chat_shows('before'))
    world.stop_daemon()
    page.wait_for(f'!!document.querySelector({CONNECTION_BANNER!r})', ARRIVAL_MS)
    ada.says('while you were away')
    world.start_daemon()
    page.wait_for(f'!document.querySelector({CONNECTION_BANNER!r})', 30000)
    page.wait_for(chat_shows('while you were away'), ARRIVAL_MS)
    page.eval('new Promise((r) => setTimeout(r, 1500))')  # a duplicate would be a late second delivery
    page.expect(chat_shows('while you were away'), 'the message shows once')
    page.expect(chat_shows('before'), 'the earlier message shows once')
    # The page lost its stream and its calls failed while the daemon was away: those errors are the outage itself.
    page.eval('(window.__errors.length = 0, 1)')


@journey(backend='daemon', notifications=True)
def a_message_in_another_chat_is_announced_and_one_in_the_chat_we_look_at_is_not(page, world):
    """Ada's chat is open: her next message shows no notification; Bo, in another chat, writes and a notification shows with his words."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    page.eval('new Promise((r) => setTimeout(r, 1000))')  # what arrived while the chat opened is settled
    shown = page.eval('window.__notified.length')
    ada.says('seen as it came')
    page.wait_for(chat_shows('seen as it came'), ARRIVAL_MS)
    page.expect_stays(f'window.__notified.length === {shown}', 800)
    bo.says('in the other chat')
    wait_for_row(page, bo)
    page.wait_for('window.__notified.some((n) => n.body.includes("in the other chat"))', ARRIVAL_MS)
    page.expect(f'window.__notified.length === {shown + 1}', 'the chat we look at was announced too')
