"""
The connection drops and comes back (`__journey.drop()` and `restore()`: the demo backend goes offline,
every command fails with "Not connected", and what arrives meanwhile waits for the restore).
"""
from common import (
    COMPOSER, CONNECTION_BANNER, drop_connection, forget_expected_errors, open_conversation, quiet, restore_connection, send,
)
from harness import journey

TOAST = '[data-sonner-toast]'


@journey()
def a_chat_read_during_an_outage_is_reported_once_the_connection_is_back(page):
    """The connection is down when the user opens a chat with an unread message and reads it; the connection comes back: the read receipt and read sync go out then (the phone shows it read), not never."""
    drop_connection(page)
    before = page.eval('__journey.readsTaken()')
    open_conversation(page, 'dm-ines')
    quiet(page)
    restore_connection(page)
    page.wait_for(f'__journey.readsTaken() > {before}', 5000)
    forget_expected_errors(page)


@journey()
def forwarding_with_the_connection_down_does_not_say_it_was_forwarded(page):
    """Forward a message to another chat while the connection is down: the send fails (it waits as a failed message there), so the dialog must not report "Forwarded to ..." as a success."""
    from common import deliver_and_find
    open_conversation(page, 'dm-priya')
    author, sent = deliver_and_find(page, 'dm-priya', 'forward me')
    page.click(f'[data-message-id="{author}:{sent}"]')
    page.key('s', ['ctrl', 'shift'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type('ines')
    page.key('Enter')
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("1 of 5 chosen")')
    drop_connection(page)
    page.key('Enter', ['ctrl'])  # on to the editor step
    quiet(page)
    page.key('Enter', ['ctrl'])  # send
    page.wait_for('document.querySelector("[role=dialog]")?.textContent.includes("Couldn\'t send to")', 5000)
    forget_expected_errors(page)
    page.expect(f'![...document.querySelectorAll({TOAST!r})].some((t) => t.textContent.includes("Forwarded to"))', 'the dialog reported "Forwarded to ..." though the send failed')


@journey()
def the_banner_for_a_stream_that_gave_up_says_something_specific(page):
    """The backend's event stream gives up (status "error", with no connection error stored): the banner says what is wrong in its own words, not the app's catch-all "Snowdrop couldn't complete that"."""
    open_conversation(page, 'dm-priya')
    page.eval("return (__journey.emit('status', 'error'), 1)")
    page.wait_for(f'!!document.querySelector({CONNECTION_BANNER!r})')
    page.expect(f'!document.querySelector({CONNECTION_BANNER!r}).textContent.includes("couldn\'t complete")', 'the banner gives the catch-all as the reason')


@journey()
def a_reaction_sent_with_the_connection_down_says_it_failed(page):
    """The connection is down and the user reacts to a message from the picker: the reaction goes back off the message, and something (a toast) says it could not be sent, as for a delete."""
    open_conversation(page, 'dm-priya')
    send(page, 'to be reacted to')
    drop_connection(page)
    page.click(COMPOSER)
    page.key('Escape')
    page.key('+')
    page.wait_for('document.activeElement?.matches("[role=dialog] input")')
    quiet(page)
    page.key('ArrowDown')
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'!!document.querySelector({TOAST!r})', 5000)
    forget_expected_errors(page)
    page.expect(f'!!document.querySelector({TOAST!r})', 'the reaction failed with no toast')
