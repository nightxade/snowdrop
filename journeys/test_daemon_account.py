"""
The daemon tier, our own account: the profile (name, about, photo), the privacy settings the daemon stores for the phone,
and linking.
"""
from common import COMPOSER, click_text, quiet
from daemon_steps import ARRIVAL_MS, chat_shows, open_chat, open_group, solid_png, until, wait_for_row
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
    # Our own name reaches the page some time after it opens (and, under load, not within the wait): with no first name
    # the editor says one is required and keeps Save off. The photo is what this journey is about, so the name is typed.
    field(page, 'First name', 'Old')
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


@journey(backend='daemon')
def turning_off_read_receipts_in_settings_is_synced_to_our_phone(page, world):
    """Settings > Privacy & security: we turn off Send read receipts: the setting flips, and our phone is sent the configuration with read receipts off (the daemon stores it and syncs it)."""
    world.phone()
    start(page, world)
    open_settings_page(page, 'Privacy & security')
    # The daemon first reads what the phone's storage holds (nothing, so all off); our phone then syncs its settings
    # (all on), and the page follows when the daemon says they changed.
    page.wait_for(f'/Synced with your phone/.test(document.querySelector("{DIALOG}").textContent)', ARRIVAL_MS)
    world.phone_configuration(read_receipts=True, typing_indicators=True, link_previews=True)
    page.wait_for(f'document.querySelector("{DIALOG} [role=switch]").getAttribute("aria-checked") === "true"', ARRIVAL_MS)
    page.eval(
        f'(() => {{ const l = [...document.querySelectorAll("{DIALOG} label")].find((l) => l.textContent.trim().startsWith("Send read receipts"));'
        ' document.getElementById(l.htmlFor).click(); return 1; })()'
    )
    page.wait_for(f'document.querySelector("{DIALOG} [role=switch][aria-checked=false]") !== null', ARRIVAL_MS)
    told = lambda: any(k.get('kind') == 'configuration' and k.get('read_receipts') is False for m in world.phone_sent('sync_kinds') for k in m['sync_kinds'] if isinstance(k, dict))
    until(page, told, 'our phone to be sent the configuration with read receipts off', 4000)


@journey(backend='daemon', linked=False)
def linking_snowdrop_to_a_phone_shows_a_code_and_opens_the_account_once_scanned(page, world):
    """A daemon with no account: the app asks to link, we name the device and show the code, our phone scans and approves it, and the app moves on to the account's chats (a contact's message arrives)."""
    world.phone()
    page.open()
    page.wait_for('!!document.querySelector("[data-snowdrop=link-device]")', ARRIVAL_MS)
    click_text(page, '[data-snowdrop=link-device] button', 'Show code')
    page.wait_for('!!document.querySelector("[data-snowdrop=link-device] svg")', ARRIVAL_MS)
    world.approve_link(page)
    page.wait_for('/Linked as/.test(document.querySelector("[data-snowdrop=link-device]")?.textContent || "") || !document.querySelector("[data-snowdrop=link-device]")', 30000)
    page.wait_for('!document.querySelector("[data-snowdrop=link-device]") && !!document.querySelector("[data-snowdrop=sidebar-header]")', 30000)
    ada = world.contact('Ada')
    ada.says('welcome aboard')
    wait_for_row(page, ada)


@journey(backend='daemon', linked=False)
def linking_to_a_phone_that_hands_over_its_history_shows_the_older_messages(page, world):
    """We link to a phone that has messages: once linked, the chat with a contact from that history is listed, and it
    shows what was said before we linked, ours and theirs. The history holds one message whose sent time is nonsense
    (sender-chosen): it costs the chat nothing."""
    world.phone(history=True)
    page.open()
    page.wait_for('!!document.querySelector("[data-snowdrop=link-device]")', ARRIVAL_MS)
    click_text(page, '[data-snowdrop=link-device] button', 'Show code')
    page.wait_for('!!document.querySelector("[data-snowdrop=link-device] svg")', ARRIVAL_MS)
    world.approve_link(page)
    page.wait_for('!document.querySelector("[data-snowdrop=link-device]") && !!document.querySelector("[data-snowdrop=sidebar-header]")', 30000)
    open_group(page, 'Ada')
    page.wait_for(chat_shows('hello'), ARRIVAL_MS)
    page.wait_for(chat_shows('reply'))
    page.wait_for(chat_shows('see attached'))


@journey(backend='daemon')
def turning_off_typing_indicators_is_synced_to_our_phone_and_stops_telling_contacts(page, world):
    """Settings > Privacy & security: we turn off Send typing indicators: our phone is sent the configuration with typing indicators off, and typing in a chat afterwards tells the contact nothing."""
    world.phone()
    ada = start(page, world)
    open_settings_page(page, 'Privacy & security')
    page.wait_for(f'/Synced with your phone/.test(document.querySelector("{DIALOG}").textContent)', ARRIVAL_MS)
    world.phone_configuration(read_receipts=True, typing_indicators=True, link_previews=True)
    page.wait_for(f'document.querySelectorAll("{DIALOG} [role=switch][aria-checked=true]").length >= 2', ARRIVAL_MS)
    page.eval(
        f'(() => {{ const l = [...document.querySelectorAll("{DIALOG} label")].find((l) => l.textContent.trim().startsWith("Send typing indicators"));'
        ' document.getElementById(l.htmlFor).click(); return 1; })()'
    )
    told = lambda: any(k.get('kind') == 'configuration' and k.get('typing_indicators') is False for m in world.phone_sent('sync_kinds') for k in m['sync_kinds'] if isinstance(k, dict))
    until(page, told, 'our phone to be sent the configuration with typing indicators off', 4000)
    page.key('Escape')
    page.wait_for(f'!document.querySelector("{DIALOG}")')
    page.click(COMPOSER)
    page.type('typing in private')
    page.eval('new Promise((r) => setTimeout(r, 1500))')
    assert not ada.sent('typing'), 'the contact was told we are typing after we turned typing indicators off'
