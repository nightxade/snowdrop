from common import COMPOSER, LAST_MESSAGE, MESSAGE, emit, forget_expected_send_failures, open_conversation, quiet, send, settle
from harness import journey

DELETE = '[data-snowdrop=hover-bar] button[aria-label^="Delete"]'
NO_DIALOG = '!document.querySelector("[role=dialog], [role=alertdialog]")'


@journey()
def quick_delete_across_messages(page):
    """Ctrl+Shift pressed once and held: the quick delete works on three messages in a row, never asking."""
    open_conversation(page, 'dm-priya')
    for text in ('first', 'second', 'third'):
        send(page, text)
    ids = page.eval(f'[...document.querySelectorAll({MESSAGE!r})].slice(-3).map((e) => e.getAttribute("data-message-id"))')
    page.hover(f'[data-message-id="{ids[2]}"]')
    page.key_down('Control')  # pressed once, never released in this journey
    page.key_down('Shift')
    for step, message in enumerate(reversed(ids), start=1):
        row = f'[data-message-id="{message}"]'
        page.hover(row)  # a plain pointer move: the bar must still know Ctrl+Shift is down
        page.wait_for(f'!!document.querySelector({DELETE!r})')
        page.click(DELETE)
        page.wait_for(f'document.querySelector({row!r})?.textContent.includes("You deleted this message")')
        page.expect(NO_DIALOG, f'delete {step} asked for confirmation')


@journey()
def quick_delete_on_a_message_focused_by_click(page):
    """Click a message of yours, move the pointer off it, Ctrl+Shift+Delete: it is deleted without a question (M3, holding Ctrl+Shift skips it), as it is on a message reached with the keyboard."""
    open_conversation(page, 'dm-priya')
    for text in ('first', 'second'):
        send(page, text)
    first = page.eval(f'[...document.querySelectorAll({MESSAGE!r})].at(-2).getAttribute("data-message-id")')
    row = f'[data-message-id="{first}"]'
    page.click(row)
    page.wait_for(f'document.activeElement === document.querySelector({row!r})')
    page.hover(COMPOSER)
    settle(page, 300)
    page.key('Delete', ['ctrl', 'shift'])
    settle(page, 600)
    page.expect_soon(NO_DIALOG, 'Ctrl+Shift+Delete asked for confirmation')
    page.wait_for(f'document.querySelector({row!r})?.textContent.includes("You deleted this message")', 3000)


@journey()
def shift_delete_asks_first_and_backspace_deletes_nothing(page):
    """Shift+Delete on a focused message of yours asks the delete question (Shift alone no longer skips it), Backspace on it does nothing, and the app (WebKitGTK) leaves Ctrl+Shift+Delete to the page: it deletes at once."""
    open_conversation(page, 'dm-priya')
    send(page, 'keep me')
    row = LAST_MESSAGE
    page.eval(f'({row}.focus(), 1)')
    page.wait_for(f'document.activeElement === {row}')
    page.key('BackSpace')
    settle(page, 400)
    page.expect_soon(NO_DIALOG, 'Backspace asked a question')
    page.expect(f'!{row}.textContent.includes("You deleted this message")', 'Backspace deleted the message')
    page.key('Delete', ['shift'])
    page.wait_for('!!document.querySelector("[role=alertdialog]")')
    page.key('Escape')
    page.wait_for(NO_DIALOG)
    page.expect(f'!{row}.textContent.includes("You deleted this message")', 'Shift+Delete deleted the message without asking')
    page.wait_for(f'document.activeElement === {row}')
    page.key('Delete', ['ctrl', 'shift'])
    page.wait_for(f'{row}.textContent.includes("You deleted this message")', 3000)
    page.expect(NO_DIALOG, 'Ctrl+Shift+Delete asked for confirmation')


@journey()
def edit_closes_when_its_message_is_deleted_on_another_device(page):
    """Your message is open in the editor with text typed; the same message is deleted for everyone from another device: the editor closes with a "This message was deleted" toast and focus goes to the message's row, not the page (M9)."""
    open_conversation(page, 'dm-priya')
    send(page, 'about to vanish')
    page.click(COMPOSER)
    page.key('ArrowUp')
    page.wait_for('document.activeElement?.matches("[data-snowdrop=message] textarea")')
    page.type_fast(' and more')
    author, _, sent = page.eval(f'{LAST_MESSAGE}.getAttribute("data-message-id")').rpartition(':')
    row = f'[data-message-id="{author}:{sent}"]'
    emit(page, 'messageDeleted', {'conversationId': page.eval('__journey.conversationId("dm-priya")'), 'authorId': author, 'targetSentAt': int(sent)})
    page.wait_for('!document.querySelector("[data-snowdrop=message] textarea")')
    page.wait_for('document.body.textContent.includes("This message was deleted")')
    page.wait_for(f'document.activeElement === document.querySelector({row!r})', 1500)
    page.expect_stays(f'document.activeElement === document.querySelector({row!r})', 500)


@journey()
def deleting_a_message_that_is_sending_discards_it_when_the_send_fails(page):
    """Send to Annika (whose changed key refuses the send, after a moment) and delete the message while it is still sending: when the send fails, nothing is left to send, so no dialog asks about it and no failed row stays."""
    page.eval('__journey.setSendDelay(700)')
    open_conversation(page, 'dm-annika')
    page.click(COMPOSER)
    page.type_fast('never mind')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.hasAttribute("data-pending") === true')
    page.eval(f'({LAST_MESSAGE}.focus(), 1)')
    page.wait_for(f'document.activeElement === {LAST_MESSAGE}')
    page.key('Delete', ['ctrl', 'shift'])
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("You deleted this message")')
    page.wait_for(f'!{LAST_MESSAGE}?.textContent.includes("Sending")', 5000)  # the send has ended (it failed)
    quiet(page)
    page.expect_stays(NO_DIALOG, 800)  # the failed-send dialog follows a moment after, once the failure is stored
    forget_expected_send_failures(page)
