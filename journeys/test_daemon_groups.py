"""
The daemon tier, groups: making one, renaming it, adding and removing members, leaving it, each driven through the dialogs a
user uses, with the fake Signal's people checked for what they were sent.
"""
from common import COMPOSER, click_text, click_text_starting
from daemon_steps import ARRIVAL_MS, chat_shows, confirm, open_chat, open_group, row_titled, solid_png, until, wait_for_row
from harness import journey

NEW_MESSAGE = '[data-snowdrop=sidebar-header] button[aria-label="New message"]'
DIALOG = '[role=dialog]'


def pick_contacts(page, *contacts):
    """In the New group / Add members dialog: ticks each contact's checkbox (the list is titled by number)."""
    for contact in contacts:
        digits = ''.join(ch for ch in contact.number if ch.isdigit())
        page.wait_for(
            f'[...document.querySelectorAll("{DIALOG} li")].some((l) => l.textContent.replace(/\\D/g, "").includes({digits!r}) && !!l.querySelector("input"))',
            ARRIVAL_MS,
        )
        page.eval(
            'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
            f' const l = [...document.querySelectorAll("{DIALOG} li")].find((l) => l.textContent.replace(/\\D/g, "").includes({digits!r}));'
            ' (l.querySelector("label") || l.querySelector("input")).setAttribute("data-journey-pick", ""); return 1;'
        )
        page.click('[data-journey-pick]')


def new_group(page, title, *contacts):
    """New message > New group, ticks the contacts, names it and creates it, as a user does."""
    page.click(NEW_MESSAGE)
    page.wait_for(f'!!document.querySelector({DIALOG!r})')
    click_text(page, f'{DIALOG} [role=option], {DIALOG} [cmdk-item]', 'New group')
    page.wait_for(f'!!document.querySelector("{DIALOG} input[aria-label=\\"Search contacts to add\\"]") || !!document.querySelector("{DIALOG} ul[aria-label]")')
    pick_contacts(page, *contacts)
    click_text(page, f'{DIALOG} button', 'Next')
    page.wait_for(f'!!document.querySelector("{DIALOG} input[aria-required=true]")')
    page.click(f'{DIALOG} input[aria-required=true]')
    page.type_fast(title)
    click_text(page, f'{DIALOG} button', 'Create group')
    page.wait_for(f'!document.querySelector({DIALOG!r})', ARRIVAL_MS)


def group_dialog(page, action, dialog_text):
    """From the open group's header (its name opens the details), the action that opens a dialog containing `dialog_text`."""
    page.click('[data-snowdrop=chat-header] h1 button')
    page.wait_for(f'!!document.querySelector({DIALOG!r})')
    # A row may carry its current value after its name ("Group link Off").
    click_text_starting(page, f'{DIALOG} button', action)
    page.wait_for(f'[...document.querySelectorAll("[role=dialog], [role=alertdialog]")].some((d) => d.textContent.includes({dialog_text!r}))')


def member_row(contact):
    return f'[data-snowdrop=member-row][data-member-id="{contact.aci}"]'


def made_group(page, world, title, *people):
    """The page opens with each person known, and we make the group `title` of them; returns once it is open."""
    for person in people:
        person.says('hi')
    for person in people:
        wait_for_row(page, person)
    new_group(page, title, *people)
    page.wait_for(f'document.querySelector("[data-snowdrop=chat-header]")?.textContent.includes({title!r})', ARRIVAL_MS)


@journey(backend='daemon')
def renaming_a_group_we_made_shows_the_new_name_and_tells_the_members(page, world):
    """We rename the group we made from its Edit group dialog: the header and the sidebar show the new name, and each member is sent a group message about it."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    world.our_profile()
    page.open()
    made_group(page, world, 'Weekend plans', ada, bo)
    until(page, lambda: bool(ada.sent('group')) and bool(bo.sent('group')), 'both members to be sent the new group')
    before = len(ada.sent('group'))
    group_dialog(page, 'Edit group', 'Group name')
    page.click(f'{DIALOG} input[aria-required=true]')
    page.key('a', ['ctrl'])
    page.type_fast('Weekend trip')
    click_text(page, f'{DIALOG} button', 'Save')
    page.wait_for(f'!document.querySelector({DIALOG!r})', ARRIVAL_MS)
    page.wait_for('document.querySelector("[data-snowdrop=chat-header]")?.textContent.includes("Weekend trip")', ARRIVAL_MS)
    page.wait_for('!!([...document.querySelectorAll("[data-snowdrop=conversation-row] [data-conversation-id]")].find((b) => (b.getAttribute("aria-label") || "").includes("Weekend trip")))', ARRIVAL_MS)
    until(page, lambda: len(ada.sent('group')) > before, 'a member to be told of the new name')


@journey(backend='daemon')
def adding_and_removing_a_member_of_a_group_we_made_reaches_the_group(page, world):
    """We add a third contact to the group we made and then remove the first: the member list follows each step, and the new member, the remaining members and the removed one are sent group messages."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    cy = world.contact('Cy')
    world.our_profile()
    page.open()
    cy.says('hi')
    wait_for_row(page, cy)
    made_group(page, world, 'Weekend plans', ada, bo)
    page.wait_for('!!document.querySelector("[data-snowdrop=members]")')
    click_text(page, '[data-snowdrop=members] button', 'Add members')
    page.wait_for(f'!!document.querySelector({DIALOG!r})')
    pick_contacts(page, cy)
    click_text(page, f'{DIALOG} button', 'Add 1 member')
    page.wait_for(f'!!document.querySelector({member_row(cy)!r})', ARRIVAL_MS)
    until(page, lambda: bool(cy.sent('group')), 'the new member to be sent the group')
    # The members who stay are told, and so is the removed one, as Signal Desktop does (daemon DECISIONS D54).
    told = {person: len(person.sent('group')) for person in (ada, bo, cy)}
    page.hover(member_row(ada))
    page.eval(f'(document.querySelector({member_row(ada)!r}).focus(), 1)')
    page.key('F10', ['shift'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    click_text(page, '[role=menu] [role=menuitem]', 'Remove from group')
    page.wait_for('!!document.querySelector("[role=dialog], [role=alertdialog]")')
    click_text(page, '[role=dialog] button, [role=alertdialog] button', 'Remove from group')
    page.wait_for(f'!document.querySelector({member_row(ada)!r})', ARRIVAL_MS)
    for person, count in told.items():
        until(page, lambda: len(person.sent('group')) > count, 'everyone, the removed member included, to be told of the removal')
    page.expect(f'!!document.querySelector({member_row(bo)!r}) && !!document.querySelector({member_row(cy)!r})', 'the other members left the list')


@journey(backend='daemon')
def leaving_a_group_we_made_tells_the_members_and_closes_the_chat_for_sending(page, world):
    """We leave the group we made (naming no new admin is refused until we pick one): after leaving, the members are sent that we left and the chat no longer takes messages."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    world.our_profile()
    page.open()
    made_group(page, world, 'Weekend plans', ada, bo)
    until(page, lambda: bool(ada.sent('group')), 'the members to be sent the group')
    before = len(ada.sent('group'))
    group_dialog(page, 'Leave group', 'Before you leave')
    pick_contacts_in(page, '[role=alertdialog], [role=dialog]', ada)
    click_text(page, '[role=alertdialog] button, [role=dialog] button', 'Leave group')
    page.wait_for('!document.querySelector("[role=alertdialog], [role=dialog]")', ARRIVAL_MS)
    until(page, lambda: len(ada.sent('group')) > before, 'a member to be told we left')
    page.wait_for(f'!document.querySelector({COMPOSER!r}) || document.querySelector({COMPOSER!r}).disabled || document.body.textContent.includes("no longer in this group")', ARRIVAL_MS)


def our_group(page, world, title):
    """Makes the group `title` with Ada and Bo, as a user does; returns Ada, Bo and the group's master key (as Ada was sent it)."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    world.our_profile()
    page.open()
    made_group(page, world, title, ada, bo)
    until(page, lambda: bool(ada.sent('group')), 'the members to be sent the group')
    return ada, bo, ada.sent('group')[-1]['group']


def switch(page, label):
    """Clicks the switch with this label in the open dialog."""
    page.eval(
        f'(() => {{ const l = [...document.querySelectorAll("{DIALOG} label")].find((l) => l.textContent.trim().startsWith({label!r}));'
        ' document.getElementById(l.htmlFor).click(); return 1; })()'
    )


@journey(backend='daemon')
def a_photo_chosen_for_a_group_we_made_is_set_on_the_group(page, world):
    """Edit group: we choose a photo and save: the group holds an avatar at the server, the members are told, and the chat's row shows the photo."""
    ada, _, key = our_group(page, world, 'Weekend plans')
    before = len(ada.sent('group'))
    group_dialog(page, 'Edit group', 'Group name')
    page.eval(
        f"(() => {{ const dt = new DataTransfer(); dt.items.add(new File([Uint8Array.from(atob('{solid_png()}'), (c) => c.charCodeAt(0))], 'g.png', {{ type: 'image/png' }}));"
        f" const i = document.querySelector('{DIALOG} input[type=file]'); i.files = dt.files;"
        " i.dispatchEvent(new Event('change', { bubbles: true })); return 1; })()"
    )
    page.wait_for(f'[...document.querySelectorAll("{DIALOG} button")].some((b) => b.textContent.trim() === "Save" && !b.disabled)', ARRIVAL_MS)
    click_text(page, f'{DIALOG} button', 'Save')
    page.wait_for(f'!document.querySelector({DIALOG!r})', ARRIVAL_MS)
    until(page, lambda: world.group_state(key)['avatar'], 'the group to hold a photo')
    until(page, lambda: len(ada.sent('group')) > before, 'a member to be told of the photo')
    page.wait_for(f'!!({row_titled("Weekend plans")})?.closest("[data-snowdrop=conversation-row]").querySelector("img")', ARRIVAL_MS)


@journey(backend='daemon')
def making_a_member_an_admin_is_set_on_the_group(page, world):
    """From a member's menu we make them an admin: the group holds two admins at the server, and the member list shows them among the admins."""
    ada, bo, key = our_group(page, world, 'Weekend plans')
    page.wait_for(f'!!document.querySelector({member_row(ada)!r})', ARRIVAL_MS)
    page.eval(f'(document.querySelector({member_row(ada)!r}).focus(), 1)')
    page.key('F10', ['shift'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    click_text(page, '[role=menu] [role=menuitem]', 'Make admin')
    confirm(page, 'Make admin')
    until(page, lambda: ada.aci in world.group_state(key)['admins'], 'Ada to be an admin at the server')
    assert bo.aci not in world.group_state(key)['admins']
    page.wait_for('!!document.querySelector("[data-snowdrop=members] section[aria-label^=Admins]")?.querySelector(' + repr(member_row(ada)) + ')', ARRIVAL_MS)


@journey(backend='daemon')
def letting_only_admins_send_in_a_group_we_made_is_set_on_the_group(page, world):
    """Permissions: we let only admins send messages: the group says so at the server, and we (its admin) can still write."""
    _, _, key = our_group(page, world, 'Weekend plans')
    group_dialog(page, 'Permissions', 'Who can send messages')
    page.eval(
        '(() => { const s = document.getElementById("rule-sendMessages");'
        ' Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(s, "only-admins");'
        ' s.dispatchEvent(new Event("change", { bubbles: true })); return 1; })()'
    )
    until(page, lambda: world.group_state(key)['announcements_only'], 'the group to take messages from admins only')
    page.wait_for('document.getElementById("rule-sendMessages").value === "only-admins" && !document.getElementById("rule-sendMessages").disabled', ARRIVAL_MS)
    page.key('Escape')
    page.wait_for(f'!document.querySelector({DIALOG!r})')
    page.expect(f'!!document.querySelector({COMPOSER!r})', 'an admin lost the composer')


@journey(backend='daemon')
def a_group_where_only_admins_may_send_takes_no_message_from_us(page, world):
    """An admin of a group we are in turns on "only admins can send": the composer gives way to a line saying so, and comes back when they turn it off."""
    ada = world.contact('Ada')
    club = world.group('Book club', ada)
    page.open()
    club.says(ada, 'welcome')
    open_group(page, 'Book club')
    page.wait_for(chat_shows('welcome'))
    notice = '[...document.querySelectorAll("section[aria-label=\\"Announcement group\\"]")].some((s) => s.textContent.includes("Only admins can send messages"))'
    club.only_admins_may_send(ada)
    page.wait_for(notice, ARRIVAL_MS)
    page.expect(f'!document.querySelector({COMPOSER!r})', 'the composer is still there')
    club.only_admins_may_send(ada, on=False)
    page.wait_for(f'!!document.querySelector({COMPOSER!r}) && !({notice})', ARRIVAL_MS)


@journey(backend='daemon')
def turning_the_group_link_on_and_off_is_set_on_the_group(page, world):
    """Group link: we switch it on, and the dialog shows a signal.group address and the group has a link at the server; we switch it off, and both are gone."""
    _, _, key = our_group(page, world, 'Weekend plans')
    group_dialog(page, 'Group link', 'Anyone with the link')
    switch(page, 'Group link')
    until(page, lambda: world.group_state(key)['link'], 'the group to have a link')
    page.wait_for('document.querySelector("[data-testid=group-link]")?.textContent.startsWith("https://signal.group/#")', ARRIVAL_MS)
    page.wait_for(f'!document.querySelector("{DIALOG} [role=switch]").disabled', ARRIVAL_MS)
    switch(page, 'Group link')
    until(page, lambda: not world.group_state(key)['link'], 'the group to have no link')
    page.wait_for('!document.querySelector("[data-testid=group-link]")', ARRIVAL_MS)


def pick_contacts_in(page, scope, *contacts):
    """Ticks each contact's checkbox in the open dialog (a list titled by number)."""
    for contact in contacts:
        digits = ''.join(ch for ch in contact.number if ch.isdigit())
        page.eval(
            'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
            f' const l = [...document.querySelectorAll("{scope} li")].find((l) => l.textContent.replace(/\\D/g, "").includes({digits!r}));'
            ' (l.querySelector("label") || l.querySelector("input")).setAttribute("data-journey-pick", ""); return 1;'
        )
        page.click('[data-journey-pick]')


@journey(backend='daemon')
def a_group_we_make_opens_and_its_members_are_sent_the_group(page, world):
    """We make a group of two contacts from New message > New group: it opens as a chat under its name, and each member is sent a message naming the group."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    world.our_profile()
    page.open()
    ada.says('hi')
    bo.says('hi')
    wait_for_row(page, ada)
    wait_for_row(page, bo)
    new_group(page, 'Weekend plans', ada, bo)
    page.wait_for('document.querySelector("[data-snowdrop=chat-header]")?.textContent.includes("Weekend plans")', ARRIVAL_MS)
    until(page, lambda: bool(ada.sent('group')) and bool(bo.sent('group')), 'both members to be sent the group')


@journey(backend='daemon')
def a_member_added_and_one_removed_by_someone_else_show_in_the_member_list(page, world):
    """The group's creator adds a third person and removes another: the member list follows each at once (within 3 s), from the group update message the change sends, and a line says who joined."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    cy = world.contact('Cy')
    club = world.group('Book club', ada, [bo])
    page.open()
    club.says(ada, 'welcome')
    open_group(page, 'Book club')
    page.wait_for(chat_shows('welcome'))
    page.wait_for(f'!!document.querySelector({member_row(bo)!r})', ARRIVAL_MS)
    # Each change reaches us as the editor's group update message; the list follows it at once.
    club.adds(ada, cy)
    page.wait_for(f'!!document.querySelector({member_row(cy)!r})', 3000)
    page.wait_for('/joined the group/.test([...document.querySelectorAll("[data-snowdrop=system-message]")].map((m) => m.textContent).join())', ARRIVAL_MS)
    club.removes(ada, bo)
    page.wait_for(f'!document.querySelector({member_row(bo)!r})', 3000)
    page.expect(f'!!document.querySelector({member_row(cy)!r}) && !!document.querySelector({member_row(ada)!r})', 'the other members left the list')
