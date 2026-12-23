"""
The daemon tier, people we are not yet in touch with and people we block: message requests answered, chats blocked and
unblocked, with our phone checked for the sync messages it is sent about each.
"""
from common import COMPOSER, click_menu_item, click_text, open_menu
from daemon_steps import ARRIVAL_MS, chat_shows, confirm, open_chat, row_of, until, wait_for_row
from harness import journey

REQUEST_BAR = '[data-snowdrop=message-request]'


def phone_was_told(world, kind, **fields):
    """A condition: our phone has been sent a sync of this kind (and, if given, with these fields)."""
    def told():
        for message in world.phone_sent('sync_kinds'):
            for item in message['sync_kinds']:
                if isinstance(item, dict) and item.get('kind') == kind and all(item.get(k) == v for k, v in fields.items()):
                    return True
        return False
    return told


def open_request(page, stranger):
    """Clicks the stranger's row; a request has no composer, its bar is what shows."""
    wait_for_row(page, stranger)
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' ({row_of(stranger)}).setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')
    page.wait_for(f'!!document.querySelector({REQUEST_BAR!r})')


@journey(backend='daemon')
def accepting_a_message_request_opens_the_chat_and_tells_our_phone(page, world):
    """A stranger writes and we open their request and accept it: the request bar gives way to the composer, and our phone is told we accepted."""
    stranger = world.contact('Stranger', accepted=False)
    world.phone()
    page.open()
    stranger.says('hello, is this the right number')
    open_request(page, stranger)
    click_text(page, f'{REQUEST_BAR} button', 'Accept')
    page.wait_for(f'!document.querySelector({REQUEST_BAR!r}) && !!document.querySelector({COMPOSER!r})', ARRIVAL_MS)
    until(page, phone_was_told(world, 'messageRequestResponse', type='Some(ACCEPT)'), 'our phone to be told the request was accepted')


@journey(backend='daemon')
def deleting_a_message_request_removes_the_chat_and_tells_our_phone(page, world):
    """We delete a stranger's request (after the question): the chat leaves the sidebar, and our phone is told it was deleted."""
    stranger = world.contact('Stranger', accepted=False)
    world.phone()
    page.open()
    stranger.says('buy my thing')
    open_request(page, stranger)
    click_text(page, f'{REQUEST_BAR} button', 'Delete')
    confirm(page, 'Delete')
    page.wait_for(f'!({row_of(stranger)})', ARRIVAL_MS)
    until(page, phone_was_told(world, 'messageRequestResponse', type='Some(DELETE)'), 'our phone to be told the request was deleted')


@journey(backend='daemon')
def blocking_a_contact_and_unblocking_them_reaches_our_phone_both_times(page, world):
    """We block a contact from the chat's row menu (the question is asked): the chat shows as blocked and our phone is sent the block list naming them; unblocking from the bar brings the composer back and the phone is sent the list again, without them."""
    ada = world.contact('Ada')
    world.phone()
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' ({row_of(ada)}).setAttribute("data-journey-pick", ""); return 1;'
    )
    open_menu(page, '[data-journey-pick]')
    click_menu_item(page, 'Block')
    confirm(page, 'Block')
    page.wait_for(f'document.querySelector({REQUEST_BAR!r})?.getAttribute("data-state") === "blocked"', ARRIVAL_MS)
    until(page, lambda: any(ada.aci in item.get('acis', []) or item.get('blocked_acis', 0) for m in world.phone_sent('sync_kinds') for item in m['sync_kinds'] if isinstance(item, dict) and item.get('kind') == 'blocked'), 'our phone to be sent the block list with Ada')
    sent_so_far = len([1 for m in world.phone_sent('sync_kinds') for item in m['sync_kinds'] if isinstance(item, dict) and item.get('kind') == 'blocked'])
    # The Block question is still closing when the bar already says blocked: until it has gone, the page behind it takes
    # no clicks (the modal layer is up), and a click on Unblock would be swallowed.
    page.wait_for('!document.querySelector("[role=dialog], [role=alertdialog]") && getComputedStyle(document.body).pointerEvents !== "none"', ARRIVAL_MS)
    click_text(page, f'{REQUEST_BAR} button', 'Unblock')
    confirm(page, 'Unblock')
    page.wait_for(f'!document.querySelector({REQUEST_BAR!r}) && !!document.querySelector({COMPOSER!r})', ARRIVAL_MS)
    until(
        page,
        lambda: len([1 for m in world.phone_sent('sync_kinds') for item in m['sync_kinds'] if isinstance(item, dict) and item.get('kind') == 'blocked']) > sent_so_far,
        'our phone to be sent the block list again after the unblock',
    )
    last = [item for m in world.phone_sent('sync_kinds') for item in m['sync_kinds'] if isinstance(item, dict) and item.get('kind') == 'blocked'][-1]
    assert ada.aci not in last['acis'] and last['blocked_acis'] == 0, f'the list sent after the unblock still names someone: {last}'
