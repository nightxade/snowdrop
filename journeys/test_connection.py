"""
The connection drops and comes back (`__journey.drop()` and `restore()`: the demo backend goes offline,
every command fails with "Not connected", and what arrives meanwhile waits for the restore).
"""
from common import (
    CONNECTION_BANNER, drop_connection, forget_expected_errors, open_conversation, quiet, restore_connection,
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
def the_banner_for_a_stream_that_gave_up_says_something_specific(page):
    """The backend's event stream gives up (status "error", with no connection error stored): the banner says what is wrong in its own words, not the app's catch-all "Snowdrop couldn't complete that"."""
    open_conversation(page, 'dm-priya')
    page.eval("return (__journey.emit('status', 'error'), 1)")
    page.wait_for(f'!!document.querySelector({CONNECTION_BANNER!r})')
    page.expect(f'!document.querySelector({CONNECTION_BANNER!r}).textContent.includes("couldn\'t complete")', 'the banner gives the catch-all as the reason')


