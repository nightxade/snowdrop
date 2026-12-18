"""
The daemon tier, when sending goes wrong: the server refuses a send (retry), and a contact's key changed (approve and send anyway).
"""
from common import COMPOSER, click_text, send
from daemon_steps import ARRIVAL_MS, MESSAGE, chat_shows, message_with, open_chat, until
from harness import journey

DIALOG = '[role=dialog]'


def actions_of(text):
    """JS: the labels of the buttons on the message with this text."""
    return f'[...({message_with(text)})?.querySelectorAll("button") ?? []].map((b) => b.textContent.trim())'


@journey(backend='daemon')
def a_send_the_server_refuses_fails_and_retry_delivers_it(page, world):
    """The server refuses our message (an error answer): the message shows as failed with Retry, and nothing reaches the contact; Retry sends it once the server is well again, and the contact receives it once."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    until(page, lambda: bool(ada.receipts()), 'the read receipt')
    # Typing is sent to the same route as the message; let its indicator go first so the one refusal lands on the message.
    page.click(COMPOSER)
    page.type_fast('please arrive')
    until(page, lambda: any(m['typing'] == 'started' for m in ada.sent('typing')), 'the typing indicator')
    # Sending also tells them we stopped typing, which takes the first refusal; the second is the message's.
    world.fail_next('PUT', f'/v1/messages/{ada.aci}', 500, times=2)
    page.key('Enter')
    page.wait_for(f'{actions_of("please arrive")}.includes("Retry")', ARRIVAL_MS)
    assert 'please arrive' not in ada.texts(), 'a refused message reached the contact'
    click_text(page, f'{MESSAGE} button', 'Retry')
    until(page, contact_got_once(ada, 'please arrive'), 'the contact to receive the retried message')
    page.wait_for(f'!{actions_of("please arrive")}.includes("Retry")', ARRIVAL_MS)
    page.expect(chat_shows('please arrive'), 'the message shows once')
    # The one refusal is the failure under test; it is logged as a console error by design.
    page.eval(
        'const keep = window.__errors.filter((e) => !["[send] send failed", "[send] typing indicator failed"].some((k) => e.includes(k)));'
        ' window.__errors.length = 0; window.__errors.push(...keep); return 1'
    )


def contact_got_once(contact, text):
    return lambda: contact.texts().count(text) == 1


@journey(backend='daemon')
def send_anyway_after_a_contacts_key_changed_accepts_the_new_key_and_delivers_the_message(page, world):
    """A contact reinstalls: our next message to them fails and the Safety Number Changes dialog offers Send anyway; choosing it accepts the new key and the same message reaches the contact, once."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    send(page, 'ping')
    until(page, lambda: 'ping' in ada.texts(), 'the contact to receive the message')
    ada.reinstalls()
    ada.says('i am new here')
    page.wait_for(chat_shows('i am new here'), ARRIVAL_MS)
    send(page, 'are you there?')
    page.wait_for(f'!!document.querySelector({DIALOG!r}) && [...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Send anyway")', ARRIVAL_MS)
    assert 'are you there?' not in ada.texts(), 'the message went to the contact without approval'
    click_text(page, f'{DIALOG} button', 'Send anyway')
    until(page, contact_got_once(ada, 'are you there?'), 'the contact to receive the message after Send anyway')
    page.wait_for(f'!document.querySelector({DIALOG!r})', ARRIVAL_MS)
    page.wait_for(f'!{actions_of("are you there?")}.includes("Retry")', ARRIVAL_MS)
    # The refusals before the approval are logged as console errors by design (see the reinstall journey).
    page.eval(
        'const keep = window.__errors.filter((e) => !["[send] send failed", "[sync] read receipt failed", "[send] typing indicator failed"].some((k) => e.includes(k)));'
        ' window.__errors.length = 0; window.__errors.push(...keep); return 1'
    )
