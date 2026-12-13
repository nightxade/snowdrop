"""
The daemon tier, our own account: the profile (name, about, photo), the privacy settings the daemon stores for the phone,
and linking.
"""
from common import click_text, quiet
from daemon_steps import ARRIVAL_MS, chat_shows, open_chat, solid_png, until
from harness import journey

DIALOG = '[role=dialog]'
USER_PANEL = '[data-snowdrop=user-panel]'


def open_settings_page(page, name):
    """Ctrl+, and a page of Settings by its name."""
    page.key(',', ['ctrl'])
    page.wait_for(f'!!document.querySelector("{DIALOG} nav")')
    click_text(page, f'{DIALOG} nav button', name)
    quiet(page)


def field(page, label, text):
    """Replaces the contents of the labelled field in the open page with `text`."""
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const l = [...document.querySelectorAll("{DIALOG} label")].find((l) => l.textContent.trim().startsWith({label!r}));'
        ' (document.getElementById(l.htmlFor) || l.querySelector("input")).setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')
    page.key('a', ['ctrl'])
    page.type_fast(text)


def start(page, world, given_name='Old'):
    """A chat with Ada open on an account whose profile exists; returns Ada."""
    ada = world.contact('Ada')
    world.our_profile(given_name)
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    return ada


@journey(backend='daemon')
def editing_our_profile_name_writes_it_to_the_server_and_shows_in_the_app(page, world):
    """Settings > My profile: we change the first and last name and save: the profile is written to the server, the page says it is saved, and the new name shows in the user panel."""
    start(page, world)
    count_before, _ = world.profile_writes()
    open_settings_page(page, 'My profile')
    field(page, 'First name', 'Priya')
    field(page, 'Last name', 'Raman')
    click_text(page, f'{DIALOG} button', 'Save')
    page.wait_for(f'document.querySelector("{DIALOG}")?.textContent.includes("Saved.")', ARRIVAL_MS)
    until(page, lambda: world.profile_writes()[0] > count_before, 'the profile to be written to the server')
    page.key('Escape')
    page.wait_for(f'!document.querySelector("{DIALOG}")')
    page.wait_for(f'document.querySelector({USER_PANEL!r})?.textContent.includes("Priya")', ARRIVAL_MS)


@journey(backend='daemon')
def choosing_a_profile_photo_writes_an_avatar_and_shows_it(page, world):
    """Settings > My profile: we choose a photo and save: the profile write at the server carries an avatar, and the photo shows in the user panel."""
    start(page, world)
    count_before, _ = world.profile_writes()
    open_settings_page(page, 'My profile')
    page.eval(
        f"(() => {{ const dt = new DataTransfer(); dt.items.add(new File([Uint8Array.from(atob('{solid_png()}'), (c) => c.charCodeAt(0))], 'me.png', {{ type: 'image/png' }}));"
        f" const i = document.querySelector('{DIALOG} input[type=file]'); i.files = dt.files;"
        " i.dispatchEvent(new Event('change', { bubbles: true })); return 1; })()"
    )
    page.wait_for(
        f'[...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Save" && !b.disabled)', ARRIVAL_MS
    )
    click_text(page, f'{DIALOG} button', 'Save')
    page.wait_for(f'document.querySelector("{DIALOG}")?.textContent.includes("Saved.")', ARRIVAL_MS)
    until(page, lambda: world.profile_writes()[0] > count_before, 'the profile to be written to the server')
    count, last = world.profile_writes()
    assert last and last.get('avatar'), f'the profile write does not carry an avatar: {last}'
    page.key('Escape')
    page.wait_for(f'!document.querySelector("{DIALOG}")')
    page.wait_for(f'!!document.querySelector("{USER_PANEL} img")', ARRIVAL_MS)
