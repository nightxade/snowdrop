"""
The daemon tier, the rest of what we send and keep: the disappearing timer we set, a sticker from the picker, and the
attachments the daemon drops when a message is gone for good.
"""
from common import click_menu_item, open_menu
from daemon_steps import ARRIVAL_MS, PNG, chat_shows, message_with, open_chat, row_of, until
from harness import journey


def mark_row(page, contact):
    """Marks the contact's sidebar row so it can be addressed by a selector."""
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' ({row_of(contact)}).setAttribute("data-journey-pick", ""); return 1;'
    )


@journey(backend='daemon')
def setting_the_disappearing_timer_tells_the_contact_and_shows_a_line(page, world):
    """From the chat's row menu we pick 1 hour for Disappearing messages: the contact is sent a timer update of 3600 seconds, and the chat shows the line saying we set it."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    mark_row(page, ada)
    open_menu(page, '[data-journey-pick]')
    click_menu_item(page, 'Disappearing messages')
    page.wait_for('[...document.querySelectorAll("[role^=menuitem]")].some((e) => e.textContent.trim() === "1 hour")')
    click_menu_item(page, '1 hour')
    until(page, lambda: any(m['timer_update'] == 3600 for m in ada.sent('timer_update')), 'the contact to be sent the timer update')
    page.wait_for('/You set/i.test(document.body.textContent) && /1 hour/i.test(document.body.textContent)', ARRIVAL_MS)


# Daemon bug: `prepare` in crates/daemon/src/sending.rs fills uploads, service ids and long text but never
# `Prepared.stickers` from `needs.stickers`, so every sticker send answers "Failed to send sticker: Sticker pack not
# found" (crates/compose/src/services.rs:123), even for an installed pack. Remove the marker with the fix.
@journey(
    backend='daemon',
    known_bug='the daemon fails every sticker send with "Sticker pack not found" (it never loads the pack into the send)',
    fails_at="the contact to be sent the sticker",
)
def a_sticker_picked_from_the_picker_reaches_the_contact_as_that_sticker(page, world):
    """With a pack installed (as from our phone), we open the sticker picker in a chat and pick its sticker: the contact is sent a sticker message naming that pack and sticker, and the chat shows it."""
    ada = world.contact('Ada')
    pack = world.sticker_pack(installed=True)
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    page.eval('([...document.querySelectorAll("button")].find((b) => b.getAttribute("aria-label") === "Stickers").click(), 1)')
    page.wait_for('!!document.querySelector("[data-snowdrop=sticker-cell]")', ARRIVAL_MS)
    page.click('[data-snowdrop=sticker-cell]')
    until(page, lambda: any(m['sticker']['pack_id'] == pack['pack_id'] and m['sticker']['sticker_id'] == 0 for m in ada.sent('sticker')), 'the contact to be sent the sticker', 4000)
    page.wait_for('!!document.querySelector("[data-snowdrop=message] img[data-snowdrop=sticker]")', ARRIVAL_MS)


def stored_attachments(world):
    """The files the daemon keeps for attachments it has downloaded."""
    folder = world.dir / 'attachments'
    return sorted(p.name for p in folder.iterdir()) if folder.is_dir() else []


# The daemon implements `deleteAttachments` but its `version` string carries no `snowdrop-history.N`
# (crates/daemon/src/dispatch.rs `version_string`), so Snowdrop's `attachmentDelete` feature is off and it never calls it:
# downloaded files stay for ever. Remove the marker when the daemon advertises the level (or the gate changes).
@journey(
    backend='daemon',
    known_bug='the daemon keeps a deleted message\'s attachment file: Snowdrop never calls deleteAttachments, as the daemon\'s version string does not advertise it',
    fails_at='the daemon to drop the attachment file',
)
def an_attachment_of_a_message_deleted_for_everyone_is_dropped_by_the_daemon(page, world):
    """A contact sends us a picture and it is drawn (the daemon downloaded it); they delete the message for everyone: the chat says so, and the daemon is told to drop the file, so it is no longer kept."""
    ada = world.contact('Ada')
    page.open()
    ada.says('pictures')
    open_chat(page, ada)
    page.wait_for(chat_shows('pictures'))
    sent = ada.sends_file('dot.png', 'image/png', text='a picture', data=PNG)
    page.wait_for(f'(() => {{ const i = ({message_with("a picture")}).querySelector("img"); return !!i && i.complete && i.naturalWidth > 0; }})()', ARRIVAL_MS)
    kept = stored_attachments(world)
    page.expect(f'{len(kept)} > 0', 'the daemon keeps the downloaded file')
    ada.deletes(sent)
    page.wait_for('/This message was deleted/.test(document.body.textContent)', ARRIVAL_MS)
    until(page, lambda: not set(kept) & set(stored_attachments(world)), 'the daemon to drop the attachment file', 6000)
