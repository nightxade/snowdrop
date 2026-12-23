"""
The daemon tier, people: names and pictures from profiles and from our phone's contact list, a rename, and safety numbers.
"""
from common import click_text
from daemon_steps import ARRIVAL_MS, chat_shows, open_chat, row_titled, solid_png, until
from harness import journey

DIALOG = '[role=dialog]'
HEADER = '[data-snowdrop=chat-header]'
VERIFIED = f'{HEADER} [role=img][aria-label=Verified]'


def row_has_picture(name):
    """JS: the sidebar row of the chat titled `name` shows a picture, not the initials."""
    return f'!!({row_titled(name)})?.closest("[data-snowdrop=conversation-row]").querySelector("img")'


@journey(backend='daemon')
def a_contacts_profile_name_and_picture_show_in_the_chat_list_and_the_chat(page, world):
    """A contact has published a profile with a name and a photo: their chat is listed under the name with the photo, and their message carries it."""
    ada = world.contact('Ada')
    ada.publishes_profile('Ada', 'Lovelace', solid_png())
    page.open()
    ada.says('hello')
    page.wait_for(f'!!({row_titled("Ada Lovelace")})', ARRIVAL_MS)
    page.wait_for(row_has_picture('Ada Lovelace'), ARRIVAL_MS)
    page.eval(f'({row_titled("Ada Lovelace")}).click(), 1')
    page.wait_for(f'document.querySelector({HEADER!r})?.textContent.includes("Ada Lovelace")', ARRIVAL_MS)
    page.wait_for('!!document.querySelector("[data-snowdrop=message] img")', ARRIVAL_MS)


@journey(backend='daemon')
def our_phones_contact_list_names_and_pictures_a_contact(page, world):
    """Our phone syncs its contact list with a name and a photo for someone we are chatting with: the chat is retitled and shows the photo, without a reload."""
    world.phone()
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    world.phone_contacts((ada, 'Ada from my phone', solid_png()))
    page.wait_for(f'document.querySelector({HEADER!r})?.textContent.includes("Ada from my phone")', ARRIVAL_MS)
    page.wait_for(row_has_picture('Ada from my phone'), ARRIVAL_MS)


@journey(backend='daemon')
def a_contact_who_renames_themself_shows_under_the_new_name_with_a_line(page, world):
    """A contact changes their profile name: the next time the contacts are listed (here because our phone syncs them), their chat takes the new name and says so."""
    world.phone()
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    ada.publishes_profile('Ada')
    page.open()
    ada.says('hello')
    page.wait_for(f'!!({row_titled("Ada")})', ARRIVAL_MS)
    page.eval(f'({row_titled("Ada")}).click(), 1')
    page.wait_for(chat_shows('hello'))
    ada.publishes_profile('Countess')
    world.phone_contacts((bo, 'Bo'))
    page.wait_for(f'document.querySelector({HEADER!r})?.textContent.includes("Countess")', ARRIVAL_MS)
    page.wait_for('/changed their.*name/i.test([...document.querySelectorAll("[data-snowdrop=system-message]")].map((m) => m.textContent).join())', ARRIVAL_MS)


def open_safety_number(page):
    """From the open chat's header: the details, then "View safety number"."""
    page.click(f'{HEADER} h1 button')
    page.wait_for(f'!!document.querySelector({DIALOG!r})')
    click_text(page, f'{DIALOG} button', 'View safety number')
    page.wait_for(f'[...document.querySelectorAll({DIALOG!r})].some((d) => d.textContent.includes("Verify Safety Number"))', ARRIVAL_MS)


@journey(backend='daemon')
def a_safety_number_marked_verified_is_unverified_again_after_the_contact_reinstalls(page, world):
    """We mark a contact's safety number as verified: the chat shows the badge, the daemon stores it and our phone is told. The contact reinstalls and writes: the badge is gone and the key is not verified."""
    world.phone()
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))

    def trust():
        rows = world.rpc('listIdentities', {'number': ada.aci}).get('result') or []
        return [r.get('trustLevel') for r in rows]

    open_safety_number(page)
    page.wait_for(f'[...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Mark as verified")', ARRIVAL_MS)
    click_text(page, f'{DIALOG} button', 'Mark as verified')
    page.wait_for(f'[...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Clear verification")', ARRIVAL_MS)
    page.key('Escape')
    page.wait_for(f'!!document.querySelector({VERIFIED!r})', ARRIVAL_MS)
    assert trust() == ['TRUSTED_VERIFIED'], f'the daemon holds {trust()}'
    told = lambda: any(
        isinstance(k, dict) and k.get('kind') == 'verified' and k.get('aci') == ada.aci and k.get('state') == 'VERIFIED'
        for m in world.phone_sent('sync_kinds') for k in m['sync_kinds']
    )
    until(page, told, 'our phone to be told the number is verified')

    ada.reinstalls()
    ada.says('new phone')
    page.wait_for(chat_shows('new phone'), ARRIVAL_MS)
    page.wait_for(f'!document.querySelector({VERIFIED!r})', ARRIVAL_MS)
    assert 'TRUSTED_VERIFIED' not in trust(), f'the daemon still holds {trust()}'
    open_safety_number(page)
    page.wait_for(f'[...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Mark as verified")', ARRIVAL_MS)
