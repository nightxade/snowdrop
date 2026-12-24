"""
The phone removes this computer (`__journey.refuseAccount()`): the banner offers "Link again", and nothing is lost
whether that is cancelled, done with the same account, or tried with another one (`__journey.scanCode(same)`).
"""
from common import COMPOSER, CONNECTION_BANNER, click_text, click_text_starting, open_conversation, quiet
from harness import journey

RELINK = '[data-snowdrop=relink]'
MESSAGES = '[...document.querySelectorAll("[data-message-id]")].map((e) => e.dataset.messageId).join()'


def refuse(page):
    open_conversation(page, 'dm-priya')
    quiet(page)
    before = page.eval(f'return {MESSAGES}')
    assert before, 'no messages to lose'
    page.eval('return (__journey.refuseAccount(), 1)')
    page.wait_for(f'/Link again/.test(document.querySelector({CONNECTION_BANNER!r})?.textContent ?? "")')
    return before


def show_code(page):
    click_text(page, f'{CONNECTION_BANNER} button', 'Link again')
    page.wait_for(f'!!document.querySelector({RELINK!r} + " form")')
    click_text(page, f'{RELINK} button', 'Show code')
    page.wait_for('/Waiting for your phone/.test(document.body.textContent)')


@journey()
def a_removed_computer_is_told_so_and_cancelling_link_again_changes_nothing(page):
    """The banner says the account is refused and messages stay; Link again shows the link screen; Cancel returns to the
    same chat with the same messages, and the banner is still there."""
    before = refuse(page)
    show_code(page)
    click_text(page, f'{RELINK} button', 'Cancel')
    page.wait_for(f'!document.querySelector({RELINK!r}) && {MESSAGES} === {before!r}')
    page.expect(f'/Link again/.test(document.querySelector({CONNECTION_BANNER!r}).textContent)', 'the offer is gone')


@journey()
def linking_again_keeps_the_history(page):
    """Link again, the phone scans: the banner goes and the chat has the messages it had."""
    before = refuse(page)
    show_code(page)
    assert page.eval('return __journey.scanCode(true)'), 'no code was waiting'
    page.wait_for(f'!document.querySelector({RELINK!r}) && !document.querySelector({CONNECTION_BANNER!r})')
    page.wait_for(f'{MESSAGES} === {before!r}')


@journey()
def a_phone_on_another_account_is_refused_and_sign_out_is_offered(page):
    """The scanning phone is on another account: said so, nothing kept; Sign out first opens the existing dialog, and
    declining it leaves the history."""
    before = refuse(page)
    show_code(page)
    page.eval('return (__journey.scanCode(false), 1)')
    page.wait_for('/different Signal account/.test(document.body.textContent)')
    click_text(page, f'{RELINK} button', 'Sign out first…')
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.key('Escape')
    page.wait_for(f'!document.querySelector("[role=dialog]") && {MESSAGES} === {before!r}')


@journey()
def a_text_over_64_kib_is_not_sent_and_the_draft_stays(page):
    """The composer says in one line that the message is too long; nothing is sent and the words stay."""
    open_conversation(page, 'dm-priya')
    quiet(page)
    before = page.eval(f'return {MESSAGES}')
    page.click(COMPOSER)
    page.eval(
        f'const field = document.querySelector({COMPOSER!r});'
        ' const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set;'
        ' set.call(field, "a".repeat(65537)); field.dispatchEvent(new Event("input", { bubbles: true })); return 1'
    )
    page.key('Enter')
    page.wait_for('/This message is too long to send\\./.test(document.body.textContent)')
    page.expect(f'document.querySelector({COMPOSER!r}).value.length === 65537', 'the draft changed')
    page.expect(f'{MESSAGES} === {before!r}', 'something was sent')
